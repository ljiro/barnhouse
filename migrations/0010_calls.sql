-- Barnhouse migration 0010: call sites. Additive only.
-- One row per syntactic call site of an indexed file version, attributed to
-- the innermost enclosing symbol. Resolution to the called symbol happens at
-- query time (same file, imported names, self/this methods, then a unique
-- name in the repository). Existing files get call sites on the next index
-- run (parser version bump).

CREATE TABLE symbol_calls (
    id               INTEGER PRIMARY KEY,
    file_id          INTEGER NOT NULL REFERENCES files (id) ON DELETE CASCADE,
    caller_symbol_id INTEGER REFERENCES symbols (id) ON DELETE CASCADE,
    callee           TEXT NOT NULL,
    receiver         TEXT,
    line             INTEGER NOT NULL
) STRICT;

CREATE INDEX idx_symbol_calls_file ON symbol_calls (file_id);
