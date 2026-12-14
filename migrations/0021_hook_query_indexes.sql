-- Barnhouse migration 0021: indexes for the queries the after-edit hook runs.
-- Additive only.
--
-- `symbol_calls` was indexed by file and by caller only, so looking up the
-- calls of a name (`current_calls_named`, every TypeScript/JavaScript
-- after-edit hook) scanned every call site of every repository.

CREATE INDEX idx_symbol_calls_callee ON symbol_calls (callee);

-- `idx_symbols_snapshot` (0016) served only the "no symbols left" checks when
-- pruning snapshots. Symbols are inserted only with their file's snapshot and
-- are deleted with the file (ON DELETE CASCADE), so "no files" implies "no
-- symbols". Dropping it frees about 5% of a large database.

DROP INDEX idx_symbols_snapshot;
