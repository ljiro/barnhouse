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

-- `specifier_stem`: for a relative specifier (`.` <= specifier < `/`), the
-- last path segment up to its first dot (`./a/b.service.js` -> `b`; a
-- trailing `/` is ignored), or `.` when the specifier ends in a dot (`.`,
-- `..`, `../..`: the directory comes from the importer, not the specifier).
-- NULL for other specifiers. The after-edit hook looks up the imports that
-- can mean one file by this stem instead of scanning every relative import.
-- SQLite cannot index "the last segment" as an expression, so the column is
-- stored: `insert_extraction` fills it with the same rule.

ALTER TABLE file_imports ADD COLUMN specifier_stem TEXT;

UPDATE file_imports SET specifier_stem = (
    WITH RECURSIVE seg (rest) AS (
        SELECT rtrim(file_imports.specifier, '/')
        UNION ALL
        SELECT substr(rest, instr(rest, '/') + 1) FROM seg WHERE instr(rest, '/') > 0
    )
    SELECT CASE
        WHEN rtrim(file_imports.specifier, '/') LIKE '%.' THEN '.'
        ELSE substr(rest, 1, instr(rest || '.', '.') - 1)
    END
    FROM seg WHERE instr(rest, '/') = 0
)
WHERE specifier >= '.' AND specifier < '/';

CREATE INDEX idx_file_imports_stem ON file_imports (specifier_stem)
    WHERE specifier_stem IS NOT NULL;
