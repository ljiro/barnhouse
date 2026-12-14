-- Barnhouse migration 0021: indexes for the queries the after-edit hook runs.
-- Additive only.
--
-- `symbol_calls` was indexed by file and by caller only, so looking up the
-- calls of a name (`current_calls_named`, every TypeScript/JavaScript
-- after-edit hook) scanned every call site of every repository.

CREATE INDEX idx_symbol_calls_callee ON symbol_calls (callee);
