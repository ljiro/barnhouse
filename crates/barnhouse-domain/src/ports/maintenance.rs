use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::workspace::Workspace;

use super::store::{SchemaStatus, StoreError};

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
