//! Infrastructure ports. Application services depend on these traits;
//! infrastructure crates (e.g. `barnhouse-database`) implement them.
//!
//! No SQLite-specific types may appear here.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::event::Event;
use crate::git::GitSnapshot;
use crate::repository::{Repository, RepositoryId};
use crate::workspace::{Workspace, WorkspaceId};

/// Errors surfaced by a persistence adapter, expressed without leaking the
/// underlying storage technology.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database not found at {path}")]
    NotFound { path: String },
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

/// Opens stores. Implemented by infrastructure; injected into services.
pub trait StoreProvider {
    type Store: WorkspaceStore + RepositoryStore;

    fn open(&self, path: &Path, mode: OpenMode) -> Result<Self::Store, StoreError>;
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
    #[error("`{command}` timed out after {seconds}s")]
    Timeout { command: String, seconds: u64 },
    #[error("unexpected git output: {0}")]
    InvalidOutput(String),
}

/// Read-only Git inspection. Implementations must never modify repositories.
pub trait GitInspector {
    /// Version string of the Git implementation.
    fn version(&self) -> Result<String, GitError>;

    /// Canonical root of the working tree containing `path`.
    fn discover_root(&self, path: &Path) -> Result<PathBuf, GitError>;

    /// Snapshot of branch, commit, remotes and working-tree changes at `root`.
    fn inspect(&self, root: &Path) -> Result<GitSnapshot, GitError>;
}
