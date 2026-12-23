//! Consistent backups, validated restores and automatic pre-migration backups.

use std::path::{Path, PathBuf};

use barnhouse_domain::Workspace;
use barnhouse_domain::ports::{
    DatabaseMaintenance, MaintenanceReport, OpenMode, RestoreOutcome, RetentionCutoffs,
    SchemaStatus, StoreError, WorkspaceStore,
};
use barnhouse_shared::Timestamp;
use rusqlite::{Connection, MAIN_DB, OpenFlags};

use crate::migrations;
use crate::store::{SqliteStore, SqliteStoreProvider, backend};

/// Directory (next to the database file) holding automatic backups.
pub const BACKUP_DIR: &str = "backups";

/// `<db dir>/backups/<prefix>-<UTC timestamp>.db`
pub fn automatic_backup_path(database: &Path, prefix: &str) -> PathBuf {
    let dir = database
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(BACKUP_DIR);
    let stamp = Timestamp::now()
        .to_rfc3339()
        .replace([':', '.'], "")
        .replace('-', "");
    dir.join(format!("{prefix}-{stamp}.db"))
}

/// `VACUUM INTO` a destination that must not exist yet.
pub(crate) fn vacuum_into(conn: &Connection, destination: &Path) -> Result<u64, StoreError> {
    if destination.exists() {
        return Err(StoreError::Conflict(format!(
            "{} already exists; choose a new destination",
            destination.display()
        )));
    }
    if let Some(parent) = destination.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| StoreError::Backend(format!("{}: {e}", parent.display())))?;
    }
    let dest = destination.to_str().ok_or_else(|| {
        StoreError::Backend(format!("{} is not valid UTF-8", destination.display()))
    })?;
    conn.execute("VACUUM INTO ?1", [dest]).map_err(backend)?;
    std::fs::metadata(destination)
        .map(|m| m.len())
        .map_err(|e| StoreError::Backend(format!("{}: {e}", destination.display())))
}

/// Back up `conn` before applying migrations `from → to`. Called by
/// [`SqliteStore::open`] for existing databases only.
pub(crate) fn pre_migration_backup(
    conn: &Connection,
    database: &Path,
    from: u32,
    to: u32,
) -> Result<PathBuf, StoreError> {
    let dest = automatic_backup_path(database, &format!("pre-migration-v{from}-to-v{to}"));
    vacuum_into(conn, &dest).map_err(|e| {
        StoreError::Backend(format!(
            "refusing to migrate: backup to {} failed: {e}",
            dest.display()
        ))
    })?;
    tracing::info!(backup = %dest.display(), from, to, "database backed up before migration");
    Ok(dest)
}

fn open_read_only(path: &Path) -> Result<Connection, StoreError> {
    if !path.is_file() {
        return Err(StoreError::NotFound {
            path: path.display().to_string(),
        });
    }
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(backend)
}

impl DatabaseMaintenance for SqliteStoreProvider {
    fn maintain(
        &self,
        database: &Path,
        dry_run: bool,
        retention: &RetentionCutoffs,
    ) -> Result<MaintenanceReport, StoreError> {
        crate::maintenance::maintain_retaining(database, dry_run, retention)
    }

    fn size_report(
        &self,
        database: &Path,
    ) -> Result<barnhouse_domain::ports::SizeReport, StoreError> {
        crate::maintenance::size_report(database)
    }

    fn backup(&self, database: &Path, destination: &Path) -> Result<u64, StoreError> {
        let conn = open_read_only(database)?;
        vacuum_into(&conn, destination)
    }

    fn inspect_backup(&self, source: &Path) -> Result<(SchemaStatus, Vec<Workspace>), StoreError> {
        let conn = open_read_only(source)?;
        let integrity: String = conn
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .map_err(|e| {
                StoreError::Corrupt(format!("{} is not a valid database: {e}", source.display()))
            })?;
        if integrity != "ok" {
            return Err(StoreError::Corrupt(format!(
                "{} failed integrity check: {integrity}",
                source.display()
            )));
        }
        let status = migrations::status(&conn)?;
        if status.current_version == 0 {
            return Err(StoreError::Corrupt(format!(
                "{} is not a Barnhouse database",
                source.display()
            )));
        }
        drop(conn);
        let store = SqliteStore::open(source, OpenMode::ReadOnlyAnySchema)?;
        Ok((status, store.list_workspaces()?))
    }

    fn restore(&self, source: &Path, database: &Path) -> Result<RestoreOutcome, StoreError> {
        let (status, _) = self.inspect_backup(source)?;
        if same_file(source, database) {
            return Err(StoreError::Conflict(
                "the backup is the live database".to_owned(),
            ));
        }

        let pre_restore_backup = if database.is_file() {
            let dest = automatic_backup_path(database, "pre-restore");
            let conn = open_read_only(database)?;
            vacuum_into(&conn, &dest)?;
            Some(dest)
        } else {
            None
        };

        // The online backup API copies page by page under SQLite's own locks,
        // so the WAL and any concurrent readers stay consistent.
        let mut live = Connection::open(database).map_err(backend)?;
        live.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(backend)?;
        live.restore(MAIN_DB, source, None::<fn(rusqlite::backup::Progress)>)
            .map_err(backend)?;
        drop(live);

        // Re-open read-write: verifies the result and applies pending migrations.
        SqliteStore::open(database, OpenMode::ExistingOnly)?;
        Ok(RestoreOutcome {
            pre_restore_backup,
            restored_schema_version: status.current_version,
        })
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => false,
    }
}

#[cfg(test)]
#[path = "backup_tests.rs"]
mod tests;
