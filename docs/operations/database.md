# Database operations

- Location: `storage.database` in `config.toml` (default `.barnhouse/state/barnhouse.db`).
- Engine: bundled SQLite, WAL mode (`barnhouse.db-wal` and `-shm` files are normal).

## Migrations

Applied automatically, atomically, by any read-write command. **Before any
pending migration runs on an existing database, Barnhouse writes a backup** to
`.barnhouse/state/backups/pre-migration-v{from}-to-v{to}-<UTC>.db`; if that
backup fails, the migration is refused. Automatic backups are never deleted by
Barnhouse; remove old ones manually when no longer needed. The
`schema_migrations` table records version, name, BLAKE3 checksum and time.
A database created by a newer Barnhouse is refused rather than modified.
`barnhouse doctor` opens the database read-only and reports pending migrations.
Every migration is listed in the [migration plan](../architecture/MIGRATION_PLAN.md#current-schema-version-20).

Upgrading from 0.1.0 (schema 15) applies 0016–0022:

| Migration | Cost | Afterwards |
|---|---|---|
| 0016 prune_indexes | Three indexes | — |
| 0017 unverified_files | One column and a partial index | Every existing file counts as unchecked: queries compare all of them with the working tree (as 0.1.0 did) until `barnhouse index` walks the repository once |
| 0018 snapshot_membership | About 10 ms at 100,000 files; rewrites no file rows | — |
| 0019 lookup_indexes | Two indexes (0.09 s at 300,000 history file rows) | — |
| 0020 delivery_agents | Rebuilds `context_deliveries` (one row per item given to a session; negligible) | Existing deliveries count as the main agent's |
| 0021 hook_query_indexes | An index on `symbol_calls.callee`, and a stored `file_imports.specifier_stem` column with its index (backfilled) | Cold index 15–24% slower, database about 2.3% larger (Phase 40) |
| 0022 restore_symbols_snapshot_index | Recreates `idx_symbols_snapshot` where 0021 dropped it ([ADR 0064](../decisions/0064-foreign-key-child-indexes.md)) | — |

The pre-migration backup usually costs more than the migrations: a
`VACUUM INTO` copy about 2.4% smaller than the database (about 3 s for a 571 MB,
100,000-file database). In all, the upgraded 100,000-file synthetic database is 10.2% larger than 0.1.0's (530.9 MB to 585.0 MB; the 0.2.0 [upgrade test](../performance/results/release-0.2.0/upgrade/SUMMARY.md)); Phase 40's +2.3% is migration 0021 alone. The first `git status` in a freshly copied
workspace can take several seconds while Git refreshes its own index; that
is Git, not the migration ([ADR 0058](../decisions/0058-lookup-indexes-and-first-open.md)).

## Maintenance and retention

`barnhouse db maintain [--dry-run]` removes index data nothing refers to
(old file versions, unused snapshots, removed repositories), optimizes the
full-text indexes and compacts the database (`VACUUM`). It also ends agent
sessions idle for 24 hours. Searches running at the same time retry if
the compaction changes the schema under them
([ADR 0049](../decisions/0049-retry-reads-on-schema-change.md)).

Memories, tasks and activity are always kept (activity has its own limits:
`[activity] retention_days`, default 14, and `max_entries`, default 50,000).
Other records are deleted by age only when `[retention]` sets a limit (1–3650
days each; all unset by default), for example:

```toml
[retention]
packet_days = 90        # context packets
feedback_days = 180     # context feedback
event_days = 90         # audit events
file_change_days = 90   # files reported changed by agent sessions
delivery_days = 30      # what hooks gave each session
session_days = 90       # ended agent sessions
```

Anything tied to an open task or a checkpoint is kept, as are packets with
feedback or a follow-up packet and sessions with remaining file changes or
activity; deleting a session deletes its delivery records. `--dry-run`
only counts. A 0.1.0 binary refuses a config with a `[retention]` section.

## Agent sessions

A session with no hook event for 24 hours is marked ended (reason
`expired`) when another session starts or `db maintain` runs; its next hook
event reactivates it.

## Diagnostics

Set `BARNHOUSE_DIAG_FILE=<path>` (for hooks: in the agent's environment) to
append JSON lines about refreshes that left paths queued and about lock
contention: slow write transactions (`tx_wait`, `tx_hold`), SQLite's busy
timeout (`busy_timeout`, after 5 s) and the per-repository index lock
(`index_lock_wait`, `index_lock_hold`, `index_lock_refused`).
`BARNHOUSE_DIAG_MIN_MS` lowers the 250 ms threshold for the transaction
and index-lock records alike. Nothing is printed; unset, nothing is timed. See the
[CLI reference](../api/cli.md#environment-variables).

## Health checks

`barnhouse doctor` runs `PRAGMA integrity_check`, `PRAGMA foreign_key_check`,
verifies the schema and that the configured workspace is recorded.

## Backup and restore

```sh
barnhouse db backup ~/backups/barnhouse-$(date +%F).db   # consistent, safe while in use
barnhouse db restore ~/backups/barnhouse-2026-11-28.db --yes
```

- Backups use `VACUUM INTO`: a consistent, compacted copy including data still in the WAL.
- Restore validates the source (SQLite integrity, known migrations with matching
  checksums, not newer than this build, same workspace ID), saves the current
  database as `.barnhouse/state/backups/pre-restore-<UTC>.db`, copies the backup
  in with SQLite's online backup API, and applies pending migrations.
- Restore replaces observed state only. Repository registrations live in
  `config.toml`, which restore does not touch; the next `barnhouse repo list`
  or `barnhouse index` reconciles them.
- Rolling back after an upgrade: restore the matching `pre-migration-…` backup
  and use the older Barnhouse binary.

## Troubleshooting

| Symptom | Action |
|---|---|
| `database not found` (exit 6) | The state directory was removed. Move `.barnhouse/config.toml` aside and rerun `barnhouse init --id <id>`. |
| `applied migration ... does not match` | The database was modified or created by an incompatible build; restore from backup. |
| `schema version N is newer` | Upgrade Barnhouse. |
| `another Barnhouse process is modifying ...config.toml` (exit 8) | Wait for the other command; the lock is released automatically when a process exits. |
| `records out of date` in doctor | Run `barnhouse repo list` to re-inspect and reconcile. |
| `repository ... is already being indexed` (busy) | Another `barnhouse index` is running for that repository; the lock is released when it exits. `index` and `db maintain` wait up to 5 s for the lock, which covers edit refreshes from hooks (at most 1.5 s each), so this means a longer run holds it. |
| Index shows `dirty` | Files changed since indexing (`changed_files` in `index status --json`). Any query re-indexes them when `indexing.auto_refresh` is on; otherwise run `barnhouse index refresh <files>` or `barnhouse index`. |
| `index status` shows `queued` paths | Reported edits not yet re-indexed (a refresh ran out of time or another index run held the lock). The next query, `barnhouse index refresh` or `barnhouse index` applies them. |
| `refusing to migrate: backup to … failed` | The pre-migration backup could not be written (disk space, permissions on `.barnhouse/state/backups/`). Fix that and rerun; the database is unchanged. |
| Queries slower than before right after an upgrade | Migration 0017 left every file unchecked: run `barnhouse index` once. |
| First command after copying a workspace takes seconds | Git refreshes its own index after a copy changed file times; the second run is fast. |
| `database is locked` or busy errors under many agents | Rerun with `BARNHOUSE_DIAG_FILE` set (see [Diagnostics](#diagnostics)) to see which command waited and which held the lock. |
| Repository `missing` | The path moved. `barnhouse repo remove <id>` then `barnhouse repo add <new path>`, or fix `path` in config.toml. |
