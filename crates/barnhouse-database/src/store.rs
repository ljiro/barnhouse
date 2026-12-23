use std::path::{Path, PathBuf};
use std::time::Duration;

use barnhouse_domain::ports::{
    OpenMode, RepositoryStore, SchemaStatus, StoreError, StoreHealth, StoreProvider, WorkspaceStore,
};
use barnhouse_domain::{
    Event, Repository, RepositoryId, RepositoryStatus, Workspace, WorkspaceId, WorkspaceName,
};
use barnhouse_shared::Timestamp;
use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension, params};

use crate::migrations;

const BUSY_TIMEOUT: Duration = Duration::from_millis(5_000);

/// Message prefix of a [`rusqlite::ErrorCode::SchemaChanged`] error.
const SCHEMA_CHANGED: &str = "the database schema changed during the query";

/// How many times a read that raced a schema change is run again.
const SCHEMA_RETRIES: usize = 8;

pub(crate) fn backend(e: rusqlite::Error) -> StoreError {
    match e {
        rusqlite::Error::SqliteFailure(f, _) if f.code == ErrorCode::SchemaChanged => {
            StoreError::Backend(format!("{SCHEMA_CHANGED}: {e}"))
        }
        e => {
            if crate::diag::enabled() && is_busy(&e) {
                crate::diag::record_busy(&"statement", None, &e.to_string());
            }
            StoreError::Backend(e.to_string())
        }
    }
}

fn is_busy(e: &rusqlite::Error) -> bool {
    matches!(
        e,
        rusqlite::Error::SqliteFailure(f, _)
            if matches!(f.code, ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
    )
}

/// Runs a read again when another connection changed the schema under it
/// (`db maintain`'s `VACUUM` and `PRAGMA optimize` do, ADR 0049).
///
/// Connecting a full-text table prepares a statement of its own while the
/// outer statement is being prepared. If the schema changes in between,
/// SQLite returns `SQLITE_SCHEMA` (`vtable constructor failed: <table>`)
/// without its usual re-prepare, so the whole read is simply run again. Only
/// that error is retried, and only for reads that touch full-text tables:
/// they are idempotent, and write transactions hold the write lock before
/// they prepare anything, so the schema cannot change under them.
pub(crate) fn retry_schema_change<T>(
    mut read: impl FnMut() -> Result<T, StoreError>,
) -> Result<T, StoreError> {
    let mut retries = 0;
    loop {
        match read() {
            Err(StoreError::Backend(m))
                if m.starts_with(SCHEMA_CHANGED) && retries < SCHEMA_RETRIES =>
            {
                retries += 1;
            }
            other => return other,
        }
    }
}

/// Opens [`SqliteStore`]s.
#[derive(Debug, Clone, Copy, Default)]
pub struct SqliteStoreProvider;

impl StoreProvider for SqliteStoreProvider {
    type Store = SqliteStore;

    fn open(&self, path: &Path, mode: OpenMode) -> Result<SqliteStore, StoreError> {
        SqliteStore::open(path, mode)
    }
}

/// A SQLite-backed store bound to one database file.
#[derive(Debug)]
pub struct SqliteStore {
    pub(crate) conn: Connection,
    path: PathBuf,
    read_only: bool,
}

impl SqliteStore {
    /// Begin a write transaction. `IMMEDIATE` takes the write lock up front,
    /// so concurrent writers wait under `busy_timeout`; a deferred one that
    /// reads first fails at once in WAL mode (`SQLITE_BUSY_SNAPSHOT`) when
    /// another process committed in between. `new_unchecked` keeps `&self`;
    /// the connection is not shared across threads (SqliteStore is !Sync).
    ///
    /// With `BARNHOUSE_DIAG_FILE` set, waits and holds over 250 ms and a busy
    /// timeout are recorded with the caller's `file:line`.
    #[track_caller]
    pub(crate) fn write_tx(&self) -> Result<crate::diag::WriteTx<'_>, StoreError> {
        self.write_tx_at(crate::diag::enabled(), std::panic::Location::caller())
    }

    pub(crate) fn write_tx_at(
        &self,
        diag: bool,
        site: &'static std::panic::Location<'static>,
    ) -> Result<crate::diag::WriteTx<'_>, StoreError> {
        let begin = || {
            rusqlite::Transaction::new_unchecked(
                &self.conn,
                rusqlite::TransactionBehavior::Immediate,
            )
        };
        if !diag {
            return begin()
                .map(|tx| crate::diag::WriteTx::new(tx, None))
                .map_err(backend);
        }
        let started = std::time::Instant::now();
        match begin() {
            Ok(tx) => {
                let acquired = std::time::Instant::now();
                let timing = crate::diag::Timing {
                    site,
                    wait: acquired - started,
                    acquired,
                };
                Ok(crate::diag::WriteTx::new(tx, Some(timing)))
            }
            Err(e) => {
                if is_busy(&e) {
                    crate::diag::record_busy(&site, Some(started.elapsed()), &e.to_string());
                    Err(StoreError::Backend(e.to_string()))
                } else {
                    Err(backend(e))
                }
            }
        }
    }

    /// Open a database.
    ///
    /// * `CreateIfMissing` / `ExistingOnly`: read-write; pending migrations are applied.
    /// * `ReadOnly`: never modifies the file; migrations are not applied, so a
    ///   database older than this build is refused (`StoreError::SchemaOutdated`).
    /// * `ReadOnlyAnySchema`: the same, but an older database is accepted.
    pub fn open(path: &Path, mode: OpenMode) -> Result<Self, StoreError> {
        let exists = path.is_file();
        if !exists && mode != OpenMode::CreateIfMissing {
            return Err(StoreError::NotFound {
                path: path.display().to_string(),
            });
        }
        let read_only = matches!(mode, OpenMode::ReadOnly | OpenMode::ReadOnlyAnySchema);
        let flags = if read_only {
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX
        } else {
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
        };
        let mut conn = Connection::open_with_flags(path, flags).map_err(backend)?;
        conn.busy_timeout(BUSY_TIMEOUT).map_err(backend)?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(backend)?;
        conn.pragma_update(None, "trusted_schema", "OFF")
            .map_err(backend)?;
        if !read_only {
            conn.pragma_update(None, "journal_mode", "WAL")
                .map_err(backend)?;
            conn.pragma_update(None, "synchronous", "FULL")
                .map_err(backend)?;
            if exists {
                let status = migrations::status(&conn)?;
                if status.current_version > 0 && status.current_version < migrations::LATEST_VERSION
                {
                    crate::backup::pre_migration_backup(
                        &conn,
                        path,
                        status.current_version,
                        migrations::LATEST_VERSION,
                    )?;
                }
            }
            let applied = migrations::migrate(&mut conn)?;
            if !applied.is_empty() {
                tracing::info!(?applied, db = %path.display(), "database migrated");
            }
        } else {
            // Validate the schema even in read-only mode. Read-only never
            // migrates, so an older database (version 0 is a database not yet
            // bootstrapped, as in the read-write branch) is refused with a
            // message that says what to do, instead of the raw "no such column"
            // from the first query that touches a newer column.
            let status = migrations::status(&conn)?;
            if mode == OpenMode::ReadOnly
                && status.current_version > 0
                && status.current_version < migrations::LATEST_VERSION
            {
                return Err(StoreError::SchemaOutdated {
                    found: status.current_version,
                    needed: migrations::LATEST_VERSION,
                });
            }
        }
        Ok(Self {
            conn,
            path: path.to_owned(),
            read_only,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    fn row_to_workspace(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawWorkspace> {
        Ok(RawWorkspace {
            id: row.get(0)?,
            name: row.get(1)?,
            root_path: row.get(2)?,
            created_at: row.get(3)?,
            updated_at: row.get(4)?,
        })
    }
}

struct RawWorkspace {
    id: String,
    name: String,
    root_path: String,
    created_at: String,
    updated_at: String,
}

impl RawWorkspace {
    fn into_domain(self) -> Result<Workspace, StoreError> {
        let corrupt = |field: &str, e: String| {
            StoreError::Corrupt(format!("workspaces.{field} for `{}`: {e}", self.id))
        };
        Ok(Workspace {
            id: WorkspaceId::new(self.id.clone()).map_err(|e| corrupt("id", e.to_string()))?,
            name: WorkspaceName::new(self.name.clone())
                .map_err(|e| corrupt("name", e.to_string()))?,
            root_path: PathBuf::from(&self.root_path),
            created_at: Timestamp::parse(&self.created_at)
                .map_err(|e| corrupt("created_at", e.to_string()))?,
            updated_at: Timestamp::parse(&self.updated_at)
                .map_err(|e| corrupt("updated_at", e.to_string()))?,
        })
    }
}

pub(crate) fn insert_event(
    conn: &Connection,
    event: &Event,
    payload: &str,
) -> Result<(), StoreError> {
    conn.prepare_cached(
        "INSERT INTO events (id, workspace_id, task_id, event_type, payload_json, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )
    .map_err(backend)?
    .execute(params![
        event.id.to_string(),
        event.workspace_id.as_str(),
        event.task_id,
        event.event_type.as_str(),
        payload,
        event.created_at.to_rfc3339(),
    ])
    .map_err(backend)?;
    Ok(())
}

fn utf8_path(path: &Path) -> Result<&str, StoreError> {
    path.to_str()
        .ok_or_else(|| StoreError::Backend(format!("path {} is not valid UTF-8", path.display())))
}

const REPOSITORY_COLUMNS: &str = "id, workspace_id, name, path, remote_url, default_branch, \
     current_branch, head_commit, indexed_commit, status, created_at, updated_at, last_inspected_at";

struct RawRepository {
    fields: [Option<String>; 13],
}

impl RawRepository {
    fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        let mut fields: [Option<String>; 13] = Default::default();
        for (i, f) in fields.iter_mut().enumerate() {
            *f = row.get(i)?;
        }
        Ok(Self { fields })
    }

    fn into_domain(self) -> Result<Repository, StoreError> {
        let [
            id,
            ws,
            name,
            path,
            remote,
            default_branch,
            branch,
            head,
            indexed,
            status,
            created,
            updated,
            inspected,
        ] = self.fields;
        let id = id.unwrap_or_default();
        let corrupt = |field: &str, e: String| {
            StoreError::Corrupt(format!("repositories.{field} for `{id}`: {e}"))
        };
        let ts = |field: &str, v: Option<String>| -> Result<Timestamp, StoreError> {
            Timestamp::parse(&v.unwrap_or_default()).map_err(|e| corrupt(field, e.to_string()))
        };
        Ok(Repository {
            id: RepositoryId::new(id.clone()).map_err(|e| corrupt("id", e.to_string()))?,
            workspace_id: WorkspaceId::new(ws.unwrap_or_default())
                .map_err(|e| corrupt("workspace_id", e.to_string()))?,
            name: name.unwrap_or_default(),
            path: PathBuf::from(path.unwrap_or_default()),
            remote_url: remote,
            default_branch,
            current_branch: branch,
            head_commit: head,
            indexed_commit: indexed,
            status: status
                .as_deref()
                .and_then(RepositoryStatus::parse)
                .ok_or_else(|| corrupt("status", format!("{status:?}")))?,
            created_at: ts("created_at", created)?,
            updated_at: ts("updated_at", updated)?,
            last_inspected_at: inspected
                .map(|v| {
                    Timestamp::parse(&v).map_err(|e| corrupt("last_inspected_at", e.to_string()))
                })
                .transpose()?,
        })
    }
}

const WORKSPACE_COLUMNS: &str = "id, name, root_path, created_at, updated_at";

impl WorkspaceStore for SqliteStore {
    fn create_workspace(
        &self,
        workspace: &Workspace,
        config_json: &str,
        event: &Event,
    ) -> Result<(), StoreError> {
        let root = workspace.root_path.to_str().ok_or_else(|| {
            StoreError::Backend(format!(
                "workspace root {} is not valid UTF-8",
                workspace.root_path.display()
            ))
        })?;
        let payload = serde_json::to_string(&event.payload)
            .map_err(|e| StoreError::Backend(e.to_string()))?;

        let tx = self.write_tx()?;
        let inserted = tx.execute(
            "INSERT INTO workspaces (id, name, root_path, config_json, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                workspace.id.as_str(),
                workspace.name.as_str(),
                root,
                config_json,
                workspace.created_at.to_rfc3339(),
                workspace.updated_at.to_rfc3339(),
            ],
        );
        match inserted {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == ErrorCode::ConstraintViolation =>
            {
                return Err(StoreError::Conflict(format!(
                    "workspace `{}` already exists",
                    workspace.id
                )));
            }
            Err(e) => return Err(backend(e)),
        }
        insert_event(&tx, event, &payload)?;
        tx.commit().map_err(backend)
    }

    fn get_workspace(&self, id: &WorkspaceId) -> Result<Option<Workspace>, StoreError> {
        let raw = self
            .conn
            .prepare_cached(&format!(
                "SELECT {WORKSPACE_COLUMNS} FROM workspaces WHERE id = ?1"
            ))
            .map_err(backend)?
            .query_row([id.as_str()], Self::row_to_workspace)
            .optional()
            .map_err(backend)?;
        raw.map(RawWorkspace::into_domain).transpose()
    }

    fn list_workspaces(&self) -> Result<Vec<Workspace>, StoreError> {
        let mut stmt = self
            .conn
            .prepare_cached(&format!(
                "SELECT {WORKSPACE_COLUMNS} FROM workspaces ORDER BY id"
            ))
            .map_err(backend)?;
        let rows = stmt
            .query_map([], Self::row_to_workspace)
            .map_err(backend)?;
        rows.map(|r| r.map_err(backend).and_then(RawWorkspace::into_domain))
            .collect()
    }

    fn count_events(&self, workspace_id: &WorkspaceId) -> Result<u64, StoreError> {
        self.conn
            .prepare_cached("SELECT COUNT(*) FROM events WHERE workspace_id = ?1")
            .map_err(backend)?
            .query_row([workspace_id.as_str()], |r| r.get::<_, i64>(0))
            .map(|n| u64::try_from(n).unwrap_or(0))
            .map_err(backend)
    }

    fn schema_status(&self) -> Result<SchemaStatus, StoreError> {
        migrations::status(&self.conn)
    }

    fn health(&self) -> Result<StoreHealth, StoreError> {
        let mut integrity_errors = Vec::new();
        {
            let mut stmt = self
                .conn
                .prepare("PRAGMA integrity_check")
                .map_err(backend)?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(backend)?;
            for row in rows {
                let msg = row.map_err(backend)?;
                if msg != "ok" {
                    integrity_errors.push(msg);
                }
            }
        }
        let foreign_key_violations = {
            let mut stmt = self
                .conn
                .prepare("PRAGMA foreign_key_check")
                .map_err(backend)?;
            let mut rows = stmt.query([]).map_err(backend)?;
            let mut n = 0u64;
            while rows.next().map_err(backend)?.is_some() {
                n += 1;
            }
            n
        };
        let foreign_keys_enabled: bool = self
            .conn
            .pragma_query_value(None, "foreign_keys", |r| r.get(0))
            .map_err(backend)?;
        let journal_mode: String = self
            .conn
            .pragma_query_value(None, "journal_mode", |r| r.get(0))
            .map_err(backend)?;
        let page_count: i64 = self
            .conn
            .pragma_query_value(None, "page_count", |r| r.get(0))
            .map_err(backend)?;
        let page_size: i64 = self
            .conn
            .pragma_query_value(None, "page_size", |r| r.get(0))
            .map_err(backend)?;
        let fts5_available: bool = self
            .conn
            .query_row("SELECT sqlite_compileoption_used('ENABLE_FTS5')", [], |r| {
                r.get(0)
            })
            .map_err(backend)?;
        let sqlite_version: String = self
            .conn
            .query_row("SELECT sqlite_version()", [], |r| r.get(0))
            .map_err(backend)?;
        Ok(StoreHealth {
            integrity_errors,
            foreign_key_violations,
            foreign_keys_enabled,
            journal_mode,
            size_bytes: u64::try_from(page_count.saturating_mul(page_size)).unwrap_or(0),
            fts5_available,
            engine_version: sqlite_version,
        })
    }
}

impl RepositoryStore for SqliteStore {
    fn upsert_repository(
        &self,
        repository: &Repository,
        event: Option<&Event>,
    ) -> Result<(), StoreError> {
        let path = utf8_path(&repository.path)?;
        let tx = self.write_tx()?;
        // Whether the repository was searchable before (None: a new row).
        let was_searchable: Option<bool> = tx
            .prepare_cached("SELECT status FROM repositories WHERE id = ?1")
            .map_err(backend)?
            .query_row([repository.id.as_str()], |r| r.get::<_, String>(0))
            .optional()
            .map_err(backend)?
            .map(|status| status != RepositoryStatus::Unregistered.as_str());
        // `created_at` is preserved on update.
        let result = tx
            .prepare_cached(
                "INSERT INTO repositories (id, workspace_id, name, path, remote_url, default_branch,
                     current_branch, head_commit, indexed_commit, status, created_at, updated_at,
                     last_inspected_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                 ON CONFLICT (id) DO UPDATE SET
                     workspace_id = excluded.workspace_id,
                     name = excluded.name,
                     path = excluded.path,
                     remote_url = excluded.remote_url,
                     default_branch = excluded.default_branch,
                     current_branch = excluded.current_branch,
                     head_commit = excluded.head_commit,
                     indexed_commit = excluded.indexed_commit,
                     status = excluded.status,
                     updated_at = excluded.updated_at,
                     last_inspected_at = excluded.last_inspected_at",
            )
            .map_err(backend)?
            .execute(params![
                repository.id.as_str(),
                repository.workspace_id.as_str(),
                repository.name,
                path,
                repository.remote_url,
                repository.default_branch,
                repository.current_branch,
                repository.head_commit,
                repository.indexed_commit,
                repository.status.as_str(),
                repository.created_at.to_rfc3339(),
                repository.updated_at.to_rfc3339(),
                repository.last_inspected_at.map(|t| t.to_rfc3339()),
            ]);
        match result {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == ErrorCode::ConstraintViolation =>
            {
                return Err(StoreError::Conflict(format!(
                    "another registered repository already uses {path}"
                )));
            }
            Err(e) => return Err(backend(e)),
        }
        // An unregistered repository leaves the full-text index (its rows
        // would still count in ranking statistics); registered again, its
        // current snapshot's rows come back. The upsert never changes
        // `current_snapshot_id`, so the rows need syncing only when the
        // repository is new or its searchability changed: the after-edit
        // hook upserts on every edit, and a sync scans all of the
        // repository's rows under the write lock.
        let searchable = repository.status != RepositoryStatus::Unregistered;
        if was_searchable != Some(searchable) {
            let current: Option<String> = tx
                .query_row(
                    "SELECT s.membership_id FROM repositories r
                     LEFT JOIN index_snapshots s ON s.id = r.current_snapshot_id
                     WHERE r.id = ?1",
                    [repository.id.as_str()],
                    |r| r.get(0),
                )
                .map_err(backend)?;
            let snapshot = match current {
                Some(snapshot) if searchable => snapshot,
                _ => String::new(),
            };
            crate::index_store::sync_search_rows(&tx, repository.id.as_str(), &snapshot)?;
        }
        if let Some(event) = event {
            let payload = serde_json::to_string(&event.payload)
                .map_err(|e| StoreError::Backend(e.to_string()))?;
            insert_event(&tx, event, &payload)?;
        }
        tx.commit().map_err(backend)
    }

    fn get_repository(&self, id: &RepositoryId) -> Result<Option<Repository>, StoreError> {
        let raw = self
            .conn
            .prepare_cached(&format!(
                "SELECT {REPOSITORY_COLUMNS} FROM repositories WHERE id = ?1"
            ))
            .map_err(backend)?
            .query_row([id.as_str()], RawRepository::from_row)
            .optional()
            .map_err(backend)?;
        raw.map(RawRepository::into_domain).transpose()
    }

    fn list_repositories(&self, workspace_id: &WorkspaceId) -> Result<Vec<Repository>, StoreError> {
        let mut stmt = self
            .conn
            .prepare_cached(&format!(
                "SELECT {REPOSITORY_COLUMNS} FROM repositories WHERE workspace_id = ?1 ORDER BY id"
            ))
            .map_err(backend)?;
        let rows = stmt
            .query_map([workspace_id.as_str()], RawRepository::from_row)
            .map_err(backend)?;
        rows.map(|r| r.map_err(backend).and_then(RawRepository::into_domain))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use barnhouse_domain::EventType;

    use super::*;

    fn workspace(id: &str) -> Workspace {
        let now = Timestamp::now();
        Workspace {
            id: WorkspaceId::new(id).unwrap(),
            name: WorkspaceName::new("Test").unwrap(),
            root_path: PathBuf::from("/tmp/ws"),
            created_at: now,
            updated_at: now,
        }
    }

    fn event(ws: &Workspace) -> Event {
        Event::new(
            ws.id.clone(),
            EventType::WorkspaceInitialized,
            serde_json::json!({"root": "/tmp/ws"}),
        )
    }

    fn temp_store() -> (tempfile::TempDir, SqliteStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = SqliteStore::open(&dir.path().join("b.db"), OpenMode::CreateIfMissing).unwrap();
        (dir, store)
    }

    #[test]
    fn opening_a_current_database_does_not_wait_for_the_write_lock() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("barnhouse.db");
        drop(SqliteStore::open(&path, OpenMode::CreateIfMissing).unwrap());
        let writer = Connection::open(&path).unwrap();
        writer.execute_batch("BEGIN IMMEDIATE").unwrap();

        SqliteStore::open(&path, OpenMode::ExistingOnly).unwrap();
    }

    #[test]
    fn existing_only_does_not_create() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("missing.db");
        for mode in [OpenMode::ExistingOnly, OpenMode::ReadOnly] {
            assert!(matches!(
                SqliteStore::open(&path, mode).unwrap_err(),
                StoreError::NotFound { .. }
            ));
        }
        assert!(!path.exists());
    }

    #[test]
    fn connection_pragmas_are_applied() {
        let (_dir, store) = temp_store();
        let h = store.health().unwrap();
        assert!(h.foreign_keys_enabled);
        assert_eq!(h.journal_mode, "wal");
        assert!(h.integrity_errors.is_empty());
        assert_eq!(h.foreign_key_violations, 0);
        assert!(
            h.fts5_available,
            "bundled SQLite must include FTS5 (needed in M4)"
        );
    }

    #[test]
    fn create_and_get_workspace_round_trip() {
        let (_dir, store) = temp_store();
        let ws = workspace("alpha");
        store.create_workspace(&ws, "{}", &event(&ws)).unwrap();
        assert_eq!(store.get_workspace(&ws.id).unwrap(), Some(ws.clone()));
        assert_eq!(store.list_workspaces().unwrap(), vec![ws.clone()]);
        assert_eq!(store.count_events(&ws.id).unwrap(), 1);
    }

    #[test]
    fn duplicate_workspace_is_conflict_and_atomic() {
        let (_dir, store) = temp_store();
        let ws = workspace("alpha");
        store.create_workspace(&ws, "{}", &event(&ws)).unwrap();
        let err = store.create_workspace(&ws, "{}", &event(&ws)).unwrap_err();
        assert!(matches!(err, StoreError::Conflict(_)));
        // The failed attempt must not have written a second event.
        assert_eq!(store.count_events(&ws.id).unwrap(), 1);
    }

    #[test]
    fn foreign_keys_are_enforced() {
        let (_dir, store) = temp_store();
        let err = store.conn.execute(
            "INSERT INTO events (id, workspace_id, event_type, payload_json, created_at)
             VALUES ('e', 'nope', 'x', '{}', 't')",
            [],
        );
        assert!(
            err.is_err(),
            "event referencing a missing workspace must fail"
        );
    }

    #[test]
    fn read_only_store_reads_but_cannot_write() {
        let (dir, store) = temp_store();
        let ws = workspace("alpha");
        store.create_workspace(&ws, "{}", &event(&ws)).unwrap();
        drop(store);
        let ro = SqliteStore::open(&dir.path().join("b.db"), OpenMode::ReadOnly).unwrap();
        assert!(ro.is_read_only());
        assert_eq!(ro.list_workspaces().unwrap().len(), 1);
        let other = workspace("beta");
        assert!(ro.create_workspace(&other, "{}", &event(&other)).is_err());
    }

    fn repository(ws: &Workspace, id: &str, path: &str) -> Repository {
        let now = Timestamp::now();
        Repository {
            id: RepositoryId::new(id).unwrap(),
            workspace_id: ws.id.clone(),
            name: id.to_owned(),
            path: PathBuf::from(path),
            remote_url: Some("https://example.invalid/r.git".into()),
            default_branch: Some("main".into()),
            current_branch: Some("main".into()),
            head_commit: Some("abc".into()),
            indexed_commit: None,
            status: RepositoryStatus::Active,
            created_at: now,
            updated_at: now,
            last_inspected_at: Some(now),
        }
    }

    #[test]
    fn repository_upsert_round_trip_preserves_created_at() {
        let (_dir, store) = temp_store();
        let ws = workspace("alpha");
        store.create_workspace(&ws, "{}", &event(&ws)).unwrap();
        let repo = repository(&ws, "frontend", "/w/frontend");
        let ev = Event::new(
            ws.id.clone(),
            EventType::RepositoryRegistered,
            serde_json::json!({}),
        );
        store.upsert_repository(&repo, Some(&ev)).unwrap();
        assert_eq!(store.get_repository(&repo.id).unwrap(), Some(repo.clone()));
        assert_eq!(store.count_events(&ws.id).unwrap(), 2);

        let mut updated = repo.clone();
        updated.current_branch = Some("feature".into());
        updated.created_at = Timestamp::parse("2030-01-01T00:00:00Z").unwrap();
        store.upsert_repository(&updated, None).unwrap();
        let got = store.get_repository(&repo.id).unwrap().unwrap();
        assert_eq!(got.current_branch.as_deref(), Some("feature"));
        assert_eq!(
            got.created_at, repo.created_at,
            "created_at must not change on update"
        );
        assert_eq!(store.list_repositories(&ws.id).unwrap().len(), 1);
    }

    #[test]
    fn registered_paths_are_unique_but_unregistered_rows_may_share() {
        let (_dir, store) = temp_store();
        let ws = workspace("alpha");
        store.create_workspace(&ws, "{}", &event(&ws)).unwrap();
        let mut a = repository(&ws, "a", "/w/shared");
        store.upsert_repository(&a, None).unwrap();
        let b = repository(&ws, "b", "/w/shared");
        assert!(matches!(
            store.upsert_repository(&b, None).unwrap_err(),
            StoreError::Conflict(_)
        ));
        a.status = RepositoryStatus::Unregistered;
        store.upsert_repository(&a, None).unwrap();
        store.upsert_repository(&b, None).unwrap();
    }

    #[test]
    fn failed_repository_upsert_writes_no_event() {
        let (_dir, store) = temp_store();
        let ws = workspace("alpha");
        store.create_workspace(&ws, "{}", &event(&ws)).unwrap();
        store
            .upsert_repository(&repository(&ws, "a", "/w/x"), None)
            .unwrap();
        let ev = Event::new(
            ws.id.clone(),
            EventType::RepositoryRegistered,
            serde_json::json!({}),
        );
        assert!(
            store
                .upsert_repository(&repository(&ws, "b", "/w/x"), Some(&ev))
                .is_err()
        );
        assert_eq!(store.count_events(&ws.id).unwrap(), 1);
    }

    #[test]
    fn data_survives_reopen() {
        let (dir, store) = temp_store();
        let ws = workspace("alpha");
        store.create_workspace(&ws, "{}", &event(&ws)).unwrap();
        drop(store);
        let reopened = SqliteStore::open(&dir.path().join("b.db"), OpenMode::ExistingOnly).unwrap();
        assert_eq!(reopened.get_workspace(&ws.id).unwrap(), Some(ws));
    }
}
