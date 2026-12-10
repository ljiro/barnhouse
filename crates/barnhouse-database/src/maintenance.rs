//! Database maintenance (ADR 0023): release the index of unregistered
//! repositories (with their commit history), drop index data nothing refers
//! to, then compact (full-text indexes merged, then `VACUUM`). Memories, tasks and activity are never touched; packets and
//! other records only under `[retention]` (`retention.rs`).

use std::path::Path;

use barnhouse_domain::ports::{
    MaintenanceReport, OpenMode, RetentionCutoffs, SizeReport, StoreError,
};
use barnhouse_shared::Timestamp;
use rusqlite::Connection;

use crate::store::{SqliteStore, backend};

/// Snapshots of repositories that are no longer registered: their index
/// is kept until maintenance releases it (registering the repository again
/// re-indexes it).
const RELEASED: &str = "SELECT s.id FROM index_snapshots s
     JOIN repositories r ON r.id = s.repository_id
     WHERE r.status = 'unregistered' AND s.status <> 'running'
       AND (EXISTS (SELECT 1 FROM snapshot_files sf WHERE sf.snapshot_id = s.id)
            OR r.current_snapshot_id = s.id)";

/// Full-text tables. Deletes leave records behind until segments merge
/// (contentless `history_fts` gets a full set on every history
/// replacement); `optimize` merges each into one segment.
const FTS_TABLES: [&str; 5] = [
    "file_terms_fts",
    "symbols_search_fts",
    "paths_search_fts",
    "history_fts",
    "memories_fts",
];

/// File versions no snapshot refers to: in no file list and not in the
/// journal of the last refresh of a list (which keeps what the refresh
/// removed).
const UNREFERENCED: &str = "SELECT f.id FROM files f
     WHERE NOT EXISTS (SELECT 1 FROM snapshot_files sf WHERE sf.file_id = f.id)
       AND NOT EXISTS (SELECT 1 FROM snapshot_changes c WHERE c.file_id = f.id)";

/// Snapshots nothing refers to: not current, not the one a current refresh
/// started from (its list is rebuilt from the journal), not running, no
/// linked or produced files or symbols, and no file list of their own.
const UNUSED_SNAPSHOTS: &str = "SELECT s.id FROM index_snapshots s
     WHERE s.status <> 'running'
       AND s.id NOT IN (SELECT current_snapshot_id FROM repositories
                        WHERE current_snapshot_id IS NOT NULL)
       AND s.id NOT IN (SELECT t.refreshed_from FROM index_snapshots t
                        JOIN repositories r ON r.current_snapshot_id = t.id
                        WHERE t.refreshed_from IS NOT NULL)
       AND NOT EXISTS (SELECT 1 FROM snapshot_files sf WHERE sf.snapshot_id = s.id)
       AND NOT EXISTS (SELECT 1 FROM files f WHERE f.snapshot_id = s.id)
       AND NOT EXISTS (SELECT 1 FROM symbols y WHERE y.snapshot_id = s.id)";

fn count(conn: &Connection, sql: &str) -> Result<u64, StoreError> {
    conn.query_row(&format!("SELECT COUNT(*) FROM ({sql})"), [], |r| {
        r.get::<_, i64>(0)
    })
    .map(|n| u64::try_from(n).unwrap_or(0))
    .map_err(backend)
}

fn file_size(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |m| m.len())
        + std::fs::metadata(path.with_extension("db-wal")).map_or(0, |m| m.len())
}

pub(crate) fn size_report(database: &Path) -> Result<SizeReport, StoreError> {
    let store = SqliteStore::open(database, OpenMode::ReadOnly)?;
    let conn = &store.conn;
    let page_size: i64 = conn
        .pragma_query_value(None, "page_size", |r| r.get(0))
        .map_err(backend)?;
    let free: i64 = conn
        .pragma_query_value(None, "freelist_count", |r| r.get(0))
        .map_err(backend)?;
    Ok(SizeReport {
        bytes: file_size(database),
        free_bytes: u64::try_from(page_size * free).unwrap_or(0),
        unreferenced_file_versions: count(conn, UNREFERENCED)?,
        released_snapshots: count(conn, RELEASED)?,
    })
}

/// Maintenance with nothing set to be retained by age.
#[cfg(test)]
pub(crate) fn maintain(database: &Path, dry_run: bool) -> Result<MaintenanceReport, StoreError> {
    maintain_retaining(database, dry_run, &RetentionCutoffs::default())
}

pub(crate) fn maintain_retaining(
    database: &Path,
    dry_run: bool,
    retention: &RetentionCutoffs,
) -> Result<MaintenanceReport, StoreError> {
    let bytes_before = file_size(database);
    let store = SqliteStore::open(database, OpenMode::ExistingOnly)?;
    let mut report = MaintenanceReport {
        dry_run,
        bytes_before,
        ..MaintenanceReport::default()
    };
    {
        let tx = store.write_tx()?;
        report.released_snapshots = count(&tx, RELEASED)?;
        tx.execute(
            "UPDATE repositories SET current_snapshot_id = NULL, current_membership_id = NULL
             WHERE status = 'unregistered'",
            [],
        )
        .map_err(backend)?;
        tx.execute(
            &format!("DELETE FROM snapshot_files WHERE snapshot_id IN ({RELEASED})"),
            [],
        )
        .map_err(backend)?;
        // Refresh journals of released repositories keep file versions alive.
        tx.execute(
            "DELETE FROM snapshot_changes WHERE snapshot_id IN (
                 SELECT s.id FROM index_snapshots s
                 JOIN repositories r ON r.id = s.repository_id
                 WHERE r.status = 'unregistered')",
            [],
        )
        .map_err(backend)?;
        // Commit history (migration 0015): commit files cascade and the
        // full-text rows follow through their delete trigger; registering
        // the repository again reads its history afresh.
        tx.execute(
            "DELETE FROM history_commits WHERE repository_id IN
                 (SELECT id FROM repositories WHERE status = 'unregistered')",
            [],
        )
        .map_err(backend)?;
        tx.execute(
            "DELETE FROM history_state WHERE repository_id IN
                 (SELECT id FROM repositories WHERE status = 'unregistered')",
            [],
        )
        .map_err(backend)?;
        report.unreferenced_file_versions = count(&tx, UNREFERENCED)?;
        report.symbols = count(
            &tx,
            &format!("SELECT id FROM symbols WHERE file_id IN ({UNREFERENCED})"),
        )?;
        // Symbols, imports, exports, HTTP calls and call sites cascade; the
        // search indexes follow through their delete triggers.
        tx.execute(
            &format!("DELETE FROM files WHERE id IN ({UNREFERENCED})"),
            [],
        )
        .map_err(backend)?;
        report.snapshots = count(&tx, UNUSED_SNAPSHOTS)?;
        tx.execute(
            &format!("DELETE FROM index_jobs WHERE snapshot_id IN ({UNUSED_SNAPSHOTS})"),
            [],
        )
        .map_err(backend)?;
        tx.execute(
            &format!("DELETE FROM index_snapshots WHERE id IN ({UNUSED_SNAPSHOTS})"),
            [],
        )
        .map_err(backend)?;
        report.expired_sessions = crate::retention::expire_sessions(&tx, Timestamp::now())?;
        report.retention = crate::retention::prune(&tx, retention)?;
        if dry_run {
            tx.rollback().map_err(backend)?;
        } else {
            tx.commit().map_err(backend)?;
        }
    }
    if !dry_run {
        let tx = store.write_tx()?;
        for table in FTS_TABLES {
            tx.execute(
                &format!("INSERT INTO {table} ({table}) VALUES ('optimize')"),
                [],
            )
            .map_err(backend)?;
        }
        tx.commit().map_err(backend)?;
        store
            .conn
            .execute_batch(
                "PRAGMA wal_checkpoint(TRUNCATE); VACUUM; PRAGMA optimize; PRAGMA wal_checkpoint(TRUNCATE);",
            )
            .map_err(|e| match e {
                rusqlite::Error::SqliteFailure(f, _)
                    if f.code == rusqlite::ErrorCode::DatabaseBusy =>
                {
                    StoreError::Backend(
                        "the database is in use (an agent hook or MCP server); try again".into(),
                    )
                }
                other => backend(other),
            })?;
    }
    drop(store);
    report.bytes_after = if dry_run {
        bytes_before
    } else {
        file_size(database)
    };
    Ok(report)
}
