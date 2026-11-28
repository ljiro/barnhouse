//! Index service: run incremental indexing and report index status.

use std::time::Instant;

use barnhouse_config::{self as config, Config, RepositoryEntry};
use barnhouse_domain::ports::{GitInspector, IndexStore, OpenMode, StoreProvider};
use barnhouse_domain::{
    IndexCounters, LanguageCoverage, NewSnapshot, RepositoryId, RepositoryStatus, SnapshotSummary,
};
use barnhouse_indexer::{
    IndexOptions, IndexProgress, PARSER_VERSION, RunOutcome, index_repository,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FreshnessState {
    /// Indexed at the current HEAD with a clean working tree.
    Fresh,
    /// HEAD moved since the snapshot.
    Stale,
    /// Uncommitted changes exist (now or when indexed); content may differ.
    Dirty,
    NeverIndexed,
    /// The repository could not be inspected.
    Unavailable,
}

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

impl<P: StoreProvider + Clone, G: GitInspector + Clone> LocalIndexService<P, G> {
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
                .ok_or_else(|| AppError::NotFound(format!("repository `{id}` is not registered")))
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

impl<P: StoreProvider + Clone, G: GitInspector + Clone> IndexService for LocalIndexService<P, G> {
    #[tracing::instrument(name = "barnhouse.index", skip_all)]
    fn index(
        &self,
        layout: &WorkspaceLayout,
        request: &IndexRequest,
        cancel: &CancelToken,
        progress: &(dyn Fn(&str, IndexProgress) + Sync),
    ) -> AppResult<IndexReport> {
        let cfg = config::load(&layout.config_path())?;
        let targets = select(&cfg, &request.repositories)?;
        let ws = workspace_id(&cfg)?;
        let store = self.repos.open(layout, &cfg, OpenMode::ExistingOnly)?;
        let opts = options(&cfg, request.full_rebuild);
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

            let _lock = match layout.lock_index(&entry.id) {
                Ok(lock) => lock,
                Err(e) => {
                    results.push(skipped(IndexOutcome::Failed, e.to_string()));
                    continue;
                }
            };
            // Refresh the repository record (also guarantees it exists).
            let view = self.repos.refresh_entry(layout, &store, &ws, entry)?;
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
            tracing::info!(repository = %entry.id, "indexing");
            match index_repository(&store, &git.root, &snapshot, &opts, cancel, &on_progress) {
                Ok(run) => {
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
        }
        Ok(IndexReport {
            cancelled: cancel.is_cancelled(),
            results,
        })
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
            .map_err(|e| AppError::store("cannot open workspace database", e))?;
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
            let live = self.git.inspect(&resolve_entry_path(layout, entry));
            let freshness = freshness(current.as_ref(), live.as_ref().ok());
            out.push(RepositoryIndexStatus {
                repository_id: entry.id.clone(),
                current,
                latest_run: latest,
                coverage,
                freshness,
                parser_version: PARSER_VERSION,
            });
        }
        Ok(out)
    }
}

fn freshness(
    current: Option<&SnapshotSummary>,
    live: Option<&barnhouse_domain::GitSnapshot>,
) -> Freshness {
    let indexed_commit = current.and_then(|c| c.commit_sha.clone());
    let head_commit = live.and_then(|g| g.head_commit.clone());
    let (state, detail) = match (current, live) {
        (None, _) => (
            FreshnessState::NeverIndexed,
            "no complete snapshot".to_owned(),
        ),
        (Some(_), None) => (
            FreshnessState::Unavailable,
            "repository could not be inspected".to_owned(),
        ),
        (Some(c), Some(g)) => {
            if c.parser_version != PARSER_VERSION {
                (
                    FreshnessState::Stale,
                    "indexed with an older parser version; re-index".to_owned(),
                )
            } else if c.commit_sha != g.head_commit {
                (
                    FreshnessState::Stale,
                    "HEAD changed since indexing".to_owned(),
                )
            } else if !g.changes.is_clean() || c.dirty {
                (
                    FreshnessState::Dirty,
                    "uncommitted changes; indexed content may differ from the working tree"
                        .to_owned(),
                )
            } else {
                (FreshnessState::Fresh, "indexed at HEAD".to_owned())
            }
        }
    };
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
