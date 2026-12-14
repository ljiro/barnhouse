//! A full walk that changes the current file list in place (ADR 0062).
//!
//! A full run writes every file's row into a new list and then deletes the
//! old one, so a no-op run costs as much as writing the repository (about
//! 0.5 s of writes and 0.3 s of completion work at 100,000 files). Here the
//! walk only classifies each file against the current list; the few files
//! that differ (and the few that Git now vouches for) are written with the
//! journaled refresh of ADR 0055. The result is the same list, search rows
//! and symbols as a fresh run (ADR 0034).
//!
//! Not used (the caller does a full run) when: there is no complete current
//! snapshot, its parser version is not the current one, `full_rebuild` is
//! set, more than [`IndexOptions::in_place_max_changed`] files need reading, or the refresh is
//! refused (another process moved the current snapshot first).

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use barnhouse_domain::ports::IndexStore;
use barnhouse_domain::{BaselineFile, IndexCounters, NewSnapshot, SnapshotEntry, SnapshotStatus};
use barnhouse_parsers::PARSER_VERSION;
use barnhouse_shared::CancelToken;

use crate::discovery::{DiscoveryOptions, DiscoveryStats, discover};
use crate::pipeline::{
    IndexError, IndexOptions, IndexProgress, IndexRun, Outcome, RACY_MTIME_WINDOW_NS, RunOutcome,
    Verifiable, WorkItem, count, is_reusable, unix_nanos_now, worker,
};

/// Default of [`IndexOptions::in_place_max_changed`]: files that may need
/// reading before the walk gives up on changing the list in place (what has
/// been read by then is dropped). Bounds the memory held between the walk and
/// the write.
pub const MAX_CHANGED: usize = 2_000;

pub(crate) enum Attempt {
    Done(Box<IndexRun>),
    Fallback,
}

pub(crate) fn attempt<S: IndexStore>(
    store: &S,
    root: &Path,
    snapshot: &NewSnapshot,
    options: &IndexOptions,
    cancel: &CancelToken,
    progress: &(dyn Fn(IndexProgress) + Sync),
) -> Result<Attempt, IndexError> {
    if options.full_rebuild {
        return Ok(Attempt::Fallback);
    }
    let repository = &snapshot.repository_id;
    let Some(base) = store.current_snapshot(repository)? else {
        return Ok(Attempt::Fallback);
    };
    if base.parser_version != PARSER_VERSION || base.status != SnapshotStatus::Complete {
        return Ok(Attempt::Fallback);
    }
    let versions = store.current_versions_unordered(repository)?;
    if versions.len() as u64 != base.file_count {
        return Ok(Attempt::Fallback);
    }
    let baseline: HashMap<&str, &BaselineFile> =
        versions.iter().map(|b| (b.path.as_str(), b)).collect();
    // Files whose later changes Git did not vouch for; those it vouches for
    // now are marked again (a refresh never does), or the set would only grow.
    let unverified: HashSet<String> = if options.verifiable.is_some() {
        store
            .versions_to_check(repository, &[])?
            .into_iter()
            .map(|b| b.path)
            .collect()
    } else {
        HashSet::new()
    };

    let workers = options.max_parallel_parsers.max(1);
    let (work_tx, work_rx) = sync_channel::<WorkItem>(workers * 4);
    let (result_tx, result_rx) = sync_channel::<Outcome>(workers * 4);
    let work_rx = Arc::new(Mutex::new(work_rx));
    let run_start_ns = unix_nanos_now();
    let stop = CancelToken::new();
    let stop_ref = &stop;
    let too_many = AtomicBool::new(false);
    let changed = AtomicUsize::new(0);

    let mut entries: Vec<SnapshotEntry> = Vec::new();
    let mut discovery = DiscoveryStats::default();
    let mut unchanged = 0u64;
    let mut found: HashSet<&str> = HashSet::with_capacity(baseline.len());

    std::thread::scope(|scope| {
        let discovery_tx = result_tx.clone();
        let (baseline, unverified) = (&baseline, &unverified);
        let (too_many, changed) = (&too_many, &changed);
        let max_changed = options.in_place_max_changed;
        let handle = scope.spawn(move || {
            let opts = DiscoveryOptions {
                ignore_names: options.ignore_names.clone(),
                only: None,
            };
            let mut unchanged = 0u64;
            let mut found: HashSet<&str> = HashSet::with_capacity(baseline.len());
            let stats = discover(root, &opts, stop_ref, |candidate| {
                let base = baseline.get_key_value(candidate.path.as_str());
                if let Some((path, _)) = base {
                    found.insert(path);
                }
                if let Some((_, b)) = base
                    && is_reusable(b)
                    && b.size_bytes == candidate.size_bytes
                    && b.mtime_ns.is_some()
                    && b.mtime_ns == candidate.mtime_ns
                    && candidate
                        .mtime_ns
                        .is_some_and(|m| m < run_start_ns - RACY_MTIME_WINDOW_NS)
                {
                    if unverified.contains(&candidate.path) {
                        let reused = SnapshotEntry::Reused {
                            file_id: b.file_id,
                            size_bytes: candidate.size_bytes,
                            mtime_ns: candidate.mtime_ns,
                        };
                        let marked =
                            Verifiable::mark(options.verifiable.as_deref(), &candidate, reused);
                        if matches!(marked, SnapshotEntry::Verified(_)) {
                            let _ = discovery_tx.send(Outcome::Entry(Box::new(marked)));
                            return;
                        }
                    }
                    unchanged += 1;
                    return;
                }
                if changed.fetch_add(1, Ordering::Relaxed) >= max_changed {
                    too_many.store(true, Ordering::Relaxed);
                    stop_ref.cancel();
                    return;
                }
                let _ = work_tx.send(WorkItem {
                    baseline: base.map(|(_, b)| (*b).clone()),
                    candidate,
                });
            });
            (stats, unchanged, found)
        });

        for _ in 0..workers {
            let rx = Arc::clone(&work_rx);
            let tx = result_tx.clone();
            let max_size = options.max_file_size_bytes;
            let verifiable = options.verifiable.as_deref();
            scope.spawn(move || worker(&rx, &tx, max_size, verifiable, stop_ref));
        }
        drop(result_tx);

        loop {
            if cancel.is_cancelled() {
                stop_ref.cancel();
            }
            match result_rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Outcome::Entry(entry)) => entries.push(*entry),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        if let Ok((stats, n, f)) = handle.join() {
            (discovery, unchanged, found) = (stats, n, f);
        }
    });

    if too_many.load(Ordering::Relaxed) {
        return Ok(Attempt::Fallback);
    }
    // Paths to change in the list: those written, and those that are gone.
    let ids: HashSet<i64> = entries
        .iter()
        .filter_map(|e| match e {
            SnapshotEntry::Reused { file_id, .. } => Some(*file_id),
            SnapshotEntry::Verified(inner) => match inner.as_ref() {
                SnapshotEntry::Reused { file_id, .. } => Some(*file_id),
                _ => None,
            },
            SnapshotEntry::New(_) => None,
        })
        .collect();
    let mut paths: Vec<String> = Vec::with_capacity(entries.len());
    let mut by_id: HashMap<i64, &str> = HashMap::with_capacity(ids.len());
    for b in &versions {
        if ids.contains(&b.file_id) {
            by_id.insert(b.file_id, b.path.as_str());
        }
    }
    for e in &entries {
        match e {
            SnapshotEntry::New(f) => paths.push(f.path.clone()),
            SnapshotEntry::Reused { file_id, .. } => {
                paths.extend(by_id.get(file_id).map(|p| (*p).to_owned()));
            }
            SnapshotEntry::Verified(inner) => match inner.as_ref() {
                SnapshotEntry::New(f) => paths.push(f.path.clone()),
                SnapshotEntry::Reused { file_id, .. } => {
                    paths.extend(by_id.get(file_id).map(|p| (*p).to_owned()));
                }
                SnapshotEntry::Verified(_) => return Ok(Attempt::Fallback),
            },
        }
    }
    let gone: Vec<&str> = versions
        .iter()
        .map(|b| b.path.as_str())
        .filter(|p| !found.contains(p))
        .collect();
    paths.extend(gone.iter().map(|p| (*p).to_owned()));
    paths.sort();
    paths.dedup();

    let mut counters = IndexCounters::default();
    for entry in &entries {
        count(&mut counters, entry);
    }
    counters.reused += unchanged;
    counters.seen = unchanged + entries.len() as u64;
    counters.deleted = gone.len() as u64;
    counters.excluded = discovery.excluded_secrets;

    // The one progress report comes before the write, so that a caller who
    // cancels on progress stops the write as it stops a full run's.
    progress(IndexProgress {
        seen: counters.seen,
        parsed: counters.parsed,
        reused: counters.reused,
    });
    if cancel.is_cancelled() {
        store.begin_snapshot(snapshot)?;
        store.abandon_snapshot(
            snapshot,
            SnapshotStatus::Cancelled,
            Some("cancelled"),
            &counters,
        )?;
        return Ok(Attempt::Done(Box::new(IndexRun {
            outcome: RunOutcome::Cancelled,
            counters,
            discovery: discovery.into(),
        })));
    }

    match store.refresh_walk(snapshot, &counters, &base.id, &paths, &entries) {
        Ok(summary) => Ok(Attempt::Done(Box::new(IndexRun {
            outcome: RunOutcome::Completed(summary),
            counters,
            discovery: discovery.into(),
        }))),
        Err(e) => {
            // Nothing was written (one transaction). The full run below is
            // the safe way to a consistent list.
            tracing::debug!(error = %e, "in-place walk refused; running a full index");
            Ok(Attempt::Fallback)
        }
    }
}
