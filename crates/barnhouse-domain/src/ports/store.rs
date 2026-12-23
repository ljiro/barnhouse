use std::path::Path;

use serde::Serialize;

use crate::event::Event;
use crate::repository::{Repository, RepositoryId};
use crate::workspace::{Workspace, WorkspaceId};

use super::agent::AgentStore;
use super::context::ContextStore;
use super::index::IndexStore;
use super::memory::MemoryStore;
use super::search::SearchStore;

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
    /// A read-only open found a database older than this build. Read-only
    /// never migrates, so the reader cannot continue.
    #[error(
        "database schema is at version {found} but this build needs {needed}; run a command that \
         writes, such as `barnhouse repo list` or `barnhouse index`, to migrate it (a backup is \
         written first)"
    )]
    SchemaOutdated { found: u32, needed: u32 },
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
    /// Open without modifying anything (no migrations, no writes). Fails
    /// with [`StoreError::SchemaOutdated`] when the database is older than
    /// this build: queries would otherwise hit columns it does not have.
    ReadOnly,
    /// Like `ReadOnly`, but accepts an older schema. Only for callers that
    /// report on or copy the database without querying current columns
    /// (`barnhouse doctor`, inspecting a backup before a restore).
    ReadOnlyAnySchema,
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
{
}
