-- Barnhouse migration 0016: indexes for foreign keys followed when pruning.
-- Additive only. Without them, deleting a symbol scanned every call site
-- (the `caller_symbol_id` cascade), and pruning old snapshots scanned
-- `files` and `symbols` once per snapshot.

CREATE INDEX idx_files_snapshot ON files (snapshot_id);
CREATE INDEX idx_symbols_snapshot ON symbols (snapshot_id);
CREATE INDEX idx_symbol_calls_caller ON symbol_calls (caller_symbol_id);
