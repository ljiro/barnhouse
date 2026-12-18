//! Versioned, checksummed schema migrations.
//!
//! Migrations are embedded at compile time from the repository-level
//! `migrations/` directory. Each pending migration runs in its own
//! `BEGIN IMMEDIATE` transaction together with its `schema_migrations` row,
//! so a failure leaves the database at the previous version.

use barnhouse_domain::ports::{AppliedMigration, SchemaStatus, StoreError};
use barnhouse_shared::Timestamp;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use crate::store::backend;

#[derive(Debug, Clone, Copy)]
pub struct Migration {
    pub version: u32,
    pub name: &'static str,
    pub sql: &'static str,
}

impl Migration {
    pub fn checksum(&self) -> String {
        blake3::hash(self.sql.as_bytes()).to_hex().to_string()
    }
}

/// All migrations, in ascending version order with no gaps.
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "initial",
        sql: include_str!("../../../migrations/0001_initial.sql"),
    },
    Migration {
        version: 2,
        name: "repositories",
        sql: include_str!("../../../migrations/0002_repositories.sql"),
    },
    Migration {
        version: 3,
        name: "index",
        sql: include_str!("../../../migrations/0003_index.sql"),
    },
    Migration {
        version: 4,
        name: "search",
        sql: include_str!("../../../migrations/0004_search.sql"),
    },
    Migration {
        version: 5,
        name: "memory",
        sql: include_str!("../../../migrations/0005_memory.sql"),
    },
    Migration {
        version: 6,
        name: "context",
        sql: include_str!("../../../migrations/0006_context.sql"),
    },
    Migration {
        version: 7,
        name: "agent_work",
        sql: include_str!("../../../migrations/0007_agent_work.sql"),
    },
    Migration {
        version: 8,
        name: "activity",
        sql: include_str!("../../../migrations/0008_activity.sql"),
    },
    Migration {
        version: 9,
        name: "content_terms",
        sql: include_str!("../../../migrations/0009_content_terms.sql"),
    },
    Migration {
        version: 10,
        name: "calls",
        sql: include_str!("../../../migrations/0010_calls.sql"),
    },
    Migration {
        version: 11,
        name: "refresh_queue",
        sql: include_str!("../../../migrations/0011_refresh_queue.sql"),
    },
    Migration {
        version: 12,
        name: "context_deliveries",
        sql: include_str!("../../../migrations/0012_context_deliveries.sql"),
    },
    Migration {
        version: 13,
        name: "session_processes",
        sql: include_str!("../../../migrations/0013_session_processes.sql"),
    },
    Migration {
        version: 14,
        name: "current_search",
        sql: include_str!("../../../migrations/0014_current_search.sql"),
    },
    Migration {
        version: 15,
        name: "commit_history",
        sql: include_str!("../../../migrations/0015_commit_history.sql"),
    },
    Migration {
        version: 16,
        name: "prune_indexes",
        sql: include_str!("../../../migrations/0016_prune_indexes.sql"),
    },
    Migration {
        version: 17,
        name: "unverified_files",
        sql: include_str!("../../../migrations/0017_unverified_files.sql"),
    },
    Migration {
        version: 18,
        name: "snapshot_membership",
        sql: include_str!("../../../migrations/0018_snapshot_membership.sql"),
    },
    Migration {
        version: 19,
        name: "lookup_indexes",
        sql: include_str!("../../../migrations/0019_lookup_indexes.sql"),
    },
    Migration {
        version: 20,
        name: "delivery_agents",
        sql: include_str!("../../../migrations/0020_delivery_agents.sql"),
    },
    Migration {
        version: 21,
        name: "hook_query_indexes",
        sql: include_str!("../../../migrations/0021_hook_query_indexes.sql"),
    },
    Migration {
        version: 22,
        name: "restore_symbols_snapshot_index",
        sql: include_str!("../../../migrations/0022_restore_symbols_snapshot_index.sql"),
    },
];

pub const LATEST_VERSION: u32 = MIGRATIONS[MIGRATIONS.len() - 1].version;

const BOOTSTRAP: &str = "CREATE TABLE IF NOT EXISTS schema_migrations (
    version    INTEGER PRIMARY KEY NOT NULL,
    name       TEXT NOT NULL,
    checksum   TEXT NOT NULL,
    applied_at TEXT NOT NULL
) STRICT;";

struct AppliedRow {
    version: u32,
    name: String,
    checksum: String,
    applied_at: String,
}

fn has_migrations_table(conn: &Connection) -> Result<bool, StoreError> {
    conn.query_row(
        "SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'schema_migrations'",
        [],
        |_| Ok(()),
    )
    .optional()
    .map(|r| r.is_some())
    .map_err(backend)
}

fn applied_rows(conn: &Connection) -> Result<Vec<AppliedRow>, StoreError> {
    if !has_migrations_table(conn)? {
        return Ok(Vec::new());
    }
    let mut stmt = conn
        .prepare(
            "SELECT version, name, checksum, applied_at FROM schema_migrations ORDER BY version",
        )
        .map_err(backend)?;
    let rows = stmt
        .query_map([], |r| {
            Ok(AppliedRow {
                version: r.get(0)?,
                name: r.get(1)?,
                checksum: r.get(2)?,
                applied_at: r.get(3)?,
            })
        })
        .map_err(backend)?;
    rows.collect::<Result<Vec<_>, _>>().map_err(backend)
}

/// Verify that every applied migration is known and unmodified.
fn verify(rows: &[AppliedRow]) -> Result<(), StoreError> {
    for row in rows {
        if row.version > LATEST_VERSION {
            return Err(StoreError::SchemaTooNew {
                found: row.version,
                supported: LATEST_VERSION,
            });
        }
        let known = MIGRATIONS.iter().find(|m| m.version == row.version);
        match known {
            Some(m) if m.checksum() == row.checksum => {}
            _ => {
                return Err(StoreError::MigrationMismatch {
                    version: row.version,
                    name: row.name.clone(),
                });
            }
        }
    }
    Ok(())
}

/// Read the schema status without modifying the database.
pub(crate) fn status(conn: &Connection) -> Result<SchemaStatus, StoreError> {
    let rows = applied_rows(conn)?;
    verify(&rows)?;
    Ok(SchemaStatus {
        current_version: rows.last().map_or(0, |r| r.version),
        latest_version: LATEST_VERSION,
        applied: rows
            .into_iter()
            .map(|r| AppliedMigration {
                version: r.version,
                name: r.name,
                applied_at: r.applied_at,
            })
            .collect(),
    })
}

/// Apply all pending migrations. Returns the versions applied.
///
/// A current schema is only read: every read-write open comes through here,
/// and taking the write lock would make it queue behind all writers.
pub(crate) fn migrate(conn: &mut Connection) -> Result<Vec<u32>, StoreError> {
    if status(conn)?.applied.len() == MIGRATIONS.len() {
        return Ok(Vec::new());
    }
    conn.execute_batch(BOOTSTRAP).map_err(backend)?;
    let mut applied_now = Vec::new();
    for migration in MIGRATIONS {
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(backend)?;
        // Re-read inside the write lock so concurrent processes never apply
        // the same migration twice.
        let rows = applied_rows(&tx)?;
        verify(&rows)?;
        if rows.iter().any(|r| r.version == migration.version) {
            continue;
        }
        tracing::info!(
            version = migration.version,
            name = migration.name,
            "applying migration"
        );
        tx.execute_batch(migration.sql).map_err(backend)?;
        tx.execute(
            "INSERT INTO schema_migrations (version, name, checksum, applied_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                migration.version,
                migration.name,
                migration.checksum(),
                Timestamp::now().to_rfc3339()
            ],
        )
        .map_err(backend)?;
        tx.pragma_update(None, "user_version", migration.version)
            .map_err(backend)?;
        tx.commit().map_err(backend)?;
        applied_now.push(migration.version);
    }
    Ok(applied_now)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_are_contiguous_and_ordered() {
        for (i, m) in MIGRATIONS.iter().enumerate() {
            assert_eq!(
                m.version as usize,
                i + 1,
                "migration {} out of order",
                m.name
            );
            assert!(!m.sql.trim().is_empty());
        }
    }

    #[test]
    fn migration_21_backfills_the_stem_the_indexer_stores() {
        let specifiers = [
            "./a",
            "./a.js",
            "./a/",
            "./a//",
            "../a/b.service.js",
            "./a/b.d.ts",
            "../../x/y",
            ".",
            "..",
            "./",
            "../",
            "../..",
            "./a/..",
            "./a/.",
            "./a/./",
            "./a.",
            "./a..",
            "./.hidden",
            "./.hidden.ts",
            "./v1.2/index",
            "./dir.d/",
            "./Üml.ts",
            ".a",
            "..a",
            "/abs/a",
            "pkg",
            "pkg/sub.js",
            "@scope/pkg",
            "~/x",
            "-a",
            ".-",
            "./-",
        ];
        let conn = Connection::open_in_memory().unwrap();
        // Rows without their files: only the stem is under test.
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        for m in &MIGRATIONS[..20] {
            conn.execute_batch(m.sql).unwrap();
        }
        for (i, spec) in specifiers.iter().enumerate() {
            conn.execute(
                "INSERT INTO file_imports (file_id, specifier, kind, type_only, bindings_json,
                     line, extraction_method, confidence)
                 VALUES (?1, ?2, 'import', 0, '[]', 1, 'syntactic', 1.0)",
                params![i as i64, spec],
            )
            .unwrap();
        }
        conn.execute_batch(MIGRATIONS[20].sql).unwrap();
        for spec in specifiers {
            let got: Option<String> = conn
                .query_row(
                    "SELECT specifier_stem FROM file_imports WHERE specifier = ?1",
                    [spec],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(
                got.as_deref(),
                crate::index_store::specifier_stem(spec),
                "{spec}"
            );
        }
    }

    /// Foreign keys whose child column has no index, and why that is fine.
    /// Deleting a parent row scans the child table once per deleted row
    /// unless the child column is indexed (ADR 0064).
    const UNINDEXED_FOREIGN_KEYS: &[(&str, &str)] = &[
        (
            "repositories.current_snapshot_id",
            "one row per repository; scanning it per pruned snapshot is trivial",
        ),
        (
            "symbols.repository_id",
            "repositories rows are never deleted by any code path",
        ),
        (
            "index_jobs.snapshot_id",
            "one row per index run (small); pruning filters it with an explicit DELETE (SCAN index_jobs). Measured in 41g (prune_history_cost_by_index_jobs_rows, release, median): 0.073 ms at 10 rows, 0.126 ms at 1,000, 0.60 ms at 10,000 (an index gives 0.07 ms); under the 1 ms rule at 1,000 rows, so no index. Revisit if index_jobs routinely exceeds ~15,000 rows",
        ),
        (
            "memories.superseded_by_id",
            "memories are never deleted, only superseded",
        ),
        (
            "memories.base_version_id",
            "memories are never deleted, only superseded",
        ),
        (
            "context_packets.parent_id",
            "retention deletes packets in a cold maintenance path, not during refresh or prune",
        ),
        ("task_focus.task_id", "tasks are never deleted"),
        (
            "checkpoints.session_id",
            "retention deletes sessions in a cold maintenance path; checkpoints are few",
        ),
        ("activity.task_id", "tasks are never deleted"),
    ];

    #[test]
    fn every_foreign_key_child_column_is_indexed() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        let tables: Vec<String> = conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
            )
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let mut missing = Vec::new();
        for table in &tables {
            // (id, seq, parent table, from column)
            let fks: Vec<(i64, i64, String, String)> = conn
                .prepare(&format!("PRAGMA foreign_key_list(\"{table}\")"))
                .unwrap()
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            let indexes: Vec<String> = conn
                .prepare(&format!("PRAGMA index_list(\"{table}\")"))
                .unwrap()
                .query_map([], |r| r.get(1))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            let mut firsts: Vec<String> = Vec::new();
            for index in &indexes {
                let first: Option<String> = conn
                    .query_row(
                        &format!("SELECT name FROM pragma_index_info('{index}') WHERE seqno = 0"),
                        [],
                        |r| r.get(0),
                    )
                    .unwrap();
                firsts.extend(first);
            }
            // A table's rowid primary key (INTEGER PRIMARY KEY) is not listed
            // as an index; its first primary-key column counts as indexed.
            let pk_first: Option<String> = conn
                .query_row(
                    &format!("SELECT name FROM pragma_table_info('{table}') WHERE pk = 1"),
                    [],
                    |r| r.get(0),
                )
                .ok();
            // Composite foreign keys: the first column must lead an index.
            for (id, seq, parent, from) in &fks {
                if *seq != 0 {
                    continue;
                }
                let indexed = firsts.contains(from) || pk_first.as_deref() == Some(from.as_str());
                let allowed = UNINDEXED_FOREIGN_KEYS
                    .iter()
                    .any(|(k, _)| *k == format!("{table}.{from}"));
                if !indexed && !allowed {
                    missing.push(format!("{table}.{from} -> {parent} (fk {id})"));
                }
            }
        }
        assert!(
            missing.is_empty(),
            "foreign key child columns without an index (add one, or list the key in UNINDEXED_FOREIGN_KEYS with the reason): {missing:#?}"
        );
    }

    #[test]
    fn migrate_is_idempotent() {
        let mut conn = Connection::open_in_memory().unwrap();
        assert_eq!(
            migrate(&mut conn).unwrap(),
            vec![
                1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22
            ]
        );
        assert!(migrate(&mut conn).unwrap().is_empty());
        let s = status(&conn).unwrap();
        assert_eq!(s.current_version, LATEST_VERSION);
        assert_eq!(s.applied.len(), MIGRATIONS.len());
        let uv: u32 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(uv, LATEST_VERSION);
    }

    #[test]
    fn upgrades_from_older_schema_version() {
        // A database created by a build that only knew migration 1.
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(BOOTSTRAP).unwrap();
        let m1 = &MIGRATIONS[0];
        conn.execute_batch(m1.sql).unwrap();
        conn.execute(
            "INSERT INTO schema_migrations VALUES (1, ?1, ?2, '2026-01-01T00:00:00.000Z')",
            params![m1.name, m1.checksum()],
        )
        .unwrap();
        assert_eq!(status(&conn).unwrap().current_version, 1);
        let applied = migrate(&mut conn).unwrap();
        assert_eq!(applied, (2..=LATEST_VERSION).collect::<Vec<_>>());
        assert_eq!(status(&conn).unwrap().current_version, LATEST_VERSION);
    }

    #[test]
    fn detects_modified_migration() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        conn.execute(
            "UPDATE schema_migrations SET checksum = 'x' WHERE version = 1",
            [],
        )
        .unwrap();
        assert!(matches!(
            migrate(&mut conn).unwrap_err(),
            StoreError::MigrationMismatch { version: 1, .. }
        ));
        assert!(matches!(
            status(&conn).unwrap_err(),
            StoreError::MigrationMismatch { .. }
        ));
    }

    #[test]
    fn rejects_newer_schema() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn).unwrap();
        conn.execute(
            "INSERT INTO schema_migrations VALUES (999, 'future', 'c', '2030-01-01T00:00:00.000Z')",
            [],
        )
        .unwrap();
        assert!(matches!(
            migrate(&mut conn).unwrap_err(),
            StoreError::SchemaTooNew { found: 999, .. }
        ));
    }

    #[test]
    fn failed_migration_rolls_back() {
        // Simulate a conflicting object so migration 1 fails midway.
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE events (x INTEGER);")
            .unwrap();
        assert!(migrate(&mut conn).is_err());
        let s = status(&conn).unwrap();
        assert_eq!(s.current_version, 0);
        assert!(s.applied.is_empty());
        let workspaces_exists: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM sqlite_schema WHERE name = 'workspaces'",
                [],
                |r| r.get(0),
            )
            .optional()
            .unwrap();
        assert!(
            workspaces_exists.is_none(),
            "partial migration was not rolled back"
        );
    }
}
