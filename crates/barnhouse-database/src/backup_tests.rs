use std::path::{Path, PathBuf};

use barnhouse_domain::ports::{
    DatabaseMaintenance, OpenMode, RepositoryStore, StoreError, WorkspaceStore,
};
use barnhouse_domain::{
    Event, EventType, Repository, RepositoryId, RepositoryStatus, Workspace, WorkspaceId,
    WorkspaceName,
};
use barnhouse_shared::Timestamp;
use rusqlite::{Connection, params};

use super::BACKUP_DIR;
use crate::migrations::{LATEST_VERSION, MIGRATIONS};
use crate::{SqliteStore, SqliteStoreProvider};

fn workspace(id: &str) -> Workspace {
    let now = Timestamp::now();
    Workspace {
        id: WorkspaceId::new(id).unwrap(),
        name: WorkspaceName::new("W").unwrap(),
        root_path: PathBuf::from("/w"),
        created_at: now,
        updated_at: now,
    }
}

fn add_repo(store: &SqliteStore, ws: &WorkspaceId, id: &str) {
    let now = Timestamp::now();
    store
        .upsert_repository(
            &Repository {
                id: RepositoryId::new(id).unwrap(),
                workspace_id: ws.clone(),
                name: id.into(),
                path: PathBuf::from(format!("/w/{id}")),
                remote_url: None,
                default_branch: None,
                current_branch: None,
                head_commit: None,
                indexed_commit: None,
                status: RepositoryStatus::Active,
                created_at: now,
                updated_at: now,
                last_inspected_at: None,
            },
            None,
        )
        .unwrap();
}

fn seeded(dir: &Path) -> PathBuf {
    let db = dir.join("state/barnhouse.db");
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    let store = SqliteStore::open(&db, OpenMode::CreateIfMissing).unwrap();
    let ws = workspace("w");
    store
        .create_workspace(
            &ws,
            "{}",
            &Event::new(
                ws.id.clone(),
                EventType::WorkspaceInitialized,
                serde_json::json!({}),
            ),
        )
        .unwrap();
    add_repo(&store, &ws.id, "a");
    db
}

fn repo_ids(db: &Path) -> Vec<String> {
    let store = SqliteStore::open(db, OpenMode::ReadOnly).unwrap();
    store
        .list_repositories(&WorkspaceId::new("w").unwrap())
        .unwrap()
        .into_iter()
        .map(|r| r.id.to_string())
        .collect()
}

fn backups(db: &Path) -> Vec<PathBuf> {
    let dir = db.parent().unwrap().join(BACKUP_DIR);
    let mut out: Vec<PathBuf> = match std::fs::read_dir(dir) {
        Ok(rd) => rd.map(|e| e.unwrap().path()).collect(),
        Err(_) => Vec::new(),
    };
    out.sort();
    out
}

fn schema_version(db: &Path) -> u32 {
    let conn = Connection::open(db).unwrap();
    conn.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
        [],
        |r| r.get(0),
    )
    .unwrap()
}

/// A database at an older schema version, built from the real migrations.
fn database_at_version(path: &Path, version: u32) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let conn = Connection::open(path).unwrap();
    conn.execute_batch(
        "CREATE TABLE schema_migrations (version INTEGER PRIMARY KEY NOT NULL, name TEXT NOT NULL,
             checksum TEXT NOT NULL, applied_at TEXT NOT NULL) STRICT;",
    )
    .unwrap();
    for m in MIGRATIONS.iter().filter(|m| m.version <= version) {
        conn.execute_batch(m.sql).unwrap();
        conn.execute(
            "INSERT INTO schema_migrations VALUES (?1, ?2, ?3, '2026-01-01T00:00:00.000Z')",
            params![m.version, m.name, m.checksum()],
        )
        .unwrap();
    }
    conn.execute(
        "INSERT INTO workspaces VALUES ('w', 'W', '/w', '{}', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
}

#[test]
fn backup_is_consistent_and_never_overwrites() {
    let tmp = tempfile::tempdir().unwrap();
    let db = seeded(tmp.path());
    let dest = tmp.path().join("copy.db");
    let size = SqliteStoreProvider.backup(&db, &dest).unwrap();
    assert!(size > 0);
    // Data still in the WAL is included.
    assert_eq!(repo_ids(&dest), vec!["a"]);
    let err = SqliteStoreProvider.backup(&db, &dest).unwrap_err();
    assert!(matches!(err, StoreError::Conflict(_)), "{err}");
    assert!(matches!(
        SqliteStoreProvider.backup(&tmp.path().join("missing.db"), &tmp.path().join("x.db")),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn pre_migration_backup_preserves_old_version() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("state/barnhouse.db");
    database_at_version(&db, 2);
    SqliteStore::open(&db, OpenMode::ExistingOnly).unwrap();

    let found = backups(&db);
    assert_eq!(found.len(), 1, "{found:?}");
    let name = found[0].file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        name.starts_with(&format!("pre-migration-v2-to-v{LATEST_VERSION}-")),
        "{name}"
    );
    assert_eq!(schema_version(&found[0]), 2);
    assert_eq!(schema_version(&db), LATEST_VERSION);
    let store = SqliteStore::open(&db, OpenMode::ReadOnly).unwrap();
    assert_eq!(
        store.list_workspaces().unwrap().len(),
        1,
        "data survives migration"
    );

    // Already current: no further backups.
    SqliteStore::open(&db, OpenMode::ExistingOnly).unwrap();
    assert_eq!(backups(&db).len(), 1);
}

#[test]
fn fresh_database_needs_no_backup() {
    let tmp = tempfile::tempdir().unwrap();
    let db = seeded(tmp.path());
    assert!(backups(&db).is_empty());
}

#[test]
fn failed_backup_blocks_migration() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("state/barnhouse.db");
    database_at_version(&db, 1);
    // A file where the backup directory should be makes the backup fail.
    std::fs::write(db.parent().unwrap().join(BACKUP_DIR), "not a dir").unwrap();
    let err = SqliteStore::open(&db, OpenMode::ExistingOnly).unwrap_err();
    assert!(err.to_string().contains("refusing to migrate"), "{err}");
    assert_eq!(schema_version(&db), 1, "database must be untouched");
}

#[test]
fn inspect_backup_rejects_invalid_sources() {
    let tmp = tempfile::tempdir().unwrap();
    let junk = tmp.path().join("junk.db");
    std::fs::write(&junk, "definitely not sqlite").unwrap();
    assert!(SqliteStoreProvider.inspect_backup(&junk).is_err());

    let empty = tmp.path().join("empty.db");
    Connection::open(&empty)
        .unwrap()
        .execute_batch("CREATE TABLE t (x);")
        .unwrap();
    let err = SqliteStoreProvider.inspect_backup(&empty).unwrap_err();
    assert!(
        err.to_string().contains("not a Barnhouse database"),
        "{err}"
    );

    let db = seeded(tmp.path());
    let tampered = tmp.path().join("tampered.db");
    SqliteStoreProvider.backup(&db, &tampered).unwrap();
    Connection::open(&tampered)
        .unwrap()
        .execute(
            "UPDATE schema_migrations SET checksum = 'x' WHERE version = 1",
            [],
        )
        .unwrap();
    assert!(matches!(
        SqliteStoreProvider.inspect_backup(&tampered),
        Err(StoreError::MigrationMismatch { .. })
    ));

    let newer = tmp.path().join("newer.db");
    SqliteStoreProvider.backup(&db, &newer).unwrap();
    Connection::open(&newer)
        .unwrap()
        .execute(
            "INSERT INTO schema_migrations VALUES (999, 'future', 'c', 't')",
            [],
        )
        .unwrap();
    assert!(matches!(
        SqliteStoreProvider.inspect_backup(&newer),
        Err(StoreError::SchemaTooNew { .. })
    ));

    assert!(matches!(
        SqliteStoreProvider.inspect_backup(&tmp.path().join("missing.db")),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn restore_round_trip_keeps_pre_restore_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let db = seeded(tmp.path());
    let snapshot = tmp.path().join("snapshot.db");
    SqliteStoreProvider.backup(&db, &snapshot).unwrap();

    {
        let store = SqliteStore::open(&db, OpenMode::ExistingOnly).unwrap();
        add_repo(&store, &WorkspaceId::new("w").unwrap(), "b");
    }
    assert_eq!(repo_ids(&db), vec!["a", "b"]);

    let outcome = SqliteStoreProvider.restore(&snapshot, &db).unwrap();
    assert_eq!(outcome.restored_schema_version, LATEST_VERSION);
    assert_eq!(repo_ids(&db), vec!["a"]);
    let pre = outcome.pre_restore_backup.unwrap();
    assert_eq!(
        repo_ids(&pre),
        vec!["a", "b"],
        "state before restore is kept"
    );

    let err = SqliteStoreProvider.restore(&db, &db).unwrap_err();
    assert!(matches!(err, StoreError::Conflict(_)));
}

#[test]
fn restoring_an_older_backup_migrates_it() {
    let tmp = tempfile::tempdir().unwrap();
    let db = seeded(tmp.path());
    let old = tmp.path().join("old/v2.db");
    database_at_version(&old, 2);
    let outcome = SqliteStoreProvider.restore(&old, &db).unwrap();
    assert_eq!(outcome.restored_schema_version, 2);
    assert_eq!(schema_version(&db), LATEST_VERSION);
    assert!(
        backups(&db).iter().any(|p| p
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("pre-migration-v2")),
        "restored older schema is backed up before migrating"
    );
    // The original source is never modified.
    assert_eq!(schema_version(&old), 2);
}

/// A read-only open never migrates: an older database is refused with a
/// message that says what to do (not a raw "no such column" from the first
/// query), the file stays byte-identical, and nothing is created next to it.
/// A current database opens as before, `ReadOnlyAnySchema` accepts old ones
/// (doctor, backup inspection) and a newer one is still `SchemaTooNew`.
#[test]
fn read_only_open_of_an_older_fixture_says_how_to_migrate_and_changes_nothing() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/databases");
    let mut fixtures: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "db"))
        .collect();
    fixtures.sort();
    let (mut older, mut current) = (0, 0);
    for fixture in fixtures {
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("state/barnhouse.db");
        std::fs::create_dir_all(db.parent().unwrap()).unwrap();
        std::fs::copy(&fixture, &db).unwrap();
        let from = schema_version(&db);
        let listing = |d: &Path| {
            let mut names: Vec<_> = std::fs::read_dir(d)
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect();
            names.sort();
            names
        };
        let bytes = std::fs::read(&db).unwrap();
        let files = listing(db.parent().unwrap());

        let result = SqliteStore::open(&db, OpenMode::ReadOnly);
        if from < LATEST_VERSION {
            older += 1;
            let err = result.err().unwrap_or_else(|| {
                panic!("{}: an older database opened read-only", fixture.display())
            });
            assert!(
                matches!(
                    err,
                    StoreError::SchemaOutdated { found, needed }
                        if found == from && needed == LATEST_VERSION
                ),
                "{}: {err:?}",
                fixture.display()
            );
            let text = err.to_string();
            assert!(!text.contains('\n'), "{text}");
            assert!(
                text.contains(&format!(
                    "version {from} but this build needs {LATEST_VERSION}"
                )) && text.contains("barnhouse repo list")
                    && text.contains("a backup is written first"),
                "{text}"
            );
            SqliteStore::open(&db, OpenMode::ReadOnlyAnySchema)
                .unwrap_or_else(|e| panic!("{}: {e}", fixture.display()));
        } else {
            current += 1;
            result.unwrap_or_else(|e| panic!("{}: {e}", fixture.display()));
        }
        assert_eq!(std::fs::read(&db).unwrap(), bytes, "{}", fixture.display());
        assert_eq!(
            listing(db.parent().unwrap()),
            files,
            "{}",
            fixture.display()
        );
        assert_eq!(schema_version(&db), from);
        assert!(backups(&db).is_empty(), "read-only must not back up");
    }
    assert!(
        older > 10 && current >= 1,
        "{older} older, {current} current"
    );

    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("newer.db");
    drop(SqliteStore::open(&db, OpenMode::CreateIfMissing).unwrap());
    Connection::open(&db)
        .unwrap()
        .execute(
            "INSERT INTO schema_migrations VALUES (999, 'future', 'c', '2030-01-01T00:00:00.000Z')",
            [],
        )
        .unwrap();
    for mode in [OpenMode::ReadOnly, OpenMode::ReadOnlyAnySchema] {
        assert!(matches!(
            SqliteStore::open(&db, mode).err(),
            Some(StoreError::SchemaTooNew { found: 999, .. })
        ));
    }
}

/// Every committed fixture database (real data from earlier schema versions)
/// must open, migrate to the latest schema with a backup, and keep its data.
#[test]
fn committed_schema_fixtures_migrate_with_data_intact() {
    use barnhouse_domain::ports::IndexStore;

    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/databases");
    let mut fixtures: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "db"))
        .collect();
    fixtures.sort();
    assert!(!fixtures.is_empty(), "no fixtures in {}", dir.display());

    for fixture in fixtures {
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("state/barnhouse.db");
        std::fs::create_dir_all(db.parent().unwrap()).unwrap();
        std::fs::copy(&fixture, &db).unwrap();
        let from = schema_version(&db);

        let store = SqliteStore::open(&db, OpenMode::ExistingOnly)
            .unwrap_or_else(|e| panic!("{}: {e}", fixture.display()));
        assert_eq!(schema_version(&db), LATEST_VERSION);
        assert_eq!(backups(&db).len(), usize::from(from < LATEST_VERSION));

        let health = store.health().unwrap();
        assert!(health.integrity_errors.is_empty());
        assert_eq!(health.foreign_key_violations, 0);

        let ws = store.list_workspaces().unwrap();
        assert_eq!(ws.len(), 1, "{}", fixture.display());
        let repos = store.list_repositories(&ws[0].id).unwrap();
        assert_eq!(repos.len(), 2);
        let backend = RepositoryId::new("backend").unwrap();
        let snap = store
            .current_snapshot(&backend)
            .unwrap()
            .expect("indexed fixture");
        let file = store
            .snapshot_file(&snap.id, "src/index.ts")
            .unwrap()
            .unwrap();
        assert!(
            file.extraction
                .symbols
                .iter()
                .any(|s| s.name == "UserService"),
            "{}: symbols lost",
            fixture.display()
        );
        // Memories (schema v5+) survive with their sources.
        if from >= 5 {
            use barnhouse_domain::ports::MemoryStore;
            let all = store
                .search_memories(
                    &ws[0].id,
                    &barnhouse_domain::memory::MemoryQuery {
                        statuses: barnhouse_domain::memory::MemoryStatus::ALL.to_vec(),
                        limit: 10,
                        ..Default::default()
                    },
                )
                .unwrap();
            assert_eq!(all.len(), 2, "{}", fixture.display());
            assert!(all.iter().any(|m| {
                m.sources
                    .iter()
                    .any(|s| s.symbol.as_deref() == Some("User"))
            }));
        }
        // Context packets (schema v6+) are stored without source snippets.
        if from >= 6 {
            let (n, with_text): (i64, i64) = store
                .conn
                .query_row(
                    "SELECT COUNT(*), SUM(instr(packet_json, 'return undefined') > 0) FROM context_packets",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            assert_eq!((n, with_text), (1, 0), "{}", fixture.display());
        }
        // Tasks, checkpoints and reported file changes (schema v7+).
        if from >= 7 {
            use barnhouse_domain::ports::AgentStore;
            let tasks = store.list_tasks(&ws[0].id, &[], 10).unwrap();
            assert_eq!(tasks.len(), 1, "{}", fixture.display());
            assert_eq!(store.count_checkpoints(&tasks[0].id).unwrap(), 1);
            let changes = store
                .list_file_changes(&barnhouse_domain::ports::FileChangeFilter {
                    task_id: Some(tasks[0].id),
                    limit: 10,
                    ..Default::default()
                })
                .unwrap();
            assert_eq!(changes.len(), 1, "{}", fixture.display());
        }
        // Agent activity (schema v8+).
        if from >= 8 {
            use barnhouse_domain::ports::AgentStore;
            let entries = store
                .list_activity(
                    &ws[0].id,
                    &barnhouse_domain::ports::ActivityFilter {
                        limit: 10,
                        ..Default::default()
                    },
                )
                .unwrap();
            assert!(
                entries
                    .iter()
                    .any(|e| e.entry.target.as_deref() == Some("backend:src/index.ts")),
                "{}",
                fixture.display()
            );
        }
        // Content terms (schema v9+): files indexed by their identifiers.
        if from >= 9 {
            let hits = barnhouse_domain::ports::SearchStore::search_content(
                &store,
                &barnhouse_domain::search::ContentQuery {
                    terms: vec!["userservice".into()],
                    repositories: vec![],
                    limit: 5,
                },
            )
            .unwrap();
            assert_eq!(
                hits.first().map(|h| h.file.path.as_str()),
                Some("src/index.ts"),
                "{}",
                fixture.display()
            );
        }
        // Call sites (schema v10+), including Python.
        if from >= 10 {
            let calls =
                barnhouse_domain::ports::SearchStore::current_calls(&store, &backend).unwrap();
            assert!(
                calls.iter().any(|c| c.path == "report.py"
                    && c.callee == "add"
                    && c.caller.as_deref() == Some("total")),
                "{}: {calls:?}",
                fixture.display()
            );
        }
        // Context given to an agent session (schema v12+).
        if from >= 12 {
            let n: i64 = store
                .conn
                .query_row(
                    "SELECT COUNT(*) FROM context_deliveries WHERE item_key LIKE 'memory:%'",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(n, 1, "{}", fixture.display());
        }
        // The client process of a session (schema v13+).
        if from >= 13 {
            let n: i64 = store
                .conn
                .query_row("SELECT COUNT(*) FROM agent_session_processes", [], |r| {
                    r.get(0)
                })
                .unwrap();
            assert!(n >= 1, "{}", fixture.display());
        }
        // Queued refreshes (schema v11+).
        if from >= 11 {
            let queued = store.queued_refresh(&backend, 10).unwrap();
            assert_eq!(
                queued.iter().map(|(_, p)| p.as_str()).collect::<Vec<_>>(),
                vec!["README.md"],
                "{}",
                fixture.display()
            );
        }
        // Full-text rows exist for current file versions only (0014).
        assert_eq!(
            non_current_search_rows(&store.conn),
            (0, 0),
            "{}",
            fixture.display()
        );
        // Search indexes cover rows that existed before migration 0004.
        let hits = barnhouse_domain::ports::SearchStore::search_symbols(
            &store,
            &barnhouse_domain::search::StoreSearch {
                terms: vec!["UserServ".into()],
                exact: "UserService".into(),
                limit: 10,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(
            hits.first().map(|h| h.name.as_str()),
            Some("UserService"),
            "{}",
            fixture.display()
        );
    }
}

/// Rows of the full-text tables that do not belong to a current file
/// version (or one of its symbols), and the number of current versions
/// without a path row.
fn non_current_search_rows(conn: &Connection) -> (i64, i64) {
    let current = "SELECT sf.file_id FROM snapshot_files sf
         JOIN repositories r ON r.current_membership_id = sf.snapshot_id
                            AND r.status <> 'unregistered'";
    let count = |sql: String| -> i64 { conn.query_row(&sql, [], |r| r.get(0)).unwrap() };
    let stray = count(format!(
        "SELECT (SELECT COUNT(*) FROM file_terms_fts WHERE rowid NOT IN ({current}))
              + (SELECT COUNT(*) FROM paths_search_fts WHERE rowid NOT IN ({current}))
              + (SELECT COUNT(*) FROM search_current WHERE file_id NOT IN ({current}))
              + (SELECT COUNT(*) FROM symbols_search_fts WHERE rowid NOT IN (
                     SELECT id FROM symbols WHERE file_id IN ({current})))"
    ));
    let missing = count(format!(
        "SELECT (SELECT COUNT(*) FROM ({current}))
              - (SELECT COUNT(*) FROM paths_search_fts)
              + (SELECT COUNT(*) FROM symbols WHERE file_id IN ({current}))
              - (SELECT COUNT(*) FROM symbols_search_fts)"
    ));
    (stray, missing)
}

/// Migration 0014 keeps full-text rows only for current file versions: a
/// version kept for a previous snapshot loses its rows, current ones keep
/// theirs, and later snapshots keep the tables in step.
#[test]
fn migration_14_keeps_search_rows_of_current_files_only() {
    use barnhouse_domain::ports::{IndexStore, SearchStore};
    use barnhouse_domain::search::{ContentQuery, StoreSearch};

    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/databases/schema-v13-sample.db");
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("state/barnhouse.db");
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    std::fs::copy(&fixture, &db).unwrap();
    {
        // A file version kept only for backend's previous snapshot, with
        // rows in all three v13 full-text tables (two through triggers).
        let conn = Connection::open(&db).unwrap();
        let previous: String = conn
            .query_row(
                "SELECT s.id FROM index_snapshots s JOIN repositories r ON r.id = s.repository_id
                 WHERE r.id = 'backend' AND s.id <> r.current_snapshot_id",
                [],
                |r| r.get(0),
            )
            .unwrap();
        conn.execute(
            "INSERT INTO files (repository_id, snapshot_id, path, language, content_hash,
                 size_bytes, status, parser_version, last_indexed_at)
             VALUES ('backend', ?1, 'src/stale.ts', 'typescript', 'stale', 1, 'parsed', 'old',
                 '2026-01-01T00:00:00Z')",
            [&previous],
        )
        .unwrap();
        let file = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO snapshot_files (snapshot_id, file_id, size_bytes) VALUES (?1, ?2, 1)",
            params![previous, file],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO symbols (repository_id, file_id, snapshot_id, name, qualified_name, kind,
                 start_line, end_line, content_hash, extraction_method, confidence)
             VALUES ('backend', ?1, ?2, 'StaleWidget', 'StaleWidget', 'class', 1, 2, 'h',
                 'syntactic', 1.0)",
            params![file, previous],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO file_terms_fts (rowid, path, symbols, body)
             VALUES (?1, 'src stale ts', 'stale widget', 'stalewidget')",
            [file],
        )
        .unwrap();
        let stale: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM symbols_fts WHERE symbols_fts MATCH '\"StaleWidget\"'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stale, 1, "the fixture now has a non-current search row");
    }

    let store = SqliteStore::open(&db, OpenMode::ExistingOnly).unwrap();
    assert_eq!(schema_version(&db), LATEST_VERSION);
    assert_eq!(non_current_search_rows(&store.conn), (0, 0));
    let count = |sql: &str| -> i64 { store.conn.query_row(sql, [], |r| r.get(0)).unwrap() };
    assert_eq!(
        count("SELECT COUNT(*) FROM files WHERE path = 'src/stale.ts'"),
        1,
        "the version itself is kept for the previous snapshot"
    );
    assert_eq!(
        count("SELECT COUNT(*) FROM file_terms"),
        0,
        "terms of existing versions cannot be recovered"
    );
    for table in ["symbols_search_fts", "paths_search_fts", "file_terms_fts"] {
        store
            .conn
            .execute(
                &format!("INSERT INTO {table} ({table}) VALUES ('integrity-check')"),
                [],
            )
            .unwrap_or_else(|e| panic!("{table}: {e}"));
    }

    // Search works on the migrated rows and no longer sees the stale version.
    let symbols = |text: &str| {
        store
            .search_symbols(&StoreSearch {
                terms: vec![text.into()],
                exact: text.into(),
                limit: 10,
                ..Default::default()
            })
            .unwrap()
    };
    assert_eq!(
        symbols("UserServ").first().map(|h| h.name.as_str()),
        Some("UserService")
    );
    assert!(symbols("StaleWidget").is_empty());
    let content = |term: &str| {
        store
            .search_content(&ContentQuery {
                terms: vec![term.into()],
                repositories: vec![],
                limit: 5,
            })
            .unwrap()
    };
    assert_eq!(
        content("userservice").first().map(|h| h.file.path.as_str()),
        Some("src/index.ts")
    );
    assert!(content("stalewidget").is_empty());
    assert_eq!(
        count("SELECT COUNT(*) FROM file_terms_fts WHERE file_terms_fts MATCH 'stalewidget'"),
        0
    );
    let files = store
        .search_files(&StoreSearch {
            terms: vec!["index".into()],
            exact: "index".into(),
            limit: 10,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(files.len(), 2, "{files:?}");

    // The next snapshot keeps the tables in step: the first one's versions
    // are pruned and the new file's rows are added.
    let backend = RepositoryId::new("backend").unwrap();
    let mut entries: Vec<barnhouse_domain::SnapshotEntry> = store
        .current_versions(&backend)
        .unwrap()
        .into_iter()
        .map(|b| barnhouse_domain::SnapshotEntry::Reused {
            file_id: b.file_id,
            size_bytes: b.size_bytes,
            mtime_ns: b.mtime_ns,
        })
        .collect();
    entries.push(barnhouse_domain::SnapshotEntry::New(
        barnhouse_domain::IndexedFile {
            path: "src/fresh.ts".into(),
            language: barnhouse_domain::Language::TypeScript,
            content_hash: "fresh".into(),
            size_bytes: 1,
            mtime_ns: None,
            status: barnhouse_domain::FileStatus::Parsed,
            parser_version: "pv".into(),
            error: None,
            extraction: Some(barnhouse_domain::Extraction {
                terms: "freshterm".into(),
                ..Default::default()
            }),
        },
    ));
    let s = barnhouse_domain::NewSnapshot {
        id: barnhouse_shared::Uid::new(),
        job_id: barnhouse_shared::Uid::new(),
        repository_id: backend,
        commit_sha: None,
        branch: None,
        dirty: false,
        parser_version: "pv".into(),
        full_rebuild: false,
        started_at: Timestamp::now(),
    };
    store.begin_snapshot(&s).unwrap();
    store.write_entries(&s, &entries).unwrap();
    store
        .complete_snapshot(
            &s,
            &barnhouse_domain::IndexCounters {
                seen: entries.len() as u64,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(non_current_search_rows(&store.conn), (0, 0));
    assert_eq!(
        content("freshterm").first().map(|h| h.file.path.as_str()),
        Some("src/fresh.ts")
    );
    assert_eq!(
        count("SELECT COUNT(*) FROM files WHERE path = 'src/stale.ts'"),
        0,
        "pruned with the first snapshot"
    );
}
