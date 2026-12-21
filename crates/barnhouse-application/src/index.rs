//! Index service: run incremental indexing and report index status.

use std::time::{Duration, Instant};

use barnhouse_config::{self as config, Config, RepositoryEntry};
use barnhouse_domain::ports::{AttributeReach, GitInspector, IndexStore, OpenMode, StoreProvider};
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
use crate::workspace::Check;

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

    /// `doctor`'s `index.freshness`: warns for a repository whose current
    /// snapshot is not at `HEAD` (the classification of the freshness labels,
    /// one `working_state` per repository) and for edits deferred in the
    /// refresh queue for longer than [`QUEUE_BACKLOG_SECONDS`]. Read-only:
    /// a read-only connection, no index lock.
    pub fn freshness_check(&self, layout: &WorkspaceLayout, now_unix: i64) -> Check {
        use crate::workspace::CheckStatus::{Pass, Warn};
        let unreadable = |what: String| {
            Check::new(
                "index.freshness",
                Warn,
                format!("cannot read index: {what}"),
            )
        };
        let cfg = match config::load(&layout.config_path()) {
            Ok(cfg) => cfg,
            Err(e) => return unreadable(e.to_string()),
        };
        let store = match self
            .stores
            .open(&layout.database_path(&cfg), OpenMode::ReadOnly)
        {
            Ok(store) => store,
            Err(e) => return unreadable(e.to_string()),
        };
        let mut problems = Vec::new();
        for entry in &cfg.repositories {
            let Ok(id) = RepositoryId::new(entry.id.clone()) else {
                continue;
            };
            let current = match store.current_snapshot(&id) {
                Ok(Some(current)) => current,
                Ok(None) => continue, // never indexed: `index.coverage` reports it
                Err(e) => {
                    problems.push(format!("cannot read index of `{}`: {e}", entry.id));
                    continue;
                }
            };
            let root = resolve_entry_path(layout, entry);
            let live = self.git.working_state(&root).ok();
            let (state, detail) = barnhouse_domain::classify_index_freshness(
                Some(&current),
                live.as_ref().map(barnhouse_domain::LiveGitState::from),
                PARSER_VERSION,
            );
            if state == FreshnessState::Stale {
                problems.push(format!(
                    "`{}`: {detail}; run `barnhouse index {}`",
                    entry.id, entry.id
                ));
            }
        }
        match store.queued_refresh_oldest() {
            Ok(rows) => {
                for (id, count, oldest) in rows {
                    let age = now_unix - oldest.unix_seconds();
                    if age > QUEUE_BACKLOG_SECONDS {
                        problems.push(format!(
                            "`{id}`: {count} deferred edit(s), the oldest {} min old; \
                             run `barnhouse db maintain` or `barnhouse index refresh`",
                            age / 60
                        ));
                    }
                }
            }
            Err(e) => problems.push(format!("cannot read the refresh queue: {e}")),
        }
        if problems.is_empty() {
            Check::new(
                "index.freshness",
                Pass,
                "every index is at HEAD; no refresh backlog",
            )
        } else {
            Check::new("index.freshness", Warn, problems.join("; "))
        }
    }
}

/// Deferred edits older than this (10 minutes) are a backlog.
pub const QUEUE_BACKLOG_SECONDS: i64 = 600;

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
    /// [`IndexService::index`]; with a `deadline`, a refresh that runs out
    /// of budget stops instead of reporting a cancellation.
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
            // First index of a new workspace: load without the hook lookup
            // indexes and build them once afterwards (still under the lock).
            let bulk = store.begin_bulk_load()?;
            let indexed =
                index_repository(&store, &git.root, &snapshot, &opts, cancel, &on_progress);
            if bulk {
                store.end_bulk_load()?;
            }
            match indexed {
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
    #[expect(
        clippy::too_many_arguments,
        reason = "takes more arguments than clippy allows; kept from the original allow"
    )]
    fn drain(
        &self,
        layout: &WorkspaceLayout,
        cfg: &Config,
        ws: &barnhouse_domain::WorkspaceId,
        store: &P::Store,
        entry: &RepositoryEntry,
        id: &RepositoryId,
        budget: &CancelToken,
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
    #[expect(
        clippy::too_many_arguments,
        reason = "takes more arguments than clippy allows; kept from the original allow"
    )]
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
        // Where attributes can hide a change, the files they reach are
        // checked too; where that is unknown, every file (ADR 0066).
        let hidden = match git.attribute_reach(&root, &state.paths) {
            Ok(AttributeReach::Nothing) => git.tracked_paths(&root, true).ok(),
            Ok(AttributeReach::Files(reached)) => git
                .tracked_paths(&root, true)
                .ok()
                .map(|flagged| flagged.into_iter().chain(reached).collect()),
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
    if state.head_commit.as_deref() != head {
        return None;
    }
    // Files a conversion attribute reaches are not verified (ADR 0066).
    let reached = match git.attribute_reach(root, &state.paths).ok()? {
        AttributeReach::Nothing => Vec::new(),
        AttributeReach::Files(reached) => reached,
        AttributeReach::Everything => return None,
    };
    // Files Git reports changed, and those a conversion attribute reaches,
    // are not in the set. A compact sorted set, not a `HashSet<String>`
    // (ADR 0070): it lives for the whole run.
    let hidden: std::collections::HashSet<&str> = state
        .paths
        .iter()
        .chain(&reached)
        .map(String::as_str)
        .collect();
    let mut builder = barnhouse_indexer::PathSetBuilder::new();
    git.for_each_tracked_path(root, false, &mut |p| {
        if !hidden.contains(p) {
            builder.push(p);
        }
    })
    .ok()?;
    let paths = builder.finish()?;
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
    let (state, detail) = barnhouse_domain::classify_index_freshness(
        current,
        live.map(barnhouse_domain::LiveGitState::from),
        PARSER_VERSION,
    );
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
