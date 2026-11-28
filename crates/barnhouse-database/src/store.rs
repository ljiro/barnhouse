use std::path::{Path, PathBuf};
use std::time::Duration;

use barnhouse_domain::ports::{
    OpenMode, SchemaStatus, StoreError, StoreHealth, StoreProvider, WorkspaceStore,
};
use barnhouse_domain::{Event, Workspace, WorkspaceId, WorkspaceName};
use barnhouse_shared::Timestamp;
use rusqlite::{Connection, ErrorCode, OpenFlags, OptionalExtension, params};

use crate::migrations;

const BUSY_TIMEOUT: Duration = Duration::from_millis(5_000);

pub(crate) fn backend(e: rusqlite::Error) -> StoreError {
    StoreError::Backend(e.to_string())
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
    conn: Connection,
    path: PathBuf,
    read_only: bool,
}

impl SqliteStore {
    /// Open a database.
    ///
    /// * `CreateIfMissing` / `ExistingOnly`: read-write; pending migrations are applied.
    /// * `ReadOnly`: never modifies the file; migrations are not applied.
    pub fn open(path: &Path, mode: OpenMode) -> Result<Self, StoreError> {
        let exists = path.is_file();
        if !exists && mode != OpenMode::CreateIfMissing {
            return Err(StoreError::NotFound {
                path: path.display().to_string(),
            });
        }
        let read_only = mode == OpenMode::ReadOnly;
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
            let applied = migrations::migrate(&mut conn)?;
            if !applied.is_empty() {
                tracing::info!(?applied, db = %path.display(), "database migrated");
            }
        } else {
            // Validate the schema even in read-only mode.
            migrations::status(&conn)?;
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

        // `unchecked_transaction` lets us keep `&self`; the connection is not
        // shared across threads (SqliteStore is !Sync).
        let tx = self.conn.unchecked_transaction().map_err(backend)?;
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
        tx.execute(
            "INSERT INTO events (id, workspace_id, task_id, event_type, payload_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                event.id.to_string(),
                event.workspace_id.as_str(),
                event.task_id,
                event.event_type.as_str(),
                payload,
                event.created_at.to_rfc3339(),
            ],
        )
        .map_err(backend)?;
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
