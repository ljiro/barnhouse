//! Index service: run incremental indexing and report index status.

use std::time::{Duration, Instant};

use barnhouse_config::{self as config, Config, RepositoryEntry};
use barnhouse_domain::history::StoredCommit;
use barnhouse_domain::ports::{
    CommitLogRequest, CommitRecord, GitInspector, HistoryStore, IndexStore, OpenMode, StoreProvider,
};
use barnhouse_domain::{
    IndexCounters, LanguageCoverage, NewSnapshot, RepositoryId, RepositoryStatus, SnapshotSummary,
};
use barnhouse_indexer::{
    IndexError, IndexOptions, IndexProgress, PARSER_VERSION, RunOutcome, Verifiable,
    index_repository, refresh_paths,
};
use barnhouse_shared::{CancelToken, Timestamp, Uid};
use barnhouse_workspace::WorkspaceLayout;
use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::repository::{LocalRepositoryService, resolve_entry_path, workspace_id};

#[derive(Debug, Clone, Default)]
pub struct IndexRequest {
    /// Repository IDs to index; empty means every registered repository.
    pub repositories: Vec<String>,
    /// Re-read and re-parse everything, ignoring previous snapshots.
    pub full_rebuild: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IndexOutcome {
    Completed,
    Cancelled,
    /// Not indexed (missing, not a Git repository, or cancelled earlier).
    Skipped,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
pub struct RepositoryIndexResult {
    pub repository_id: String,
    pub outcome: IndexOutcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<SnapshotSummary>,
    pub counters: IndexCounters,
    pub duration_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct IndexReport {
    pub results: Vec<RepositoryIndexResult>,
    pub cancelled: bool,
}

impl IndexReport {
    pub fn any_failed(&self) -> bool {
        self.results
            .iter()
            .any(|r| r.outcome == IndexOutcome::Failed)
    }
}

/// Freshness of a repository's index (shared with knowledge backends).
pub use barnhouse_domain::IndexFreshness as FreshnessState;

#[derive(Debug, Clone, Serialize)]
pub struct Freshness {
    pub state: FreshnessState,
    pub head_commit: Option<String>,
    pub indexed_commit: Option<String>,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RepositoryIndexStatus {
    pub repository_id: String,
    pub current: Option<SnapshotSummary>,
    /// The most recent run, when it is not the current snapshot (e.g. cancelled).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_run: Option<SnapshotSummary>,
    pub coverage: Vec<LanguageCoverage>,
    pub freshness: Freshness,
    pub parser_version: &'static str,
    /// Indexed files that differ from the working tree, plus new files not
    /// yet indexed (`None` when not checked).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed_files: Option<u64>,
    /// Paths reported changed and waiting to be re-indexed.
    pub queued: u64,
}

/// Re-index reported paths without walking repositories.
#[derive(Debug, Clone, Default)]
pub struct RefreshRequest {
    /// Paths to queue first: absolute paths inside a registered repository,
    /// or `repo:relative/path`. Others are counted as ignored.
    pub paths: Vec<String>,
    /// Repositories whose queues to drain; empty means every repository
    /// with queued paths.
    pub repositories: Vec<String>,
    /// Stop starting new work after this long. Unfinished paths stay queued
    /// for the next refresh (or `barnhouse index`).
    pub budget: Option<Duration>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RefreshOutcome {
    /// The queue was drained.
    Refreshed,
    /// Nothing was queued.
    Idle,
    /// Another index run holds the repository's lock; it drains the queue
    /// before releasing it.
    Deferred,
    /// The budget ran out; the rest stays queued.
    Pending,
    /// HEAD or the parser version changed: an incremental full run was done.
    FullIndex,
    /// The repository is missing, not a Git repository, or never indexed.
    Skipped,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
pub struct RepositoryRefresh {
    pub repository_id: String,
    pub outcome: RefreshOutcome,
    /// Paths re-indexed (parsed or confirmed unchanged).
    pub refreshed: Vec<String>,
    /// Paths dropped from the index (deleted, ignored or excluded).
    pub removed: Vec<String>,
    /// Paths still queued afterwards.
    pub queued: u64,
    pub duration_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RefreshReport {
    pub repositories: Vec<RepositoryRefresh>,
    /// Requested paths outside every registered repository.
    pub ignored: u32,
}

/// Queued paths taken per refresh snapshot.
const REFRESH_BATCH: u32 = 256;
/// More changed files than this are handled by an incremental walk instead
/// of a targeted refresh.
const SYNC_MAX_TARGETED: usize = 256;
/// Repositories with more indexed files are not stat-checked per query.
const SYNC_MAX_CHECKED: usize = 200_000;
/// More untracked files than this are left to `barnhouse index` / `watch`.
const SYNC_MAX_UNTRACKED: usize = 1_000;
/// Commits read into the history (`[context] similar_commits`).
const HISTORY_COMMITS: u32 = 2_000;
/// A budgeted history read needs at least this much time left, and 1.5×
/// the previous read's duration.
const HISTORY_MIN_BUDGET: Duration = Duration::from_millis(300);
/// Stored commit subjects are cut to this many characters.
const HISTORY_SUBJECT_CHARS: usize = 72;
/// Distinct body search terms stored per commit.
const HISTORY_BODY_TERMS: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncOutcome {
    /// The index already matched the working tree.
    Current,
    /// Changed files were re-indexed.
    Refreshed,
    /// HEAD, the parser version or many files changed: incremental walk.
    FullIndex,
    /// Another index run holds the lock, or the budget ran out.
    Pending,
    /// Never indexed, missing, or too large to check per query.
    Skipped,
    Failed,
}

/// Result of checking one repository's index against its working tree.
#[derive(Debug, Clone, Serialize)]
pub struct RepositorySync {
    pub repository_id: String,
    pub outcome: SyncOutcome,
    /// Indexed files whose size or modification time was compared.
    pub checked: u64,
    /// Indexed files that changed or disappeared, plus new indexable files.
    pub changed: u64,
    /// The index matches the working tree (including uncommitted changes)
    /// as of this check.
    pub verified: bool,
    pub duration_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Indexing use cases shared by all adapters.
pub trait IndexService {
    /// Index repositories sequentially. Per-repository failures are reported
    /// in the result rather than aborting the remaining repositories.
    fn index(
        &self,
        layout: &WorkspaceLayout,
        request: &IndexRequest,
        cancel: &CancelToken,
        progress: &(dyn Fn(&str, IndexProgress) + Sync),
    ) -> AppResult<IndexReport>;

    /// Queue `request.paths` and re-index queued paths of the selected
    /// repositories into new snapshots. Never waits for another index run:
    /// whoever holds a repository's lock drains its queue before releasing.
    fn refresh(
        &self,
        layout: &WorkspaceLayout,
        request: &RefreshRequest,
        cancel: &CancelToken,
    ) -> AppResult<RefreshReport>;

    /// Compare each selected repository's index with its working tree (file
    /// size and modification time, untracked files, HEAD) and re-index what
    /// changed, within `budget`. Empty `repositories` means all.
    fn sync(
        &self,
        layout: &WorkspaceLayout,
        repositories: &[String],
        budget: Duration,
        cancel: &CancelToken,
    ) -> AppResult<Vec<RepositorySync>>;

    /// Read-only index status with freshness against live Git state.
    fn status(
        &self,
        layout: &WorkspaceLayout,
        repositories: &[String],
    ) -> AppResult<Vec<RepositoryIndexStatus>>;
}

#[derive(Debug, Clone)]
pub struct LocalIndexService<P, G> {
    stores: P,
    git: G,
    repos: LocalRepositoryService<P, G>,
}

impl<P: StoreProvider<Store: crate::stores::IndexStores> + Clone, G: GitInspector + Clone>
    LocalIndexService<P, G>
{
    pub fn new(stores: P, git: G) -> Self {
        Self {
            repos: LocalRepositoryService::new(stores.clone(), git.clone()),
            stores,
            git,
        }
    }
}

fn select<'c>(cfg: &'c Config, ids: &[String]) -> AppResult<Vec<&'c RepositoryEntry>> {
    if ids.is_empty() {
        return Ok(cfg.repositories.iter().collect());
    }
    ids.iter()
        .map(|id| {
            cfg.repositories
                .iter()
                .find(|r| &r.id == id)
                .ok_or_else(|| {
                    AppError::NotFound(barnhouse_shared::hints::unknown_repository(
                        id,
                        "is not registered",
                        cfg.repositories.iter().map(|r| r.id.as_str()),
                    ))
                })
        })
        .collect()
}

fn options(cfg: &Config, full_rebuild: bool) -> IndexOptions {
    IndexOptions {
        max_parallel_parsers: usize::try_from(cfg.indexing.max_parallel_parsers).unwrap_or(1),
        max_file_size_bytes: cfg.indexing.max_file_size_bytes,
        ignore_names: cfg.indexing.ignore.clone(),
        full_rebuild,
        ..IndexOptions::default()
    }
}

fn elapsed_ms(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}

impl<P: StoreProvider<Store: crate::stores::IndexStores> + Clone, G: GitInspector + Clone>
    IndexService for LocalIndexService<P, G>
{
    #[tracing::instrument(name = "barnhouse.index", skip_all)]
    fn index(
        &self,
        layout: &WorkspaceLayout,
        request: &IndexRequest,
        cancel: &CancelToken,
        progress: &(dyn Fn(&str, IndexProgress) + Sync),
    ) -> AppResult<IndexReport> {
        self.run_index(layout, request, cancel, progress, None)
    }

    fn refresh(
        &self,
        layout: &WorkspaceLayout,
        request: &RefreshRequest,
        cancel: &CancelToken,
    ) -> AppResult<RefreshReport> {
        let start = Instant::now();
        let cfg = config::load(&layout.config_path())?;
        let ws = workspace_id(&cfg)?;
        let store = self.repos.open(layout, &cfg, OpenMode::ExistingOnly)?;
        let roots = crate::agent::repository_roots(layout, &cfg);
        let mut ignored = 0u32;
        let mut queued: std::collections::BTreeMap<RepositoryId, Vec<String>> =
            std::collections::BTreeMap::new();
        for raw in &request.paths {
            match crate::agent::locate(raw, &roots) {
                Some((repo, path)) if barnhouse_indexer::is_valid_relative_path(&path) => {
                    queued.entry(repo).or_default().push(path);
                }
                _ => ignored += 1,
            }
        }
        for (repo, paths) in &queued {
            store.enqueue_refresh(repo, paths)?;
        }
        let selected: Vec<String> = if request.repositories.is_empty() {
            store
                .queued_refresh_counts()?
                .into_iter()
                .map(|(id, _)| id.to_string())
                // Entries of since unregistered repositories stay behind.
                .filter(|id| cfg.repositories.iter().any(|r| &r.id == id))
                .collect()
        } else {
            request.repositories.clone()
        };
        let targets = if selected.is_empty() {
            Vec::new() // `select` would mean "all"; nothing is queued.
        } else {
            select(&cfg, &selected)?
        };

        // Cancelled by the caller's token or when the budget runs out.
        let deadline = Deadline::new(
            request.budget.map(|b| b.saturating_sub(start.elapsed())),
            cancel,
        );
        let budget = &deadline.token;
        let ends = request.budget.map(|b| start + b);
        let stop = || budget.is_cancelled();

        let mut repositories = Vec::with_capacity(targets.len());
        for entry in targets {
            let begun = Instant::now();
            let id = RepositoryId::new(entry.id.clone())
                .map_err(|e| AppError::Internal(e.to_string()))?;
            let mut result = RepositoryRefresh {
                repository_id: entry.id.clone(),
                outcome: RefreshOutcome::Idle,
                refreshed: Vec::new(),
                removed: Vec::new(),
                queued: 0,
                duration_ms: 0,
                message: None,
            };
            let reason = match self.drain(
                layout,
                &cfg,
                &ws,
                &store,
                entry,
                &id,
                budget,
                ends,
                &stop,
                &mut result,
            ) {
                // Not the budget if the caller cancelled.
                Ok(r) if r.starts_with("budget") && cancel.is_cancelled() => "cancelled",
                Ok(r) => r,
                Err(e) => {
                    result.outcome = RefreshOutcome::Failed;
                    result.message = Some(e.to_string());
                    "error"
                }
            };
            // `drain` has released the lock: this sees every path deferred to it.
            let left = store.queued_refresh(&id, u32::MAX)?;
            log_left_queued(&id, reason, result.message.as_deref(), start, &left);
            result.queued = left.len() as u64;
            if result.queued > 0 && result.outcome == RefreshOutcome::Refreshed {
                result.outcome = RefreshOutcome::Pending;
            }
            result.duration_ms = elapsed_ms(begun);
            repositories.push(result);
        }
        drop(deadline);
        Ok(RefreshReport {
            repositories,
            ignored,
        })
    }

    fn sync(
        &self,
        layout: &WorkspaceLayout,
        repositories: &[String],
        budget: Duration,
        cancel: &CancelToken,
    ) -> AppResult<Vec<RepositorySync>> {
        let start = Instant::now();
        let cfg = config::load(&layout.config_path())?;
        let targets = select(&cfg, repositories)?;
        let store = self.repos.open(layout, &cfg, OpenMode::ExistingOnly)?;
        let opts = options(&cfg, false);
        let git = self.git.caching_flags(layout.cache_dir(&cfg));
        let mut out = Vec::with_capacity(targets.len());
        for entry in targets {
            let begun = Instant::now();
            let mut result = RepositorySync {
                repository_id: entry.id.clone(),
                outcome: SyncOutcome::Current,
                checked: 0,
                changed: 0,
                verified: false,
                duration_ms: 0,
                message: None,
            };
            let remaining = budget.saturating_sub(start.elapsed());
            if let Err(e) = self.sync_one(
                layout,
                &git,
                &store,
                entry,
                &opts,
                remaining,
                cancel,
                &mut result,
            ) {
                result.outcome = SyncOutcome::Failed;
                result.verified = false;
                result.message = Some(e.to_string());
            }
            result.duration_ms = elapsed_ms(begun);
            out.push(result);
        }
        Ok(out)
    }

    fn status(
        &self,
        layout: &WorkspaceLayout,
        repositories: &[String],
    ) -> AppResult<Vec<RepositoryIndexStatus>> {
        let cfg = config::load(&layout.config_path())?;
        let targets = select(&cfg, repositories)?;
        let store = self
            .stores
            .open(&layout.database_path(&cfg), OpenMode::ReadOnly)
            .map_err(|e| AppError::store_context("cannot open workspace database", e))?;
        let mut out = Vec::with_capacity(targets.len());
        for entry in targets {
            let id = RepositoryId::new(entry.id.clone())
                .map_err(|e| AppError::Internal(e.to_string()))?;
            let current = store.current_snapshot(&id)?;
            let latest = store
                .latest_snapshot(&id)?
                .filter(|l| current.as_ref().is_none_or(|c| c.id != l.id));
            let coverage = match &current {
                Some(c) => store.coverage(&c.id)?,
                None => Vec::new(),
            };
            let root = resolve_entry_path(layout, entry);
            let live = self.git.inspect(&root);
            let mut freshness = freshness(current.as_ref(), live.as_ref().ok());
            // At the indexed HEAD, compare files with the working tree
            // (read-only) instead of assuming uncommitted changes differ.
            let mut changed_files = None;
            if let (Some(c), Ok(g)) = (&current, &live)
                && matches!(
                    freshness.state,
                    FreshnessState::Fresh | FreshnessState::Dirty
                )
            {
                let versions = store.current_versions_unordered(&id)?;
                if versions.len() <= SYNC_MAX_CHECKED {
                    let opts = options(&cfg, false);
                    let (changed, checked) = detect_changes(
                        &self.git,
                        &root,
                        &versions,
                        &g.changes,
                        &opts,
                        &CancelToken::new(),
                        &|| false,
                    );
                    let complete = checked == Checked::All;
                    changed_files = Some(changed.len() as u64);
                    if !changed.is_empty() {
                        freshness.state = FreshnessState::Dirty;
                        freshness.detail = format!(
                            "{} file(s) changed since indexing; queries and `barnhouse index refresh` pick them up",
                            changed.len()
                        );
                    } else if complete && (c.dirty || !g.changes.is_clean()) {
                        freshness.state = FreshnessState::Fresh;
                        freshness.detail =
                            "indexed with uncommitted changes; matches the working tree".into();
                    }
                }
            }
            let queued = store.queued_refresh(&id, u32::MAX)?.len() as u64;
            out.push(RepositoryIndexStatus {
                repository_id: entry.id.clone(),
                current,
                latest_run: latest,
                coverage,
                freshness,
                parser_version: PARSER_VERSION,
                changed_files,
                queued,
            });
        }
        Ok(out)
    }
}

impl<P: StoreProvider<Store: crate::stores::IndexStores> + Clone, G: GitInspector + Clone>
    LocalIndexService<P, G>
{
    /// [`IndexService::index`]; with a `deadline`, history reads are
    /// skipped when too little time is left.
    fn run_index(
        &self,
        layout: &WorkspaceLayout,
        request: &IndexRequest,
        cancel: &CancelToken,
        progress: &(dyn Fn(&str, IndexProgress) + Sync),
        deadline: Option<Instant>,
    ) -> AppResult<IndexReport> {
        let cfg = config::load(&layout.config_path())?;
        let targets = select(&cfg, &request.repositories)?;
        let ws = workspace_id(&cfg)?;
        let store = self.repos.open(layout, &cfg, OpenMode::ExistingOnly)?;
        let opts = options(&cfg, request.full_rebuild);
        // The repository record and the set of files Git vouches for are read
        // one after the other: they share one `git status` (the vouching rule
        // ignores files written in the last two seconds, more than the status
        // may be old).
        let git_now = self.git.sharing_status();
        let repos = LocalRepositoryService::new(self.stores.clone(), git_now.clone());
        let mut results = Vec::with_capacity(targets.len());

        for entry in targets {
            let start = Instant::now();
            let skipped = |outcome, message: String| RepositoryIndexResult {
                repository_id: entry.id.clone(),
                outcome,
                snapshot: None,
                counters: IndexCounters::default(),
                duration_ms: elapsed_ms(start),
                message: Some(message),
            };
            if cancel.is_cancelled() {
                results.push(skipped(
                    IndexOutcome::Skipped,
                    "cancelled before start".into(),
                ));
                continue;
            }

            // Wait out edit refreshes from hooks; a running index still refuses.
            let lock =
                match layout.lock_index_waiting(&entry.id, barnhouse_workspace::INDEX_LOCK_WAIT) {
                    Ok(lock) => lock,
                    Err(e) => {
                        results.push(skipped(IndexOutcome::Failed, e.to_string()));
                        continue;
                    }
                };
            // Refresh the repository record (also guarantees it exists).
            let view = repos.refresh_entry(layout, &store, &ws, entry)?;
            let git = match (view.status, view.git) {
                (RepositoryStatus::Active, Some(git)) => git,
                (_, _) => {
                    let why = view
                        .problem
                        .unwrap_or_else(|| format!("repository is {}", view.status));
                    results.push(skipped(IndexOutcome::Skipped, why));
                    continue;
                }
            };

            let id = RepositoryId::new(entry.id.clone())
                .map_err(|e| AppError::Internal(e.to_string()))?;
            let snapshot = NewSnapshot {
                id: Uid::new(),
                job_id: Uid::new(),
                repository_id: id,
                commit_sha: git.head_commit.clone(),
                branch: git.branch.clone(),
                dirty: !git.changes.is_clean(),
                parser_version: PARSER_VERSION.to_owned(),
                full_rebuild: request.full_rebuild,
                started_at: Timestamp::now(),
            };
            let on_progress = |p: IndexProgress| progress(&entry.id, p);
            let opts = IndexOptions {
                verifiable: verifiable(&git_now, &git.root, snapshot.commit_sha.as_deref()),
                ..opts.clone()
            };
            // Paths queued before the walk starts are observed by it.
            let queued_through = store
                .queued_refresh(&snapshot.repository_id, u32::MAX)?
                .last()
                .map(|(id, _)| *id);
            tracing::info!(repository = %entry.id, "indexing");
            let mut read_history = false;
            match index_repository(&store, &git.root, &snapshot, &opts, cancel, &on_progress) {
                Ok(run) => {
                    if let (RunOutcome::Completed(_), Some(max)) = (&run.outcome, queued_through) {
                        store.dequeue_refresh_through(&snapshot.repository_id, max)?;
                    }
                    let (outcome, snap, message) = match run.outcome {
                        RunOutcome::Completed(s) => (IndexOutcome::Completed, Some(s), None),
                        RunOutcome::Cancelled => (
                            IndexOutcome::Cancelled,
                            None,
                            Some("cancelled; the previous snapshot remains current".into()),
                        ),
                    };
                    let mut message = message;
                    if run.discovery.excluded_secrets > 0 && message.is_none() {
                        message = Some(format!(
                            "{} secret-like file(s) excluded",
                            run.discovery.excluded_secrets
                        ));
                    }
                    read_history = outcome == IndexOutcome::Completed;
                    results.push(RepositoryIndexResult {
                        repository_id: entry.id.clone(),
                        outcome,
                        snapshot: snap,
                        counters: run.counters,
                        duration_ms: elapsed_ms(start),
                        message,
                    });
                }
                Err(e) => {
                    tracing::warn!(repository = %entry.id, error = %e, "indexing failed");
                    results.push(skipped(IndexOutcome::Failed, e.to_string()));
                }
            }
            drop(lock);
            // Commit history after releasing the lock: `git log` may take up
            // to its timeout, and edit refreshes should not wait for it. It
            // is stored under the completed snapshot's commit, which counts
            // only while that snapshot is current.
            if read_history && let Some(r) = results.last_mut() {
                if let Some(note) = sync_history(
                    &store,
                    &self.git,
                    &cfg,
                    &snapshot.repository_id,
                    &git.root,
                    snapshot.commit_sha.as_deref(),
                    cancel,
                    deadline,
                ) {
                    add_note(&mut r.message, note);
                }
                r.duration_ms = elapsed_ms(start);
            }
            // Edit refreshes that found the lock held during the walk left
            // their paths for this run ("deferred"); refresh them now, as
            // any other lock holder does after releasing it.
            let mut reason = "budget after index";
            if !cancel.is_cancelled() {
                let mut drained = RepositoryRefresh {
                    repository_id: entry.id.clone(),
                    outcome: RefreshOutcome::Idle,
                    refreshed: Vec::new(),
                    removed: Vec::new(),
                    queued: 0,
                    duration_ms: 0,
                    message: None,
                };
                let stop = || cancel.is_cancelled();
                match self.drain(
                    layout,
                    &cfg,
                    &ws,
                    &store,
                    entry,
                    &snapshot.repository_id,
                    cancel,
                    deadline,
                    &stop,
                    &mut drained,
                ) {
                    Ok(r) => reason = r,
                    Err(e) => {
                        reason = "error";
                        tracing::warn!(repository = %entry.id, error = %e, "refresh after indexing failed");
                    }
                }
            }
            if deadline.is_none() && reason.starts_with("budget") {
                reason = "cancelled";
            }
            if let Ok(left) = store.queued_refresh(&snapshot.repository_id, u32::MAX) {
                log_left_queued(&snapshot.repository_id, reason, None, start, &left);
            }
        }
        Ok(IndexReport {
            cancelled: cancel.is_cancelled(),
            results,
        })
    }

    /// Drain one repository's refresh queue. Holding the lock, take batches
    /// until the queue is empty; after releasing it, look once more, because
    /// a path queued while the lock was held was left for this holder.
    /// Returns why it stopped, for [`log_left_queued`].
    #[allow(clippy::too_many_arguments)]
    fn drain(
        &self,
        layout: &WorkspaceLayout,
        cfg: &Config,
        ws: &barnhouse_domain::WorkspaceId,
        store: &P::Store,
        entry: &RepositoryEntry,
        id: &RepositoryId,
        budget: &CancelToken,
        deadline: Option<Instant>,
        stop: &dyn Fn() -> bool,
        result: &mut RepositoryRefresh,
    ) -> AppResult<&'static str> {
        let opts = options(cfg, false);
        loop {
            if store.queued_refresh(id, 1)?.is_empty() {
                return Ok("queued after drain");
            }
            if stop() {
                result.outcome = RefreshOutcome::Pending;
                return Ok("budget before lock");
            }
            let Ok(lock) = layout.lock_index(&entry.id) else {
                result.outcome = RefreshOutcome::Deferred;
                result.message =
                    Some("another index run holds the lock; it refreshes these".into());
                return Ok("deferred to holder");
            };
            let view = self.repos.refresh_entry_basic(layout, store, ws, entry)?;
            let git = match (view.status, view.git) {
                (RepositoryStatus::Active, Some(git)) => git,
                _ => {
                    result.outcome = RefreshOutcome::Skipped;
                    result.message = Some(
                        view.problem
                            .unwrap_or_else(|| format!("repository is {}", view.status)),
                    );
                    return Ok("skipped");
                }
            };
            let current = store.current_snapshot(id)?;
            let Some(current) = current else {
                result.outcome = RefreshOutcome::Skipped;
                result.message = Some("never indexed; run `barnhouse index`".into());
                return Ok("skipped");
            };
            let snapshot = |full: bool| NewSnapshot {
                id: Uid::new(),
                job_id: Uid::new(),
                repository_id: id.clone(),
                commit_sha: git.head_commit.clone(),
                branch: git.branch.clone(),
                dirty: !git.changes.is_clean(),
                parser_version: PARSER_VERSION.to_owned(),
                full_rebuild: full,
                started_at: Timestamp::now(),
            };
            if current.commit_sha != git.head_commit || current.parser_version != PARSER_VERSION {
                // Other files may have changed too: walk (with mtime reuse).
                let through = store.queued_refresh(id, u32::MAX)?.last().map(|(i, _)| *i);
                let walk = IndexOptions {
                    verifiable: verifiable(&self.git, &git.root, git.head_commit.as_deref()),
                    ..opts.clone()
                };
                let run =
                    index_repository(store, &git.root, &snapshot(false), &walk, budget, &|_| {})
                        .map_err(|e| AppError::Internal(e.to_string()))?;
                if let (RunOutcome::Completed(_), Some(max)) = (&run.outcome, through) {
                    store.dequeue_refresh_through(id, max)?;
                    result.outcome = RefreshOutcome::FullIndex;
                    if let Some(note) = sync_history(
                        store,
                        &self.git,
                        cfg,
                        id,
                        &git.root,
                        git.head_commit.as_deref(),
                        budget,
                        deadline,
                    ) {
                        add_note(&mut result.message, note);
                    }
                } else {
                    result.outcome = RefreshOutcome::Pending;
                    return Ok("budget in full index");
                }
            } else {
                loop {
                    let batch = store.queued_refresh(id, REFRESH_BATCH)?;
                    if batch.is_empty() {
                        break;
                    }
                    if stop() {
                        result.outcome = RefreshOutcome::Pending;
                        return Ok("budget in batch");
                    }
                    let paths: Vec<String> = batch.iter().map(|(_, p)| p.clone()).collect();
                    let run = match refresh_paths(
                        store,
                        &git.root,
                        &snapshot(false),
                        &opts,
                        &paths,
                        budget,
                    ) {
                        Ok(run) => run,
                        Err(IndexError::Store(e)) => return Err(e.into()),
                        Err(e) => return Err(AppError::Internal(e.to_string())),
                    };
                    if run.outcome == RunOutcome::Cancelled {
                        result.outcome = RefreshOutcome::Pending;
                        return Ok("budget in batch");
                    }
                    let ids: Vec<i64> = batch.iter().map(|(i, _)| *i).collect();
                    store.dequeue_refresh(&ids)?;
                    for p in run.refreshed {
                        if !result.refreshed.contains(&p) {
                            result.refreshed.push(p);
                        }
                    }
                    result.removed.extend(run.removed);
                    result.removed.extend(run.rejected);
                    if result.outcome != RefreshOutcome::FullIndex {
                        result.outcome = RefreshOutcome::Refreshed;
                    }
                }
            }
            drop(lock);
        }
    }

    /// See [`IndexService::sync`].
    #[allow(clippy::too_many_arguments)]
    fn sync_one(
        &self,
        layout: &WorkspaceLayout,
        git: &G,
        store: &P::Store,
        entry: &RepositoryEntry,
        opts: &IndexOptions,
        budget: Duration,
        cancel: &CancelToken,
        result: &mut RepositorySync,
    ) -> AppResult<()> {
        let id =
            RepositoryId::new(entry.id.clone()).map_err(|e| AppError::Internal(e.to_string()))?;
        let skip = |result: &mut RepositorySync, why: &str| {
            result.outcome = SyncOutcome::Skipped;
            result.message = Some(why.to_owned());
        };
        let Some(current) = store.current_snapshot(&id)? else {
            skip(result, "never indexed");
            return Ok(());
        };
        let root = resolve_entry_path(layout, entry);
        let Ok(state) = git.working_state(&root) else {
            skip(result, "repository could not be inspected");
            return Ok(());
        };
        let ends = Instant::now() + budget;
        let walk = |result: &mut RepositorySync| -> AppResult<()> {
            let report = self.run_index(
                layout,
                &IndexRequest {
                    repositories: vec![entry.id.clone()],
                    full_rebuild: false,
                },
                &Deadline::new(Some(budget), cancel).token,
                &|_, _| {},
                Some(ends),
            )?;
            let r = &report.results[0];
            match r.outcome {
                IndexOutcome::Completed => {
                    result.outcome = SyncOutcome::FullIndex;
                    result.changed = r.counters.parsed + r.counters.deleted;
                    result.verified = true;
                    result.message = r.message.clone();
                }
                _ => {
                    result.outcome = SyncOutcome::Pending;
                    result.message = r.message.clone();
                }
            }
            Ok(())
        };
        if current.commit_sha != state.head_commit || current.parser_version != PARSER_VERSION {
            return walk(result);
        }

        // Only files Git cannot vouch for: those it reports or hides, and
        // those indexed while it could not vouch for them.
        // Where attributes can hide a change, every file is checked.
        let hidden = match git.can_hide_changes(&root, &state.paths) {
            Ok(false) => git.tracked_paths(&root, true).ok(),
            _ => None,
        };
        let versions = match hidden {
            Some(hidden) => {
                let paths: Vec<String> = state.paths.into_iter().chain(hidden).collect();
                store.versions_to_check(&id, &paths)?
            }
            None => store.current_versions_unordered(&id)?,
        };
        if versions.len() > SYNC_MAX_CHECKED {
            skip(
                result,
                "too many files to check per query; use `barnhouse watch`",
            );
            return Ok(());
        }
        result.checked = versions.len() as u64;
        let stop = || cancel.is_cancelled() || Instant::now() >= ends;
        let (changed, checked) =
            detect_changes(git, &root, &versions, &state.changes, opts, cancel, &stop);
        let complete = checked == Checked::All;
        match checked {
            Checked::All => {}
            Checked::NotUntracked => {
                result.message = Some(format!(
                    "more than {SYNC_MAX_UNTRACKED} untracked files; new files are indexed by `barnhouse index`"
                ));
            }
            Checked::Stopped => {
                result.outcome = SyncOutcome::Pending;
                result.message = Some("stopped before every file was checked".into());
            }
        }
        // Versions come unordered; refresh requests keep their sorted order.
        let mut changed = changed;
        changed.sort_unstable();
        result.changed = changed.len() as u64;
        if changed.is_empty() {
            result.verified = complete;
            return Ok(());
        }
        if changed.len() > SYNC_MAX_TARGETED {
            return walk(result);
        }
        let report = self.refresh(
            layout,
            &RefreshRequest {
                paths: changed
                    .iter()
                    .map(|p| format!("{}:{p}", entry.id))
                    .collect(),
                repositories: vec![entry.id.clone()],
                budget: Some(ends.saturating_duration_since(Instant::now())),
            },
            cancel,
        )?;
        let r = &report.repositories[0];
        match r.outcome {
            RefreshOutcome::Refreshed | RefreshOutcome::FullIndex => {
                result.outcome = SyncOutcome::Refreshed;
                result.verified = complete && r.queued == 0;
            }
            RefreshOutcome::Failed => {
                result.outcome = SyncOutcome::Failed;
                result.message = r.message.clone();
            }
            _ => {
                result.outcome = SyncOutcome::Pending;
                result.message = r
                    .message
                    .clone()
                    .or(Some(format!("{} file(s) still queued", r.queued)));
            }
        }
        Ok(())
    }
}

/// One diagnostic record per process that leaves paths queued, saying why
/// (written only with `BARNHOUSE_DIAG_FILE` or `-vv`).
fn log_left_queued(
    repository: &RepositoryId,
    reason: &str,
    error: Option<&str>,
    start: Instant,
    left: &[(i64, String)],
) {
    if left.is_empty() {
        return;
    }
    let paths: Vec<&str> = left.iter().take(50).map(|(_, p)| p.as_str()).collect();
    tracing::debug!(
        target: "barnhouse::diag",
        pid = std::process::id(),
        repository = %repository,
        reason,
        error,
        elapsed_ms = elapsed_ms(start),
        remaining = left.len(),
        paths = %paths.join("\n"),
        "paths left queued"
    );
}

/// Append a non-fatal note to a result message.
fn add_note(message: &mut Option<String>, note: String) {
    *message = Some(match message.take() {
        Some(m) => format!("{m}; {note}"),
        None => note,
    });
}

/// Re-read a repository's commit history (`[context] similar_commits` or a
/// positive `ranking.change_frequency`)
/// when it was read at another HEAD than `head`, the commit of the snapshot
/// just completed. At an unchanged HEAD this costs one `history_head`
/// lookup. With a `deadline`, the read is skipped unless at least
/// `max(300 ms, 1.5 × the last read)` is left. Never fails: a skipped or
/// failed read keeps the old history (ignored by searches, which only use a
/// history read at the current snapshot's commit) and returns a note.
///
/// May run without the index lock: if another run made a newer snapshot
/// current meanwhile, the read is skipped (checked before reading and
/// before storing); should it still land, the gate ignores it and the next
/// index at the newer commit reads it again. `replace_history` is one
/// write transaction, so concurrent stores never mix.
#[allow(clippy::too_many_arguments)]
fn sync_history<S: HistoryStore + IndexStore + ?Sized, G: GitInspector + ?Sized>(
    store: &S,
    git: &G,
    cfg: &Config,
    id: &RepositoryId,
    root: &std::path::Path,
    head: Option<&str>,
    cancel: &CancelToken,
    deadline: Option<Instant>,
) -> Option<String> {
    // The history serves similar-commit evidence and the change-frequency
    // prior.
    if !cfg
        .context
        .as_ref()
        .is_some_and(|c| c.similar_commits || c.ranking.change_frequency > 0.0)
    {
        return None;
    }
    let Some(head) = head else {
        return Some("commit history not read: the snapshot has no commit".into());
    };
    match store.history_head(id) {
        Ok(Some(h)) if h == head => return None,
        Ok(_) => {}
        Err(e) => {
            tracing::warn!(repository = %id, error = %e, "commit history not checked");
            return Some(format!("commit history not checked: {e}"));
        }
    }
    if cancel.is_cancelled() {
        return Some("commit history not read: cancelled".into());
    }
    let timeout = match deadline {
        None => None,
        Some(d) => {
            let left = d.saturating_duration_since(Instant::now());
            let last = store.history_read_ms(id).ok().flatten().unwrap_or(0);
            let need = HISTORY_MIN_BUDGET.max(Duration::from_millis(last.saturating_mul(3) / 2));
            if left < need {
                return Some(
                    "commit history not read: too little time left; the next index reads it".into(),
                );
            }
            Some(left)
        }
    };
    if superseded(store, id, head) {
        return Some(SUPERSEDED.into());
    }
    let start = Instant::now();
    let records = match git.recent_commits(
        root,
        // At the snapshot's commit, not HEAD: a commit or checkout since the
        // snapshot must not put newer commits in its history.
        &CommitLogRequest {
            revision: head.to_owned(),
            limit: HISTORY_COMMITS,
            timeout,
        },
    ) {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!(repository = %id, error = %e, "commit history not read");
            return Some(format!("commit history not read: {e}"));
        }
    };
    let read_ms = elapsed_ms(start);
    if cancel.is_cancelled() {
        return Some("commit history not stored: cancelled".into());
    }
    if superseded(store, id, head) {
        return Some(SUPERSEDED.into());
    }
    let commits: Vec<StoredCommit> = records.into_iter().map(stored_commit).collect();
    match store.replace_history(id, head, &commits, read_ms) {
        Ok(()) => None,
        Err(e) => {
            tracing::warn!(repository = %id, error = %e, "commit history not stored");
            Some(format!("commit history not stored: {e}"))
        }
    }
}

const SUPERSEDED: &str = "commit history not read: a newer snapshot is current";

/// Whether the repository's current snapshot is no longer at `head` (a
/// concurrent run completed another). A failed lookup is not treated as
/// superseded: the gate still ignores a history at a stale commit.
fn superseded<S: IndexStore + ?Sized>(store: &S, id: &RepositoryId, head: &str) -> bool {
    matches!(
        store.current_snapshot(id),
        Ok(Some(s)) if s.commit_sha.as_deref() != Some(head)
    )
}

/// A commit as stored: a bounded, screened subject and search terms only
/// (never the raw body). A subject that looks like a credential is stored
/// as `[withheld]` without terms; a body that does keeps no terms.
/// Email addresses are not stored: in the subject they become `[email]`
/// (the subject still reads as a sentence and shows that something was
/// removed), and they are not search terms.
fn stored_commit(c: CommitRecord) -> StoredCommit {
    let withheld =
        barnhouse_domain::activity::summarize(&c.subject).as_deref() == Some("[withheld]");
    let summary = if withheld {
        Some("[withheld]".to_owned())
    } else {
        barnhouse_domain::activity::summarize(&without_emails(&c.subject, "[email]"))
    };
    let subject = match summary {
        Some(s) if !withheld && s.chars().count() > HISTORY_SUBJECT_CHARS => {
            let cut: String = s.chars().take(HISTORY_SUBJECT_CHARS - 1).collect();
            format!("{cut}…")
        }
        Some(s) => s,
        None => String::new(),
    };
    let subject_terms = if withheld {
        String::new()
    } else {
        history_terms(&without_emails(&c.subject, " "), usize::MAX)
    };
    let body_terms = if barnhouse_shared::secrets::find_secrets(&c.body).is_empty() {
        history_terms(
            &without_emails(&without_identity_trailers(&c.body), " "),
            HISTORY_BODY_TERMS,
        )
    } else {
        String::new()
    };
    StoredCommit {
        sha: c.sha,
        committed_at: c.committed_at,
        subject,
        subject_terms,
        body_terms,
        paths: c.paths,
    }
}

/// `body` without trailer lines that name a person by email
/// (`Signed-off-by: Name <a@b>`, `Co-authored-by:`, `Reviewed-by:` and so
/// on): names and addresses are not search terms and are not stored.
fn without_identity_trailers(body: &str) -> String {
    body.lines()
        .filter(|line| !is_identity_trailer(line))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether `line` matches `^[A-Za-z][A-Za-z-]*: .*<[^>]*@[^>]*>\s*$`.
fn is_identity_trailer(line: &str) -> bool {
    let Some((key, value)) = line.split_once(": ") else {
        return false;
    };
    let key_ok = key.starts_with(|c: char| c.is_ascii_alphabetic())
        && key.chars().all(|c| c.is_ascii_alphabetic() || c == '-');
    let Some(rest) = value.trim_end().strip_suffix('>') else {
        return false;
    };
    // `<[^>]*@[^>]*` before the final `>`: after the last other `>`, some
    // `<` followed by text holding an `@`.
    let tail = rest.rsplit_once('>').map_or(rest, |(_, t)| t);
    let Some((_, addr)) = tail.split_once('<') else {
        return false;
    };
    key_ok && addr.contains('@')
}

/// `text` with every whitespace-separated word that holds an email address
/// replaced by `replacement`; whitespace is kept.
fn without_emails(text: &str, replacement: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word_start = None;
    for (i, c) in text.char_indices().chain([(text.len(), ' ')]) {
        if c.is_whitespace() {
            if let Some(s) = word_start.take() {
                let word = &text[s..i];
                out.push_str(if holds_email(word) { replacement } else { word });
            }
            if i < text.len() {
                out.push(c);
            }
        } else if word_start.is_none() {
            word_start = Some(i);
        }
    }
    out
}

/// Whether `word` (no whitespace) holds `local@domain.tld`: a local-part
/// character before an `@`, then a domain of letters, digits and `-` with
/// at least one dot, ending in a label of two or more letters. Version pins
/// such as `lodash@4.17.21` do not match.
fn holds_email(word: &str) -> bool {
    word.match_indices('@').any(|(at, _)| {
        let local_ok = word[..at]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || "._%+-".contains(c));
        let domain: &str = {
            let rest = &word[at + 1..];
            let end = rest
                .find(|c: char| !(c.is_alphanumeric() || c == '-' || c == '.'))
                .unwrap_or(rest.len());
            rest[..end].trim_end_matches('.')
        };
        let labels: Vec<&str> = domain.split('.').collect();
        local_ok
            && labels.len() >= 2
            && labels.iter().all(|l| !l.is_empty())
            && labels
                .last()
                .is_some_and(|tld| tld.chars().count() >= 2 && tld.chars().all(char::is_alphabetic))
    })
}

/// Distinct search tokens (the full-text index's tokenizer), space separated.
fn history_terms(text: &str, max: usize) -> String {
    let mut seen = std::collections::HashSet::new();
    barnhouse_domain::search::search_tokens(text)
        .into_iter()
        .filter(|t| seen.insert(t.clone()))
        .take(max)
        .collect::<Vec<_>>()
        .join(" ")
}

/// The files a full run may mark as verified: ordinary tracked files that
/// Git reports no change for, at the commit the snapshot is labelled with.
/// `None` (verify nothing) when that cannot be established.
fn verifiable<G: GitInspector + ?Sized>(
    git: &G,
    root: &std::path::Path,
    head: Option<&str>,
) -> Option<std::sync::Arc<Verifiable>> {
    // Status paths are relative to the top of the working tree.
    if !root.join(".git").exists() {
        return None;
    }
    let taken_ns = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_nanos()).ok())?;
    let state = git.working_state(root).ok()?;
    if state.head_commit.as_deref() != head || git.can_hide_changes(root, &state.paths).ok()? {
        return None;
    }
    let mut paths: std::collections::HashSet<String> =
        git.tracked_paths(root, false).ok()?.into_iter().collect();
    for reported in &state.paths {
        paths.remove(reported);
    }
    Some(std::sync::Arc::new(Verifiable { paths, taken_ns }))
}

/// How far [`detect_changes`] got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Checked {
    All,
    /// Too many untracked files to look for new ones.
    NotUntracked,
    /// `stop` asked to end early.
    Stopped,
}

/// Indexed files among `versions` whose size or modification time changed (or
/// that are gone) and new untracked files a full run would index.
fn detect_changes<G: GitInspector + ?Sized>(
    git: &G,
    root: &std::path::Path,
    versions: &[barnhouse_domain::BaselineFile],
    changes: &barnhouse_domain::WorkingTreeChanges,
    opts: &IndexOptions,
    cancel: &CancelToken,
    stop: &dyn Fn() -> bool,
) -> (Vec<String>, Checked) {
    let mut changed = Vec::new();
    for v in versions {
        if stop() {
            return (changed, Checked::Stopped);
        }
        if !matches_disk(root, v) {
            changed.push(v.path.clone());
        }
    }
    if changes.untracked == 0 {
        return (changed, Checked::All);
    }
    let untracked = git
        .untracked_paths(root, SYNC_MAX_UNTRACKED)
        .unwrap_or_default();
    if untracked.len() > SYNC_MAX_UNTRACKED {
        return (changed, Checked::NotUntracked);
    }
    let known: std::collections::HashSet<&str> = versions.iter().map(|v| v.path.as_str()).collect();
    let new: Vec<String> = untracked
        .into_iter()
        .filter(|p| !known.contains(p.as_str()))
        .filter(|p| barnhouse_indexer::is_valid_relative_path(p))
        .collect();
    if !new.is_empty() {
        // Only files a full run would index (ignore rules, secrets,
        // symlinks) count as missing from the index.
        let only = barnhouse_indexer::DiscoveryOptions {
            ignore_names: opts.ignore_names.clone(),
            only: Some(new),
        };
        barnhouse_indexer::discover(root, &only, cancel, |c| changed.push(c.path));
    }
    (changed, Checked::All)
}

/// Whether an indexed file version still matches the file on disk by size and
/// modification time (a symlink or non-file no longer matches).
fn matches_disk(root: &std::path::Path, v: &barnhouse_domain::BaselineFile) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(root.join(&v.path)) else {
        return false;
    };
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_nanos()).ok());
    meta.is_file() && meta.len() == v.size_bytes && v.mtime_ns.is_some() && mtime == v.mtime_ns
}

/// A token cancelled when `cancel` is, or once `budget` has elapsed. The
/// watchdog thread ends when the guard is dropped.
struct Deadline {
    token: CancelToken,
    _done: std::sync::mpsc::Sender<()>,
}

impl Deadline {
    fn new(budget: Option<Duration>, cancel: &CancelToken) -> Self {
        let token = CancelToken::new();
        let (done, watchdog) = std::sync::mpsc::channel::<()>();
        let (t, outer) = (token.clone(), cancel.clone());
        let deadline = budget.map(|b| Instant::now() + b);
        std::thread::spawn(move || {
            loop {
                if outer.is_cancelled() || deadline.is_some_and(|d| Instant::now() >= d) {
                    t.cancel();
                    return;
                }
                let tick = deadline
                    .map_or(Duration::from_millis(20), |d| {
                        d.saturating_duration_since(Instant::now())
                    })
                    .min(Duration::from_millis(20));
                match watchdog.recv_timeout(tick) {
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    _ => return, // guard dropped
                }
            }
        });
        if cancel.is_cancelled() || budget.is_some_and(|b| b.is_zero()) {
            token.cancel();
        }
        Self { token, _done: done }
    }
}

fn freshness(
    current: Option<&SnapshotSummary>,
    live: Option<&barnhouse_domain::GitSnapshot>,
) -> Freshness {
    let indexed_commit = current.and_then(|c| c.commit_sha.clone());
    let head_commit = live.and_then(|g| g.head_commit.clone());
    let (state, detail) = barnhouse_domain::classify_index_freshness(current, live, PARSER_VERSION);
    let detail = detail.to_owned();
    Freshness {
        state,
        head_commit,
        indexed_commit,
        detail,
    }
}

#[cfg(test)]
#[path = "index_tests.rs"]
mod tests;
