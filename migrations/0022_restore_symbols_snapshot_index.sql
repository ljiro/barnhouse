-- Barnhouse migration 0022: restore `idx_symbols_snapshot`. Additive only.
--
-- Migration 0021 dropped this index on the premise that it only served two
-- "no symbols left" checks. That was wrong: `symbols.snapshot_id` is a foreign
-- key (`REFERENCES index_snapshots (id)`), and SQLite looks up the child rows
-- by `snapshot_id` on every `DELETE FROM index_snapshots` (snapshot pruning
-- and maintenance). Without the index each deleted snapshot scans the whole
-- `symbols` table (about 600,000 rows at 100,000 files). A foreign key's child
-- column needs an index whenever its parent row is deleted; the schema test in
-- `migrations.rs` now checks every foreign key (ADR 0064).

CREATE INDEX IF NOT EXISTS idx_symbols_snapshot ON symbols (snapshot_id);
