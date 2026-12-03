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
| Repository `missing` | The path moved. `barnhouse repo remove <id>` then `barnhouse repo add <new path>`, or fix `path` in config.toml. |
