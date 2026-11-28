# Database operations

- Location: `storage.database` in `config.toml` (default `.barnhouse/state/barnhouse.db`).
- Engine: bundled SQLite, WAL mode (`barnhouse.db-wal` and `-shm` files are normal).

## Migrations

Applied automatically, atomically, by any read-write command. The
`schema_migrations` table records version, name, BLAKE3 checksum and time.
A database created by a newer Barnhouse is refused rather than modified.
`barnhouse doctor` opens the database read-only and reports pending migrations.

## Health checks

`barnhouse doctor` runs `PRAGMA integrity_check`, `PRAGMA foreign_key_check`,
verifies the schema and that the configured workspace is recorded.

## Backup and restore

`barnhouse db backup` is planned (M12). Until then, stop all Barnhouse
processes and copy `barnhouse.db` **together with** any `-wal`/`-shm` files, or
use `sqlite3 barnhouse.db ".backup backup.db"`.

## Troubleshooting

| Symptom | Action |
|---|---|
| `database not found` (exit 6) | The state directory was removed. Move `.barnhouse/config.toml` aside and rerun `barnhouse init --id <id>`. |
| `applied migration ... does not match` | The database was modified or created by an incompatible build; restore from backup. |
| `schema version N is newer` | Upgrade Barnhouse. |
| `another Barnhouse process is modifying ...config.toml` (exit 8) | Wait for the other command; the lock is released automatically when a process exits. |
| `records out of date` in doctor | Run `barnhouse repo list` to re-inspect and reconcile. |
| `repository ... is already being indexed` (busy) | Another `barnhouse index` is running for that repository; the lock is released when it exits. |
| Index shows `dirty` | Uncommitted changes exist; re-run `barnhouse index` after committing, or accept that the index reflects the working tree at index time. |
| Repository `missing` | The path moved. `barnhouse repo remove <id>` then `barnhouse repo add <new path>`, or fix `path` in config.toml. |
