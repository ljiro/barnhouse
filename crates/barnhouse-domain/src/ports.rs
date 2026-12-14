//! Infrastructure ports. Application services depend on these traits;
//! infrastructure crates (e.g. `barnhouse-database`) implement them.
//!
//! No SQLite-specific types may appear here.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::event::Event;
use crate::git::GitSnapshot;
use crate::index::{
    BaselineFile, IndexCounters, LanguageCoverage, NewSnapshot, SnapshotEntry, SnapshotStatus,
    SnapshotSummary, StoredFile,
};
use crate::repository::{Repository, RepositoryId};
use crate::workspace::{Workspace, WorkspaceId};

/// Errors surfaced by a persistence adapter, expressed without leaking the
/// underlying storage technology.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The database file does not exist. Missing records use
    /// [`StoreError::RecordNotFound`].
    #[error("database not found at {path}")]
    NotFound { path: String },
    /// A record (memory, task, packet, ...) does not exist; the text names it.
    #[error("{0} not found")]
    RecordNotFound(String),
    #[error(
        "database schema version {found} is newer than this build supports ({supported}); \
         upgrade Barnhouse"
    )]
    SchemaTooNew { found: u32, supported: u32 },
    #[error(
        "applied migration {version} ({name}) does not match the bundled migration; \
         the database may have been modified or created by an incompatible build"
    )]
    MigrationMismatch { version: u32, name: String },
    #[error("record already exists: {0}")]
    Conflict(String),
    #[error("stored data is invalid: {0}")]
    Corrupt(String),
    #[error("storage error: {0}")]
    Backend(String),
}

/// How a store should be opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenMode {
    /// Create the database file if it does not exist, then apply migrations.
    CreateIfMissing,
    /// Fail with [`StoreError::NotFound`] if the database does not exist;
    /// apply pending migrations otherwise.
    ExistingOnly,
    /// Open without modifying anything (no migrations, no writes). Used by
    /// diagnostics such as `barnhouse doctor`.
    ReadOnly,
}

/// Schema migration status of a store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SchemaStatus {
    pub current_version: u32,
    pub latest_version: u32,
    pub applied: Vec<AppliedMigration>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppliedMigration {
    pub version: u32,
    pub name: String,
    pub applied_at: String,
}

/// Results of storage-level health checks (used by `barnhouse doctor`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoreHealth {
    /// Messages from the storage integrity check; empty means healthy.
    pub integrity_errors: Vec<String>,
    /// Number of foreign-key violations detected.
    pub foreign_key_violations: u64,
    pub foreign_keys_enabled: bool,
    pub journal_mode: String,
    pub size_bytes: u64,
    /// Whether full-text search (needed from M4) is available.
    pub fts5_available: bool,
    /// Storage engine version string, for diagnostics.
    pub engine_version: String,
}

/// Persistence for workspaces and audit events.
pub trait WorkspaceStore {
    /// Insert a workspace and its initialization event atomically.
    /// Returns [`StoreError::Conflict`] if a workspace with the same ID exists.
    fn create_workspace(
        &self,
        workspace: &Workspace,
        config_json: &str,
        event: &Event,
    ) -> Result<(), StoreError>;

    fn get_workspace(&self, id: &WorkspaceId) -> Result<Option<Workspace>, StoreError>;

    fn list_workspaces(&self) -> Result<Vec<Workspace>, StoreError>;

    fn count_events(&self, workspace_id: &WorkspaceId) -> Result<u64, StoreError>;

    fn schema_status(&self) -> Result<SchemaStatus, StoreError>;

    fn health(&self) -> Result<StoreHealth, StoreError>;
}

/// Persistence for repository records.
pub trait RepositoryStore {
    /// Insert or update a repository record, optionally appending an audit
    /// event in the same transaction.
    fn upsert_repository(
        &self,
        repository: &Repository,
        event: Option<&Event>,
    ) -> Result<(), StoreError>;

    fn get_repository(&self, id: &RepositoryId) -> Result<Option<Repository>, StoreError>;

    /// All repository records for a workspace, including unregistered ones.
    fn list_repositories(&self, workspace_id: &WorkspaceId) -> Result<Vec<Repository>, StoreError>;
}

/// Persistence for index snapshots. One writer per repository at a time
/// (callers hold a per-repository lock).
pub trait IndexStore {
    /// Record a new running snapshot and job. Any other `running` snapshot of
    /// the repository is marked `interrupted` (its process died).
    fn begin_snapshot(&self, snapshot: &NewSnapshot) -> Result<(), StoreError>;

    /// File versions to compare against: the current complete snapshot plus
    /// newer incomplete snapshots (so interrupted work is reused). For each
    /// path the most recently observed version wins.
    fn baseline(&self, repository: &RepositoryId) -> Result<Vec<BaselineFile>, StoreError>;

    /// Queue repository paths for re-indexing. Re-queuing a path supersedes
    /// its earlier entry (new id).
    fn enqueue_refresh(
        &self,
        repository: &RepositoryId,
        paths: &[String],
    ) -> Result<(), StoreError>;

    /// Oldest queued entries of a repository as `(id, path)`.
    fn queued_refresh(
        &self,
        repository: &RepositoryId,
        limit: u32,
    ) -> Result<Vec<(i64, String)>, StoreError>;

    /// Remove queue entries by id (entries re-queued since keep their place).
    fn dequeue_refresh(&self, ids: &[i64]) -> Result<(), StoreError>;

    /// Remove a repository's entries with ids up to `max_id` (a full run
    /// observed every file). Returns the number removed.
    fn dequeue_refresh_through(
        &self,
        repository: &RepositoryId,
        max_id: i64,
    ) -> Result<u64, StoreError>;

    /// Number of queued paths per repository (only repositories with any).
    fn queued_refresh_counts(&self) -> Result<Vec<(RepositoryId, u64)>, StoreError>;

    /// The complete snapshot that was current before the current one (its
    /// file versions are retained), if any.
    fn previous_snapshot(
        &self,
        repository: &RepositoryId,
    ) -> Result<Option<SnapshotSummary>, StoreError>;

    /// Files of the repository's current snapshot only, sorted by path.
    fn current_versions(&self, repository: &RepositoryId) -> Result<Vec<BaselineFile>, StoreError>;

    /// The files of [`current_versions`](Self::current_versions) in no
    /// particular order, for callers that only build maps or sets from them
    /// (a snapshot holds one version of a path: checked when it completes).
    /// Defaults to the sorted list.
    fn current_versions_unordered(
        &self,
        repository: &RepositoryId,
    ) -> Result<Vec<BaselineFile>, StoreError> {
        self.current_versions(repository)
    }

    /// [`current_versions`](Self::current_versions) restricted to `paths`,
    /// without reading the rest of the snapshot.
    fn current_versions_of(
        &self,
        repository: &RepositoryId,
        paths: &[String],
    ) -> Result<Vec<BaselineFile>, StoreError>;

    /// Files of the current snapshot that a query must compare with the
    /// working tree: those not written as
    /// [`SnapshotEntry::Verified`], and those at `paths`.
    fn versions_to_check(
        &self,
        repository: &RepositoryId,
        paths: &[String],
    ) -> Result<Vec<BaselineFile>, StoreError>;

    /// Files of any snapshot that still keeps its file list (the current and
    /// previous complete ones), sorted by path.
    fn snapshot_versions(
        &self,
        snapshot: &barnhouse_shared::Uid,
    ) -> Result<Vec<BaselineFile>, StoreError>;

    /// Add files to a running snapshot in one transaction.
    fn write_entries(
        &self,
        snapshot: &NewSnapshot,
        entries: &[SnapshotEntry],
    ) -> Result<(), StoreError>;

    /// Verify consistency, mark the snapshot complete, switch the repository's
    /// current snapshot atomically, and prune data no longer referenced.
    fn complete_snapshot(
        &self,
        snapshot: &NewSnapshot,
        counters: &IndexCounters,
    ) -> Result<SnapshotSummary, StoreError>;

    /// Re-index `paths` of the current snapshot `base`: change its file list
    /// in place and make a new, complete snapshot current, all in one write
    /// transaction (a failure leaves the repository exactly as it was).
    /// Cost is proportional to the paths, not to the repository. The
    /// snapshot's commit must still be `base`'s; only `paths` may differ
    /// from `base`, with `entries` as their new versions (none for a path
    /// that is gone). The list of `base` stays readable through
    /// [`previous_snapshot`](Self::previous_snapshot) until the next refresh.
    fn refresh(
        &self,
        snapshot: &NewSnapshot,
        counters: &IndexCounters,
        base: &barnhouse_shared::Uid,
        paths: &[String],
        entries: &[SnapshotEntry],
    ) -> Result<SnapshotSummary, StoreError>;

    /// As [`refresh`](Self::refresh) for a walk of the whole working tree:
    /// `paths` are those the walk found different from `base` (changed, new,
    /// gone, or now vouched for), `entries` their new versions, and the
    /// snapshot may describe another commit than `base` does (the files were
    /// read from the working tree, as a full run reads them). The snapshot
    /// keeps `base`'s file list, so the cost follows the changes, not the
    /// repository.
    fn refresh_walk(
        &self,
        snapshot: &NewSnapshot,
        counters: &IndexCounters,
        base: &barnhouse_shared::Uid,
        paths: &[String],
        entries: &[SnapshotEntry],
    ) -> Result<SnapshotSummary, StoreError>;

    /// End a snapshot without completing it (`failed` or `cancelled`). The
    /// current snapshot is left untouched.
    fn abandon_snapshot(
        &self,
        snapshot: &NewSnapshot,
        status: SnapshotStatus,
        error: Option<&str>,
        counters: &IndexCounters,
    ) -> Result<(), StoreError>;

    /// The repository's current (last complete) snapshot.
    fn current_snapshot(
        &self,
        repository: &RepositoryId,
    ) -> Result<Option<SnapshotSummary>, StoreError>;

    /// The most recently started snapshot, whatever its status.
    fn latest_snapshot(
        &self,
        repository: &RepositoryId,
    ) -> Result<Option<SnapshotSummary>, StoreError>;

    fn coverage(
        &self,
        snapshot: &barnhouse_shared::Uid,
    ) -> Result<Vec<LanguageCoverage>, StoreError>;

    /// A file in a snapshot with its extraction, if present.
    fn snapshot_file(
        &self,
        snapshot: &barnhouse_shared::Uid,
        path: &str,
    ) -> Result<Option<StoredFile>, StoreError>;

    /// Paths in a snapshot, sorted.
    fn snapshot_paths(&self, snapshot: &barnhouse_shared::Uid) -> Result<Vec<String>, StoreError>;
}

/// Result of restoring a database from a backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RestoreOutcome {
    /// Copy of the database as it was before the restore, if one existed.
    pub pre_restore_backup: Option<PathBuf>,
    /// Schema version of the restored backup (before any pending migrations).
    pub restored_schema_version: u32,
}

/// Consistent backup and restore of a store's database file.
pub trait DatabaseMaintenance {
    /// Write a consistent copy of `database` to `destination`, which must not
    /// exist. Returns the size of the copy in bytes.
    fn backup(&self, database: &Path, destination: &Path) -> Result<u64, StoreError>;

    /// Validate a backup without modifying it: integrity, known migrations,
    /// matching checksums, not newer than this build. Returns its workspaces.
    fn inspect_backup(&self, source: &Path) -> Result<(SchemaStatus, Vec<Workspace>), StoreError>;

    /// Replace `database` with the contents of `source` after validating it.
    /// The current database is backed up first. Pending migrations are
    /// applied afterwards (with their own pre-migration backup).
    fn restore(&self, source: &Path, database: &Path) -> Result<RestoreOutcome, StoreError>;

    /// Delete index data nothing uses any more and compact the file. With
    /// `dry_run`, count what would be removed and change nothing. The
    /// caller must hold every repository's index lock.
    fn maintain(
        &self,
        database: &Path,
        dry_run: bool,
        retention: &RetentionCutoffs,
    ) -> Result<MaintenanceReport, StoreError>;

    /// Size of the database and how much of it is reclaimable (read-only).
    fn size_report(&self, database: &Path) -> Result<SizeReport, StoreError>;
}

/// Records older than these are deleted by maintenance; `None` keeps them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RetentionCutoffs {
    pub packets: Option<barnhouse_shared::Timestamp>,
    pub feedback: Option<barnhouse_shared::Timestamp>,
    pub events: Option<barnhouse_shared::Timestamp>,
    pub file_changes: Option<barnhouse_shared::Timestamp>,
    pub deliveries: Option<barnhouse_shared::Timestamp>,
    pub sessions: Option<barnhouse_shared::Timestamp>,
}

/// Records deleted under the `[retention]` settings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct RetentionReport {
    pub packets: u64,
    pub feedback: u64,
    pub events: u64,
    pub file_changes: u64,
    pub deliveries: u64,
    pub sessions: u64,
}

/// What database maintenance removed (or would remove).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct MaintenanceReport {
    pub dry_run: bool,
    /// Snapshots of unregistered repositories whose index was released.
    pub released_snapshots: u64,
    /// File versions no snapshot refers to (with their symbols, imports,
    /// calls and search terms).
    pub unreferenced_file_versions: u64,
    pub symbols: u64,
    /// Snapshots left with nothing referring to them.
    pub snapshots: u64,
    /// Idle agent sessions marked ended.
    pub expired_sessions: u64,
    pub retention: RetentionReport,
    pub bytes_before: u64,
    pub bytes_after: u64,
}

/// Database size, for `doctor`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SizeReport {
    pub bytes: u64,
    /// Free pages inside the file (reclaimed by compaction).
    pub free_bytes: u64,
    pub unreferenced_file_versions: u64,
    /// Snapshots of unregistered repositories maintenance would release.
    pub released_snapshots: u64,
}

/// Lexical search over current snapshots (backs the native knowledge backend).
pub trait SearchStore {
    /// [`current_calls`](Self::current_calls) whose callee is in `names`.
    fn current_calls_named(
        &self,
        repository: &RepositoryId,
        names: &[String],
    ) -> Result<Vec<crate::search::CallRow>, StoreError>;

    /// [`current_symbols`](Self::current_symbols) named one of `names`.
    fn current_symbols_named(
        &self,
        repository: &RepositoryId,
        names: &[String],
    ) -> Result<Vec<crate::search::SymbolHit>, StoreError>;

    /// [`current_imports`](Self::current_imports) of the files `importers`,
    /// plus relative imports whose specifier contains one of `needles` or
    /// ends in `.` or `..` (it then names a directory only by position).
    fn current_imports_matching(
        &self,
        repository: &RepositoryId,
        importers: &[String],
        needles: &[String],
    ) -> Result<Vec<crate::search::ImportRow>, StoreError>;

    /// [`current_imports`](Self::current_imports) with a binding that
    /// imports, or is locally called, one of `names`.
    fn current_imports_binding(
        &self,
        repository: &RepositoryId,
        names: &[String],
    ) -> Result<Vec<crate::search::ImportRow>, StoreError>;

    /// Which of `paths` are files of the current snapshot.
    fn current_paths_among(
        &self,
        repository: &RepositoryId,
        paths: &[String],
    ) -> Result<Vec<String>, StoreError>;

    fn search_symbols(
        &self,
        query: &crate::search::StoreSearch,
    ) -> Result<Vec<crate::search::SymbolHit>, StoreError>;

    fn search_files(
        &self,
        query: &crate::search::StoreSearch,
    ) -> Result<Vec<crate::search::FileHit>, StoreError>;

    /// Exact (case-sensitive) qualified-name lookup.
    fn lookup_symbol(
        &self,
        qualified_name: &str,
        repository: Option<&RepositoryId>,
    ) -> Result<Vec<crate::search::SymbolHit>, StoreError>;

    /// Files of a repository's current snapshot with their status.
    fn current_files(
        &self,
        repository: &RepositoryId,
    ) -> Result<Vec<crate::search::FileHit>, StoreError>;

    /// One file of a repository's current snapshot, by path.
    fn current_file(
        &self,
        repository: &RepositoryId,
        path: &str,
    ) -> Result<Option<crate::search::FileHit>, StoreError>;

    /// Imports of every file in a repository's current snapshot.
    fn current_imports(
        &self,
        repository: &RepositoryId,
    ) -> Result<Vec<crate::search::ImportRow>, StoreError>;

    /// Files of current snapshots ranked by BM25 over their indexed terms
    /// (path, symbol names, identifier parts and comment words).
    fn search_content(
        &self,
        query: &crate::search::ContentQuery,
    ) -> Result<Vec<crate::search::ContentHit>, StoreError>;

    /// Call sites in a repository's current snapshot.
    fn current_calls(
        &self,
        repository: &RepositoryId,
    ) -> Result<Vec<crate::search::CallRow>, StoreError>;

    /// Every symbol in a repository's current snapshot.
    fn current_symbols(
        &self,
        repository: &RepositoryId,
    ) -> Result<Vec<crate::search::SymbolHit>, StoreError>;

    /// Route registrations (API endpoint symbols) in a repository's current snapshot.
    fn current_endpoints(
        &self,
        repository: &RepositoryId,
    ) -> Result<Vec<crate::search::EndpointRow>, StoreError>;

    /// Outgoing HTTP calls in a repository's current snapshot.
    fn current_api_calls(
        &self,
        repository: &RepositoryId,
    ) -> Result<Vec<crate::search::ApiCallRow>, StoreError>;
}

/// Persistence for engineering memory. Versions are immutable; decisions
/// are applied atomically with their audit events.
pub trait MemoryStore {
    /// Insert a new version (with its sources) and an event in one transaction.
    fn insert_memory(
        &self,
        record: &crate::memory::MemoryRecord,
        event: &Event,
    ) -> Result<(), StoreError>;

    fn get_memory(
        &self,
        id: &barnhouse_shared::Uid,
    ) -> Result<Option<crate::memory::MemoryRecord>, StoreError>;

    /// Version or lineage ids equal to `fragment`, or ending with it (short
    /// ids are the last characters, which are random in UUIDv7; prefixes are
    /// timestamps and not distinctive). Fragments shorter than 6 match nothing.
    fn find_memory_ids(&self, fragment: &str) -> Result<Vec<barnhouse_shared::Uid>, StoreError>;

    /// All versions of a lineage, oldest first.
    fn lineage(
        &self,
        lineage_id: &barnhouse_shared::Uid,
    ) -> Result<Vec<crate::memory::MemoryRecord>, StoreError>;

    /// Approve or reject a proposed version. Approval fails with
    /// [`StoreError::Conflict`] if the lineage's approved version is no longer
    /// the proposal's base; it supersedes the previously approved version and,
    /// if requested, the approved version of another lineage.
    fn decide_memory(
        &self,
        id: &barnhouse_shared::Uid,
        decision: crate::memory::DecisionKind,
        record: &crate::memory::MemoryDecisionRecord,
        event: &Event,
    ) -> Result<crate::memory::MemoryRecord, StoreError>;

    fn search_memories(
        &self,
        workspace_id: &WorkspaceId,
        query: &crate::memory::MemoryQuery,
    ) -> Result<Vec<crate::memory::MemoryRecord>, StoreError>;

    /// [`MemoryStore::search_memories`] with each record's BM25 score
    /// (negative; lower is better; `0.0` when the query has no text).
    fn search_memories_scored(
        &self,
        workspace_id: &WorkspaceId,
        query: &crate::memory::MemoryQuery,
    ) -> Result<Vec<(crate::memory::MemoryRecord, f64)>, StoreError>;

    fn set_memory_verification(
        &self,
        id: &barnhouse_shared::Uid,
        verification: crate::memory::MemoryVerification,
        at: barnhouse_shared::Timestamp,
    ) -> Result<(), StoreError>;

    /// Approved memories with a source citing `path` in `repository`, or
    /// naming one of `symbols` there without a path. Most recently updated first.
    fn memories_citing(
        &self,
        workspace_id: &WorkspaceId,
        repository: &RepositoryId,
        path: &str,
        symbols: &[String],
        limit: u32,
    ) -> Result<Vec<crate::memory::MemoryRecord>, StoreError>;
}

/// Persistence for compiled context packets (without snippets) and feedback.
pub trait ContextStore {
    /// Store a packet (snippets must already be stripped) and an event.
    fn insert_packet(
        &self,
        packet: &crate::context::ContextPacket,
        event: &Event,
    ) -> Result<(), StoreError>;

    fn get_packet(
        &self,
        id: &barnhouse_shared::Uid,
    ) -> Result<Option<crate::context::ContextPacket>, StoreError>;

    /// Packet ids equal to `fragment` or ending with it (at least 6 characters).
    fn find_packet_ids(&self, fragment: &str) -> Result<Vec<barnhouse_shared::Uid>, StoreError>;

    fn add_feedback(
        &self,
        feedback: &crate::context::ContextFeedback,
        event: &Event,
    ) -> Result<(), StoreError>;

    fn list_feedback(
        &self,
        packet_id: &barnhouse_shared::Uid,
    ) -> Result<Vec<crate::context::ContextFeedback>, StoreError>;

    /// Most recent packets first.
    fn list_packets(
        &self,
        workspace: &WorkspaceId,
        limit: u32,
    ) -> Result<Vec<crate::context::PacketSummary>, StoreError>;

    /// Per memory lineage: deliveries to sessions and `useful`/`irrelevant`
    /// ratings since `since`, from rows already kept. Only lineages with at
    /// least one of either appear, ordered by lineage id. Read-only.
    fn memory_usage(
        &self,
        workspace: &WorkspaceId,
        since: barnhouse_shared::Timestamp,
    ) -> Result<Vec<crate::context::MemoryUsage>, StoreError>;

    /// How recently agents opened each of `paths` of `repo` on their own
    /// initiative: per path, `Σ 0.5^(age_days / half_life_days)` over the
    /// distinct sessions that read or edited it (the session's first read
    /// or edit counts, age measured from `now`), from the activity timeline.
    /// A session that had been shown the file first (a delivery or a stored
    /// packet of that session naming it, at or before that first read)
    /// contributes nothing: Barnhouse would be counting its own output.
    /// Sessions whose external id is `exclude_session` (the caller's own)
    /// are left out. Paths without such sessions are absent. Read-only;
    /// only rows of `workspace` are read.
    fn agent_access(
        &self,
        workspace: &WorkspaceId,
        repo: &RepositoryId,
        paths: &[String],
        now: barnhouse_shared::Timestamp,
        half_life_days: f64,
        exclude_session: Option<&str>,
    ) -> Result<std::collections::BTreeMap<String, f64>, StoreError>;
}

/// Filter for listing activity.
#[derive(Debug, Clone, Default)]
pub struct ActivityFilter {
    pub after_id: Option<i64>,
    pub session_id: Option<barnhouse_shared::Uid>,
    pub limit: u32,
}

/// Filter for listing file changes.
#[derive(Debug, Clone, Default)]
pub struct FileChangeFilter {
    pub task_id: Option<barnhouse_shared::Uid>,
    pub session_id: Option<barnhouse_shared::Uid>,
    /// Only changes last reported after this instant.
    pub since: Option<barnhouse_shared::Timestamp>,
    pub limit: u32,
}

/// Everything one hook records, applied by `AgentStore::apply_hook_writes`
/// in a single write transaction. Built from reads made beforehand: nothing
/// slow (refresh, Git, parsing) belongs in the transaction itself.
#[derive(Debug, Clone)]
pub struct HookWrites {
    /// The session as the hook saw it (see `AgentSession::touched`).
    pub seen: crate::agent::AgentSession,
    /// The session `touched` gave when the hook was planned. If the stored
    /// one now differs (another process changed the row first) nothing is
    /// written and the caller plans again.
    pub expected: crate::agent::AgentSession,
    /// Replaces the touched row (a session start or end).
    pub save: Option<crate::agent::AgentSession>,
    /// Events recorded with the session.
    pub events: Vec<Event>,
    /// End sessions idle since `.1` (at `.2`) in workspace `.0`.
    pub expire_idle: Option<(
        WorkspaceId,
        barnhouse_shared::Timestamp,
        barnhouse_shared::Timestamp,
    )>,
    /// Forget deliveries to the session whose item keys start with this.
    pub forget_delivered: Option<String>,
    pub file_changes: Vec<crate::agent::FileChange>,
    /// The agent the deliveries below were made to: `""` for the main agent,
    /// else a subagent's `agent_id`.
    pub agent: String,
    /// `(item key, fingerprint)` pairs given, with the time.
    pub delivered: Vec<(String, String)>,
    pub delivered_at: barnhouse_shared::Timestamp,
    pub activity: Vec<crate::activity::NewActivity>,
    /// After inserting activity: delete entries older than `.1`, then the
    /// oldest beyond `.2`, in workspace `.0`.
    pub prune_activity: Option<(WorkspaceId, barnhouse_shared::Timestamp, u32)>,
}

impl HookWrites {
    /// Writes that only touch the session; fill in the rest as needed.
    #[must_use]
    pub fn new(seen: crate::agent::AgentSession, expected: crate::agent::AgentSession) -> Self {
        let at = seen.last_seen_at;
        Self {
            seen,
            expected,
            save: None,
            events: Vec::new(),
            expire_idle: None,
            forget_delivered: None,
            file_changes: Vec::new(),
            agent: String::new(),
            delivered: Vec::new(),
            delivered_at: at,
            activity: Vec::new(),
            prune_activity: None,
        }
    }
}

/// Persistence for tasks, checkpoints, agent sessions and file changes.
pub trait AgentStore {
    fn insert_task(&self, task: &crate::agent::Task, event: &Event) -> Result<(), StoreError>;
    /// Replace a task's mutable fields and repositories.
    fn update_task(&self, task: &crate::agent::Task, event: &Event) -> Result<(), StoreError>;
    fn get_task(
        &self,
        id: &barnhouse_shared::Uid,
    ) -> Result<Option<crate::agent::Task>, StoreError>;
    /// Task ids equal to `fragment` or ending with it (at least 6 characters).
    fn find_task_ids(&self, fragment: &str) -> Result<Vec<barnhouse_shared::Uid>, StoreError>;
    /// Most recently updated first; empty `statuses` means all.
    fn list_tasks(
        &self,
        workspace: &WorkspaceId,
        statuses: &[crate::agent::TaskStatus],
        limit: u32,
    ) -> Result<Vec<crate::agent::Task>, StoreError>;

    fn set_focus(
        &self,
        workspace: &WorkspaceId,
        task: Option<&barnhouse_shared::Uid>,
        at: barnhouse_shared::Timestamp,
    ) -> Result<(), StoreError>;
    fn focus(&self, workspace: &WorkspaceId) -> Result<Option<barnhouse_shared::Uid>, StoreError>;

    fn insert_checkpoint(
        &self,
        checkpoint: &crate::agent::Checkpoint,
        event: &Event,
    ) -> Result<(), StoreError>;
    /// Newest first.
    fn list_checkpoints(
        &self,
        task: &barnhouse_shared::Uid,
        limit: u32,
    ) -> Result<Vec<crate::agent::Checkpoint>, StoreError>;
    fn count_checkpoints(&self, task: &barnhouse_shared::Uid) -> Result<u32, StoreError>;

    fn find_session(
        &self,
        workspace: &WorkspaceId,
        client_kind: &str,
        external_id: &str,
    ) -> Result<Option<crate::agent::AgentSession>, StoreError>;
    /// Record that a session was seen, in one transaction: insert `seen` if
    /// its client session is unknown; otherwise update `last_seen_at`, the
    /// client version and the task (each only when `seen` has one) and revive
    /// an expired session. Never ends or reopens an ended session. Returns
    /// the stored session.
    fn touch_session(
        &self,
        seen: &crate::agent::AgentSession,
    ) -> Result<crate::agent::AgentSession, StoreError>;
    /// Apply a hook's whole outcome in one write transaction: all of it or
    /// none. Returns the stored session, or `None` (nothing written) if the
    /// session no longer matches `writes.expected`.
    fn apply_hook_writes(
        &self,
        writes: &HookWrites,
    ) -> Result<Option<crate::agent::AgentSession>, StoreError>;
    /// Insert or replace a session row; `event` (if any) is recorded with it.
    fn save_session(
        &self,
        session: &crate::agent::AgentSession,
        event: Option<&Event>,
    ) -> Result<(), StoreError>;
    /// Most recently seen first.
    fn list_sessions(
        &self,
        workspace: &WorkspaceId,
        active_only: bool,
        task: Option<&barnhouse_shared::Uid>,
        limit: u32,
    ) -> Result<Vec<crate::agent::AgentSession>, StoreError>;

    /// Record activity entries in one transaction.
    fn insert_activity(&self, entries: &[crate::activity::NewActivity]) -> Result<(), StoreError>;
    /// Delete entries older than `before`, then the oldest beyond `keep` per
    /// workspace. Returns how many were deleted.
    fn prune_activity(
        &self,
        workspace: &WorkspaceId,
        before: barnhouse_shared::Timestamp,
        keep: u32,
    ) -> Result<u64, StoreError>;
    /// Newest first; with `after_id`, only entries recorded after it.
    fn list_activity(
        &self,
        workspace: &WorkspaceId,
        filter: &ActivityFilter,
    ) -> Result<Vec<crate::activity::ActivityEntry>, StoreError>;

    /// Add one report per (session, task, repository, path), incrementing
    /// counts of existing ones.
    fn record_file_changes(&self, changes: &[crate::agent::FileChange]) -> Result<(), StoreError>;
    /// Most recent first.
    fn list_file_changes(
        &self,
        filter: &FileChangeFilter,
    ) -> Result<Vec<crate::agent::FileChange>, StoreError>;

    /// Fingerprints of items already given to `agent` of a session, by item
    /// key. `agent` is `""` for the main agent, else Claude Code's `agent_id`
    /// of a subagent (it has its own conversation).
    fn delivered(
        &self,
        session: &barnhouse_shared::Uid,
        agent: &str,
        item_keys: &[String],
    ) -> Result<std::collections::HashMap<String, String>, StoreError>;
    /// Remember that the agent client process(es) `pids` run `session`.
    fn record_session_processes(
        &self,
        session: &barnhouse_shared::Uid,
        pids: &[u32],
        at: barnhouse_shared::Timestamp,
    ) -> Result<(), StoreError>;

    /// End active sessions last seen before `idle_before` (reason
    /// `expired`). Returns how many.
    fn expire_sessions(
        &self,
        workspace: &WorkspaceId,
        idle_before: barnhouse_shared::Timestamp,
        at: barnhouse_shared::Timestamp,
    ) -> Result<u64, StoreError>;

    /// The session most recently recorded for client process `pid`, if it
    /// has not ended and was seen since `idle_before` (process ids are
    /// reused, so an idle session's must not be trusted).
    fn session_for_process(
        &self,
        workspace: &WorkspaceId,
        pid: u32,
        idle_before: barnhouse_shared::Timestamp,
    ) -> Result<Option<crate::agent::AgentSession>, StoreError>;

    /// Keys starting with `prefix` given to the session's main agent, most
    /// recent first.
    fn delivered_keys(
        &self,
        session: &barnhouse_shared::Uid,
        prefix: &str,
        limit: u32,
    ) -> Result<Vec<String>, StoreError>;

    /// How many items with keys starting with `prefix` `agent` of the
    /// session was given (`""`: the main agent).
    fn count_delivered(
        &self,
        session: &barnhouse_shared::Uid,
        agent: &str,
        prefix: &str,
    ) -> Result<usize, StoreError>;

    /// Forget what was given to a session's main agent under item keys
    /// starting with `prefix` (e.g. `memory:` after the client compacted its
    /// context; subagents have their own conversations).
    /// Returns how many records were removed.
    fn forget_delivered(
        &self,
        session: &barnhouse_shared::Uid,
        prefix: &str,
    ) -> Result<usize, StoreError>;

    /// Record `(item key, fingerprint)` pairs as given to `agent` of the
    /// session (replacing older ones).
    fn record_delivered(
        &self,
        session: &barnhouse_shared::Uid,
        agent: &str,
        items: &[(String, String)],
        at: barnhouse_shared::Timestamp,
    ) -> Result<(), StoreError>;
}

/// Opens stores. Implemented by infrastructure; injected into services.
/// Each service states which store ports it needs (`P::Store: MemoryStore +
/// IndexStore`, …), so a provider only has to implement those for the
/// services it is used with.
pub trait StoreProvider {
    type Store;

    fn open(&self, path: &Path, mode: OpenMode) -> Result<Self::Store, StoreError>;
}

/// Every store port: for composites that run all services (the CLI, MCP
/// server and dashboard).
pub trait AllStores:
    WorkspaceStore
    + RepositoryStore
    + IndexStore
    + SearchStore
    + MemoryStore
    + ContextStore
    + AgentStore
    + HistoryStore
{
}

impl<T> AllStores for T where
    T: WorkspaceStore
        + RepositoryStore
        + IndexStore
        + SearchStore
        + MemoryStore
        + ContextStore
        + AgentStore
        + HistoryStore
{
}

/// A duration for messages: milliseconds under a second (so short budgets
/// never read "0s"), else seconds with at most one decimal.
fn format_millis(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms}ms")
    } else {
        let s = format!("{:.1}", ms as f64 / 1000.0);
        format!("{}s", s.strip_suffix(".0").unwrap_or(&s))
    }
}

/// Errors from a Git adapter.
#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("git executable not found; install Git and make sure it is on PATH")]
    NotInstalled,
    #[error("{path} is not inside a Git working tree")]
    NotARepository { path: PathBuf },
    #[error("{path} is a bare repository; register a working tree instead")]
    Bare { path: PathBuf },
    #[error("`{command}` failed: {message}")]
    Failed { command: String, message: String },
    #[error("`{command}` timed out after {}", format_millis(*millis))]
    Timeout { command: String, millis: u64 },
    #[error("unexpected git output: {0}")]
    InvalidOutput(String),
}

/// A line-anchored pull-request review comment. The reviewer's identity is
/// not carried: only whether the comment came from a bot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReviewComment {
    /// Web link to the comment (cited as the memory's source).
    pub url: String,
    pub pull_request: Option<u64>,
    /// Repository-relative path the comment is anchored to.
    pub path: String,
    /// Line range on the commented side, when GitHub still knows it.
    pub start_line: Option<u32>,
    pub line: Option<u32>,
    pub body: String,
    pub from_bot: bool,
    /// A reply in a thread (only thread-opening comments are captured).
    pub is_reply: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum ReviewError {
    #[error("the GitHub CLI (`gh`) was not found; install it and run `gh auth login`")]
    NotInstalled,
    #[error("`{command}` failed: {message}")]
    Failed { command: String, message: String },
    #[error("`{command}` timed out after {seconds}s")]
    Timeout { command: String, seconds: u64 },
    #[error("unexpected review comment data: {0}")]
    InvalidOutput(String),
}

/// Read-only access to pull-request review comments of the repository at
/// `root` (most recent first). Used only on an explicit user command.
pub trait ReviewSource {
    fn review_comments(&self, root: &Path, limit: u32) -> Result<Vec<ReviewComment>, ReviewError>;
}

/// Result of [`GitInspector::working_state`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkingState {
    pub head_commit: Option<String>,
    pub changes: crate::WorkingTreeChanges,
    /// Paths `git status` reports (both names of a rename; an untracked
    /// directory ends in `/`).
    pub paths: Vec<String>,
}

/// Read-only Git inspection. Implementations must never modify repositories.
pub trait GitInspector {
    /// A copy (clones of it share the effect) for one query that looks at
    /// the working tree several times in a row (the sync, a refresh inside
    /// it, then the freshness labels): where Git is slow, those looks may
    /// reuse the first one's answer while it is under a second old. Use it
    /// for one query only, never to keep a status between queries. Results
    /// can differ only by changes made during that second.
    #[must_use]
    fn sharing_status(&self) -> Self
    where
        Self: Clone,
    {
        self.clone()
    }

    /// Version string of the Git implementation.
    fn version(&self) -> Result<String, GitError>;

    /// Canonical root of the working tree containing `path`.
    fn discover_root(&self, path: &Path) -> Result<PathBuf, GitError>;

    /// Snapshot of branch, commit, remotes and working-tree changes at `root`.
    fn inspect(&self, root: &Path) -> Result<GitSnapshot, GitError>;

    /// [`inspect`](Self::inspect) without the remotes and the default branch
    /// (left empty): two Git processes less, for callers that keep the stored
    /// values of those two because they do not change between edits.
    fn inspect_basic(&self, root: &Path) -> Result<GitSnapshot, GitError> {
        self.inspect(root)
    }

    /// HEAD commit, working-tree change counts and changed paths only: a
    /// cheaper subset of [`inspect`](Self::inspect) for frequent freshness
    /// checks.
    fn working_state(&self, root: &Path) -> Result<WorkingState, GitError> {
        self.inspect(root).map(|g| WorkingState {
            head_commit: g.head_commit,
            changes: g.changes,
            paths: Vec::new(),
        })
    }

    /// A copy that may keep, in `dir`, what Git reports about the index (the
    /// flagged files and the tracked attributes files), keyed on a hash of
    /// the index file, so a later call on an unchanged index skips the Git
    /// processes. Never changes an answer; implementations without a cache
    /// return a plain copy.
    #[must_use]
    fn caching_flags(&self, dir: std::path::PathBuf) -> Self
    where
        Self: Clone,
    {
        let _ = dir;
        self.clone()
    }

    /// Tracked files under `root`: with `flagged`, those whose changes
    /// `git status` may hide (assume-unchanged, skip-worktree, unmerged),
    /// otherwise all the others. Without an implementation callers check
    /// every file themselves.
    fn tracked_paths(&self, root: &Path, flagged: bool) -> Result<Vec<String>, GitError> {
        let _ = (root, flagged);
        Err(GitError::InvalidOutput(
            "tracked files not available".into(),
        ))
    }

    /// Whether attributes of the repository, the user or the system let a
    /// content change stay out of `git status` (clean filters, `ident`,
    /// `working-tree-encoding`; line-ending conversion does not count).
    /// `reported` are the paths of [`working_state`](Self::working_state).
    /// Without an implementation callers assume they can.
    fn can_hide_changes(&self, root: &Path, reported: &[String]) -> Result<bool, GitError> {
        let _ = (root, reported);
        Ok(true)
    }

    /// Untracked, not ignored files under `root` (repository-relative, `/`
    /// separated), at most `limit + 1` so callers can tell the list was cut.
    /// Implementations without this ability report none.
    fn untracked_paths(&self, root: &Path, limit: usize) -> Result<Vec<String>, GitError> {
        let _ = (root, limit);
        Ok(Vec::new())
    }

    /// Files that differ between the working tree and `base` (where the
    /// current branch forked from it), or HEAD without a base; untracked
    /// files count as added.
    fn changed_since(&self, root: &Path, base: Option<&str>) -> Result<ChangeSet, GitError> {
        let _ = (root, base);
        Err(GitError::Failed {
            command: "diff".into(),
            message: "comparing revisions is not supported by this Git implementation".into(),
        })
    }

    /// Up to `req.limit` non-merge commits reachable from `req.revision`,
    /// newest first, with the repository-relative paths each one touched.
    /// A `revision` that is not a full commit id is an error. An empty
    /// repository (no HEAD) has none.
    fn recent_commits(
        &self,
        root: &Path,
        req: &CommitLogRequest,
    ) -> Result<Vec<CommitRecord>, GitError> {
        let _ = (root, req);
        Err(GitError::Failed {
            command: "log".into(),
            message: "reading history is not supported by this Git implementation".into(),
        })
    }
}

/// What [`GitInspector::recent_commits`] reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitLogRequest {
    /// Full commit id (40 or 64 hex characters) the walk starts at, never
    /// a ref such as `HEAD`: history must match the snapshot it belongs to
    /// even when HEAD moves during the read.
    pub revision: String,
    /// Maximum number of commits returned.
    pub limit: u32,
    /// Overrides the implementation's default time limit.
    pub timeout: Option<std::time::Duration>,
}

/// One commit read from history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommitRecord {
    /// Full commit id (40 or 64 lowercase hex characters).
    pub sha: String,
    /// Committer date, Unix seconds.
    pub committed_at: i64,
    pub subject: String,
    /// Message after the subject, trailing whitespace removed.
    pub body: String,
    /// Repository-relative, `/` separated paths the commit touched, without
    /// secret-like file names; empty when it touched more than
    /// [`COMMIT_PATHS_MAX`] paths.
    pub paths: Vec<String>,
}

/// Commits touching more paths than this keep their message but no paths
/// (bulk renames and vendoring say little about which files belong together).
pub const COMMIT_PATHS_MAX: usize = 100;

/// How a file changed relative to a base revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileStatus {
    Added,
    Modified,
    Deleted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChangedPath {
    /// Repository-relative, `/` separated.
    pub path: String,
    pub status: FileStatus,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ChangeSet {
    /// Commit compared against (the fork point from the base, or HEAD).
    pub compared_to: Option<String>,
    pub files: Vec<ChangedPath>,
}

/// Commit history per repository (similar past commits as evidence).
pub trait HistoryStore {
    /// Replace the repository's whole history in one transaction and record
    /// that it was read at `head_sha`.
    fn replace_history(
        &self,
        repo: &RepositoryId,
        head_sha: &str,
        commits: &[crate::history::StoredCommit],
        read_ms: u64,
    ) -> Result<(), StoreError>;

    /// The HEAD the repository's history was last read at.
    fn history_head(&self, repo: &RepositoryId) -> Result<Option<String>, StoreError>;

    /// How long the last history read took (milliseconds), for budgeting
    /// the next one.
    fn history_read_ms(&self, repo: &RepositoryId) -> Result<Option<u64>, StoreError>;

    /// Current-snapshot files touched by the best-matching commits of each
    /// repository whose history was read at its current snapshot's commit.
    /// Ordered by score (descending), repository, then path.
    fn search_history(
        &self,
        q: &crate::history::HistoryQuery,
    ) -> Result<Vec<crate::history::HistoryHit>, StoreError>;

    /// How often and how recently each of `paths` changed: per path,
    /// `Σ 0.5^(age_days / half_life_days)` over the commits that touched
    /// it, where age is measured from the repository's newest commit (not
    /// the wall clock). Commits touching more than `max_commit_files` files
    /// are ignored. Paths without commits are absent from the result; so
    /// is everything when the repository's history was not read at its
    /// current snapshot's commit.
    fn change_frequency(
        &self,
        repo: &RepositoryId,
        paths: &[String],
        half_life_days: f64,
        max_commit_files: u32,
    ) -> Result<std::collections::BTreeMap<String, f64>, StoreError>;
}
