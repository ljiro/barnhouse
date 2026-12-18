//! The incremental indexing pipeline (spec §5).
//!
//! ```text
//! discovery thread ──candidates──► N parser workers ──results──► writer (caller thread)
//!        │  (mtime/size match → reuse without reading)                 │ batched transactions
//!        └───────────────────────────── reused entries ───────────────►┘
//! ```
//!
//! * Bounded: `max_parallel_parsers` workers, bounded channels, one file in
//!   memory per worker, syntax trees dropped after extraction.
//! * Incremental: a file is re-read only when size/mtime changed (or mtime
//!   is too recent to trust), and re-parsed only when its BLAKE3 hash or the
//!   parser version changed.
//! * Cancellable: the token is checked per file; written batches are kept so
//!   the next run reuses them. The current snapshot is never replaced unless
//!   the new one completes its consistency checks.

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use barnhouse_domain::ports::{IndexStore, StoreError};
use barnhouse_domain::{
    BaselineFile, FileStatus, IndexCounters, IndexedFile, Language, NewSnapshot, SnapshotEntry,
    SnapshotStatus, SnapshotSummary,
};
use barnhouse_parsers::{PARSER_VERSION, Parsers, detect_language};
use barnhouse_shared::CancelToken;
use barnhouse_shared::paths::is_valid_relative_path;

use crate::discovery::{Candidate, DiscoveryOptions, DiscoveryStats, discover};

/// Bytes inspected for NUL to classify a file as binary.
const BINARY_SNIFF_BYTES: usize = 8 * 1024;
/// mtimes within this window of the run start are not trusted (a write in the
/// same clock tick could be missed); such files are re-hashed.
pub(crate) const RACY_MTIME_WINDOW_NS: i64 = 2_000_000_000;

#[derive(Debug, Clone)]
pub struct IndexOptions {
    pub max_parallel_parsers: usize,
    pub max_file_size_bytes: u64,
    pub ignore_names: Vec<String>,
    /// Ignore the baseline: re-read, re-hash and re-parse everything.
    pub full_rebuild: bool,
    /// Maximum entries per write transaction.
    pub batch_size: usize,
    /// Files whose later changes `git status` will report. Only a full run
    /// uses it; without it every file is left unverified.
    pub verifiable: Option<Arc<Verifiable>>,
    /// A full run changes the current file list in place when at most this
    /// many files need reading; above it (or 0 once any does) it writes a new
    /// list. See ADR 0062.
    pub in_place_max_changed: usize,
}

/// Files Git tracked and reported as unchanged at `taken_ns`.
#[derive(Debug, Default)]
pub struct Verifiable {
    pub paths: crate::PathSet,
    /// Unix time just before Git was asked, in nanoseconds.
    pub taken_ns: i64,
}

impl Verifiable {
    /// Mark `entry` as verified if the file was in the set and has not been
    /// written since Git was asked.
    pub(crate) fn mark(set: Option<&Self>, c: &Candidate, entry: SnapshotEntry) -> SnapshotEntry {
        let verified = set.is_some_and(|v| {
            v.paths.contains(c.path.as_str())
                && c.mtime_ns
                    .is_some_and(|m| m < v.taken_ns - RACY_MTIME_WINDOW_NS)
        });
        if verified && !matches!(&entry, SnapshotEntry::New(f) if f.status == FileStatus::Failed) {
            SnapshotEntry::Verified(Box::new(entry))
        } else {
            entry
        }
    }
}

impl Default for IndexOptions {
    fn default() -> Self {
        Self {
            max_parallel_parsers: 4,
            max_file_size_bytes: 2_000_000,
            ignore_names: Vec::new(),
            full_rebuild: false,
            batch_size: 256,
            verifiable: None,
            in_place_max_changed: crate::inplace::MAX_CHANGED,
        }
    }
}

/// Progress reported after each written batch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IndexProgress {
    pub seen: u64,
    pub parsed: u64,
    pub reused: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum RunOutcome {
    Completed(SnapshotSummary),
    Cancelled,
}

#[derive(Debug, Clone, PartialEq)]
pub struct IndexRun {
    pub outcome: RunOutcome,
    pub counters: IndexCounters,
    pub discovery: DiscoverySummary,
}

/// Discovery statistics surfaced to callers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiscoverySummary {
    pub excluded_secrets: u64,
    pub skipped_symlinks: u64,
    pub skipped_non_utf8: u64,
    pub nested_repositories: u64,
    pub errors: u64,
}

impl From<DiscoveryStats> for DiscoverySummary {
    fn from(s: DiscoveryStats) -> Self {
        Self {
            excluded_secrets: s.excluded_secrets,
            skipped_symlinks: s.skipped_symlinks,
            skipped_non_utf8: s.skipped_non_utf8,
            nested_repositories: s.nested_repositories,
            errors: s.errors,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum IndexError {
    #[error("repository root {path} is not a directory")]
    RootMissing { path: String },
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("indexing worker failed: {0}")]
    Worker(String),
    #[error("repository has no current snapshot to refresh; run a full index")]
    NoCurrentSnapshot,
}

pub(crate) struct WorkItem {
    pub(crate) candidate: Candidate,
    pub(crate) baseline: Option<BaselineFile>,
}

pub(crate) enum Outcome {
    Entry(Box<SnapshotEntry>),
}

pub(crate) fn is_reusable(b: &BaselineFile) -> bool {
    b.parser_version == PARSER_VERSION && b.status != FileStatus::Failed
}

/// Index one repository into a new snapshot described by `snapshot`.
pub fn index_repository<S: IndexStore>(
    store: &S,
    root: &Path,
    snapshot: &NewSnapshot,
    options: &IndexOptions,
    cancel: &CancelToken,
    progress: &(dyn Fn(IndexProgress) + Sync),
) -> Result<IndexRun, IndexError> {
    if !root.is_dir() {
        return Err(IndexError::RootMissing {
            path: root.display().to_string(),
        });
    }
    // A repository that has a current snapshot changes its file list in place
    // where few files differ (ADR 0062); otherwise a full run follows.
    if let crate::inplace::Attempt::Done(run) =
        crate::inplace::attempt(store, root, snapshot, options, cancel, progress)?
    {
        return Ok(*run);
    }
    let baseline: HashMap<String, BaselineFile> = if options.full_rebuild {
        HashMap::new()
    } else {
        store
            .baseline(&snapshot.repository_id)?
            .into_iter()
            .map(|b| (b.path.clone(), b))
            .collect()
    };
    store.begin_snapshot(snapshot)?;

    let result = run(store, root, snapshot, options, cancel, progress, &baseline);
    match result {
        Ok((counters, discovery, true)) => {
            store.abandon_snapshot(
                snapshot,
                SnapshotStatus::Cancelled,
                Some("cancelled"),
                &counters,
            )?;
            Ok(IndexRun {
                outcome: RunOutcome::Cancelled,
                counters,
                discovery,
            })
        }
        Ok((counters, discovery, false)) => match store.complete_snapshot(snapshot, &counters) {
            Ok(summary) => Ok(IndexRun {
                outcome: RunOutcome::Completed(summary),
                counters,
                discovery,
            }),
            Err(e) => {
                let _ = store.abandon_snapshot(
                    snapshot,
                    SnapshotStatus::Failed,
                    Some(&e.to_string()),
                    &counters,
                );
                Err(e.into())
            }
        },
        Err(e) => {
            let _ = store.abandon_snapshot(
                snapshot,
                SnapshotStatus::Failed,
                Some(&e.to_string()),
                &IndexCounters::default(),
            );
            Err(e)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run<S: IndexStore>(
    store: &S,
    root: &Path,
    snapshot: &NewSnapshot,
    options: &IndexOptions,
    cancel: &CancelToken,
    progress: &(dyn Fn(IndexProgress) + Sync),
    baseline: &HashMap<String, BaselineFile>,
) -> Result<(IndexCounters, DiscoverySummary, bool), IndexError> {
    let workers = options.max_parallel_parsers.max(1);
    let (work_tx, work_rx) = sync_channel::<WorkItem>(workers * 4);
    let (result_tx, result_rx) = sync_channel::<Outcome>(workers * 4);
    let work_rx = Arc::new(Mutex::new(work_rx));
    let run_start_ns = unix_nanos_now();
    // Internal stop signal: set on user cancellation or a storage error, so a
    // failure here never cancels the caller's token (other repositories).
    let stop = CancelToken::new();
    let stop_ref = &stop;

    let mut counters = IndexCounters::default();
    let mut discovery = DiscoveryStats::default();
    let mut found_in_baseline = 0u64;
    let mut write_error: Option<StoreError> = None;

    std::thread::scope(|scope| {
        // Discovery + mtime-based reuse.
        let discovery_tx = result_tx.clone();
        let discovery_handle = scope.spawn(move || {
            let opts = DiscoveryOptions {
                ignore_names: options.ignore_names.clone(),
                only: None,
            };
            let mut found = 0u64;
            let stats = discover(root, &opts, stop_ref, |candidate| {
                let base = baseline.get(&candidate.path);
                if base.is_some() {
                    found += 1;
                }
                if let Some(b) = base
                    && is_reusable(b)
                    && b.size_bytes == candidate.size_bytes
                    && b.mtime_ns.is_some()
                    && b.mtime_ns == candidate.mtime_ns
                    && candidate
                        .mtime_ns
                        .is_some_and(|m| m < run_start_ns - RACY_MTIME_WINDOW_NS)
                {
                    let reused = SnapshotEntry::Reused {
                        file_id: b.file_id,
                        size_bytes: candidate.size_bytes,
                        mtime_ns: candidate.mtime_ns,
                    };
                    let reused =
                        Verifiable::mark(options.verifiable.as_deref(), &candidate, reused);
                    let _ = discovery_tx.send(Outcome::Entry(Box::new(reused)));
                    return;
                }
                let _ = work_tx.send(WorkItem {
                    candidate,
                    baseline: base.cloned(),
                });
            });
            (stats, found)
        });

        // Parser workers.
        for _ in 0..workers {
            let rx = Arc::clone(&work_rx);
            let tx = result_tx.clone();
            let max_size = options.max_file_size_bytes;
            let verifiable = options.verifiable.as_deref();
            scope.spawn(move || worker(&rx, &tx, max_size, verifiable, stop_ref));
        }
        drop(result_tx);

        // Writer: batch results into transactions on this thread.
        let mut batch: Vec<SnapshotEntry> = Vec::with_capacity(options.batch_size);
        let mut flush = |batch: &mut Vec<SnapshotEntry>, counters: &IndexCounters| {
            if batch.is_empty() || write_error.is_some() {
                batch.clear();
                return;
            }
            if let Err(e) = store.write_entries(snapshot, batch) {
                write_error = Some(e);
                stop_ref.cancel();
            }
            batch.clear();
            progress(IndexProgress {
                seen: counters.seen,
                parsed: counters.parsed,
                reused: counters.reused,
            });
        };
        loop {
            if cancel.is_cancelled() {
                stop_ref.cancel();
            }
            let entry = match result_rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Outcome::Entry(entry)) => entry,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            count(&mut counters, &entry);
            counters.seen += 1;
            batch.push(*entry);
            if batch.len() >= options.batch_size {
                flush(&mut batch, &counters);
            }
        }
        flush(&mut batch, &counters);
        (discovery, found_in_baseline) = discovery_handle.join().unwrap_or_default();
    });

    if let Some(e) = write_error {
        return Err(e.into());
    }
    // A cancellation requested at any point before completion is honored:
    // the snapshot is not switched even if all work happened to finish.
    if cancel.is_cancelled() {
        stop.cancel();
    }
    counters.excluded = discovery.excluded_secrets;
    counters.deleted = (baseline.len() as u64).saturating_sub(found_in_baseline);
    Ok((counters, discovery.into(), stop.is_cancelled()))
}

pub(crate) fn count(counters: &mut IndexCounters, entry: &SnapshotEntry) {
    match entry {
        SnapshotEntry::Reused { .. } => counters.reused += 1,
        SnapshotEntry::New(f) if f.status.is_parsed() => counters.parsed += 1,
        SnapshotEntry::New(_) => counters.skipped += 1,
        SnapshotEntry::Verified(inner) => count(counters, inner),
    }
}

/// Result of [`refresh_paths`].
#[derive(Debug, Clone, PartialEq)]
pub struct RefreshRun {
    pub outcome: RunOutcome,
    pub counters: IndexCounters,
    /// Requested paths now in the snapshot (re-parsed or unchanged).
    pub refreshed: Vec<String>,
    /// Requested paths dropped from the snapshot: deleted, now ignored,
    /// secret-like, symlinks or nested-repository files.
    pub removed: Vec<String>,
    /// Requested paths that were not valid repository-relative paths.
    pub rejected: Vec<String>,
}

/// Re-index only `paths` into a new snapshot that keeps every other file of
/// the current snapshot unchanged (no directory walk, no per-file work). Each requested path is
/// checked with exactly the discovery rules of a full run, so a path that is
/// now missing, ignored, secret-like or a symlink is removed instead.
///
/// Requires a current snapshot; the caller should fall back to
/// [`index_repository`] when the parser version changed. The current snapshot
/// is replaced only if the new one completes its consistency checks.
pub fn refresh_paths<S: IndexStore>(
    store: &S,
    root: &Path,
    snapshot: &NewSnapshot,
    options: &IndexOptions,
    paths: &[String],
    cancel: &CancelToken,
) -> Result<RefreshRun, IndexError> {
    if !root.is_dir() {
        return Err(IndexError::RootMissing {
            path: root.display().to_string(),
        });
    }
    let Some(base) = store.current_snapshot(&snapshot.repository_id)? else {
        return Err(IndexError::NoCurrentSnapshot);
    };
    let (mut targets, rejected): (Vec<String>, Vec<String>) = paths
        .iter()
        .cloned()
        .partition(|p| is_valid_relative_path(p));
    targets.sort();
    targets.dedup();

    let discovery = DiscoveryOptions {
        ignore_names: options.ignore_names.clone(),
        only: Some(targets.clone()),
    };
    let mut candidates = Vec::new();
    discover(root, &discovery, cancel, |c| candidates.push(c));

    // Only the requested paths are read; the store leaves every other file
    // of the list alone.
    let current = store.current_versions_of(&snapshot.repository_id, &targets)?;
    let by_path: HashMap<&str, &BaselineFile> =
        current.iter().map(|b| (b.path.as_str(), b)).collect();
    let untouched = base.file_count.saturating_sub(current.len() as u64);
    let mut counters = IndexCounters {
        reused: untouched,
        ..IndexCounters::default()
    };
    let mut entries: Vec<SnapshotEntry> = Vec::with_capacity(candidates.len());

    let mut parsers = Parsers::new();
    let mut refreshed = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        if cancel.is_cancelled() {
            break;
        }
        refreshed.push(candidate.path.clone());
        let baseline = by_path.get(candidate.path.as_str()).map(|b| (*b).clone());
        let entry = process(
            &mut parsers,
            WorkItem {
                candidate,
                baseline,
            },
            options.max_file_size_bytes,
        );
        count(&mut counters, &entry);
        entries.push(entry);
    }
    let removed: Vec<String> = targets
        .iter()
        .filter(|t| !refreshed.contains(t))
        .cloned()
        .collect();
    counters.deleted = removed
        .iter()
        .filter(|p| by_path.contains_key(p.as_str()))
        .count() as u64;
    counters.seen = untouched + entries.len() as u64;

    // One store call, one transaction: a failure (or a kill) leaves the
    // current snapshot as it was. A snapshot row is recorded afterwards only
    // for a refresh that did not happen, so status shows why.
    let outcome = if cancel.is_cancelled() {
        store.begin_snapshot(snapshot)?;
        store.abandon_snapshot(
            snapshot,
            SnapshotStatus::Cancelled,
            Some("cancelled"),
            &counters,
        )?;
        RunOutcome::Cancelled
    } else {
        match store.refresh(snapshot, &counters, &base.id, &targets, &entries) {
            Ok(summary) => RunOutcome::Completed(summary),
            Err(e) => {
                if store.begin_snapshot(snapshot).is_ok() {
                    let _ = store.abandon_snapshot(
                        snapshot,
                        SnapshotStatus::Failed,
                        Some(&e.to_string()),
                        &counters,
                    );
                }
                return Err(e.into());
            }
        }
    };
    Ok(RefreshRun {
        outcome,
        counters,
        refreshed,
        removed,
        rejected,
    })
}

pub(crate) fn unix_nanos_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_nanos()).ok())
        .unwrap_or(i64::MAX)
}

pub(crate) fn worker(
    rx: &Arc<Mutex<Receiver<WorkItem>>>,
    tx: &SyncSender<Outcome>,
    max_size: u64,
    verifiable: Option<&Verifiable>,
    cancel: &CancelToken,
) {
    let mut parsers = Parsers::new();
    loop {
        let item = {
            let Ok(guard) = rx.lock() else { return };
            guard.recv()
        };
        let Ok(item) = item else { return };
        if cancel.is_cancelled() {
            continue; // drain without work so producers can finish
        }
        let candidate = item.candidate.clone();
        let entry = process(&mut parsers, item, max_size);
        let entry = Verifiable::mark(verifiable, &candidate, entry);
        if tx.send(Outcome::Entry(Box::new(entry))).is_err() {
            return;
        }
    }
}

fn failed(c: &Candidate, language: Language, error: String) -> SnapshotEntry {
    SnapshotEntry::New(IndexedFile {
        path: c.path.clone(),
        language,
        content_hash: String::new(),
        size_bytes: c.size_bytes,
        mtime_ns: c.mtime_ns,
        status: FileStatus::Failed,
        parser_version: PARSER_VERSION.to_owned(),
        error: Some(error),
        extraction: None,
    })
}

fn hash_stream(path: &Path) -> std::io::Result<String> {
    let mut hasher = blake3::Hasher::new();
    let mut file = File::open(path)?;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn process(parsers: &mut Parsers, item: WorkItem, max_size: u64) -> SnapshotEntry {
    let c = &item.candidate;
    let language = detect_language(&c.path);
    let new = |status, hash: String, extraction, error| {
        SnapshotEntry::New(IndexedFile {
            path: c.path.clone(),
            language,
            content_hash: hash,
            size_bytes: c.size_bytes,
            mtime_ns: c.mtime_ns,
            status,
            parser_version: PARSER_VERSION.to_owned(),
            error,
            extraction,
        })
    };
    let reuse_if_same = |hash: &str| {
        item.baseline.as_ref().and_then(|b| {
            (is_reusable(b) && b.content_hash == hash).then_some(SnapshotEntry::Reused {
                file_id: b.file_id,
                size_bytes: c.size_bytes,
                mtime_ns: c.mtime_ns,
            })
        })
    };

    // Large files: hash by streaming, never parse.
    if c.size_bytes > max_size {
        return match hash_stream(&c.abs_path) {
            Ok(hash) => reuse_if_same(&hash)
                .unwrap_or_else(|| new(FileStatus::SkippedLarge, hash, None, None)),
            Err(e) => failed(c, language, e.to_string()),
        };
    }

    let bytes = match std::fs::read(&c.abs_path) {
        Ok(b) => b,
        Err(e) => return failed(c, language, e.to_string()),
    };
    let hash = blake3::hash(&bytes).to_hex().to_string();
    if let Some(reused) = reuse_if_same(&hash) {
        return reused;
    }
    if bytes[..bytes.len().min(BINARY_SNIFF_BYTES)].contains(&0) {
        return new(FileStatus::SkippedBinary, hash, None, None);
    }
    if !parsers.supports(language) {
        return new(FileStatus::Unsupported, hash, None, None);
    }
    let parsed = catch_unwind(AssertUnwindSafe(|| {
        parsers.extract(language, &c.path, &bytes)
    }));
    match parsed {
        Ok(Some(Ok(extraction))) => {
            let status = if extraction.error_count > 0 {
                FileStatus::ParsedWithErrors
            } else {
                FileStatus::Parsed
            };
            new(status, hash, Some(extraction), None)
        }
        Ok(Some(Err(e))) => new(FileStatus::Failed, hash, None, Some(e.to_string())),
        Ok(None) => new(FileStatus::Unsupported, hash, None, None),
        Err(_) => {
            // A panicking extractor may leave parser state inconsistent.
            *parsers = Parsers::new();
            new(
                FileStatus::Failed,
                hash,
                None,
                Some("extractor panicked".to_owned()),
            )
        }
    }
}

#[cfg(test)]
#[path = "pipeline_tests.rs"]
mod tests;
