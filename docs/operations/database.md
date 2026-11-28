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
