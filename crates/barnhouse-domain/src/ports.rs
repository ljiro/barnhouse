//! Infrastructure ports. Application services depend on these traits;
//! infrastructure crates (e.g. `barnhouse-database`) implement them.
//!
//! No SQLite-specific types may appear here.

use std::path::Path;

use serde::Serialize;

use crate::event::Event;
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

/// Opens stores. Implemented by infrastructure; injected into services.
pub trait StoreProvider {
    type Store: WorkspaceStore;

    fn open(&self, path: &Path, mode: OpenMode) -> Result<Self::Store, StoreError>;
}
