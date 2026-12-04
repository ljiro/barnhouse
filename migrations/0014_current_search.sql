-- Barnhouse migration 0014: full-text rows for current file versions only.
-- FTS5 ranks with statistics over every row of a table (row count, average
-- length, document frequency). File versions kept for the previous snapshot
-- used to keep their rows too, so an incrementally updated index ranked
-- differently from a fresh one. From now on the indexer keeps rows only for
-- file versions in a current snapshot (`search_current`) and re-adds them
-- from `file_terms` when an older version becomes current again.
--
-- The symbol and path indexes become contentless (their text lives in
-- `symbols` and `files`), so rows can be added and removed independently of
-- the base tables. Existing versions get no `file_terms` (body terms cannot
-- be recovered); the parser-version bump re-extracts them on the next index.

-- The terms of each file version, to re-add its `file_terms_fts` row.
CREATE TABLE file_terms (
    file_id INTEGER PRIMARY KEY REFERENCES files (id) ON DELETE CASCADE,
    path    TEXT NOT NULL,
    symbols TEXT NOT NULL,
    body    TEXT NOT NULL
) STRICT;

-- File versions that currently have full-text rows.
CREATE TABLE search_current (
    file_id       INTEGER PRIMARY KEY REFERENCES files (id) ON DELETE CASCADE,
    repository_id TEXT NOT NULL
) STRICT;

CREATE INDEX idx_search_current_repository ON search_current (repository_id);

INSERT INTO search_current (file_id, repository_id)
SELECT DISTINCT f.id, f.repository_id
FROM files f
JOIN snapshot_files sf ON sf.file_id = f.id
JOIN repositories r ON r.current_snapshot_id = sf.snapshot_id AND r.status <> 'unregistered';

-- Content terms: drop rows of versions that are not current.
DELETE FROM file_terms_fts WHERE rowid IN (
    SELECT f.id FROM files f
    WHERE NOT EXISTS (SELECT 1 FROM search_current c WHERE c.file_id = f.id));

-- Symbols and paths: replace the external-content tables.
DROP TRIGGER symbols_fts_insert;
DROP TRIGGER symbols_fts_delete;
DROP TRIGGER files_path_fts_insert;
DROP TRIGGER files_path_fts_delete;
DROP TABLE symbols_fts;
DROP TABLE files_path_fts;

CREATE VIRTUAL TABLE symbols_search_fts USING fts5 (
    name, qualified_name, signature,
    content = '', contentless_delete = 1, tokenize = 'trigram'
);

CREATE VIRTUAL TABLE paths_search_fts USING fts5 (
    path,
    content = '', contentless_delete = 1, tokenize = 'trigram'
);

-- Deleting a row that is not indexed is a no-op.
CREATE TRIGGER symbols_search_fts_delete AFTER DELETE ON symbols BEGIN
    DELETE FROM symbols_search_fts WHERE rowid = old.id;
END;

CREATE TRIGGER paths_search_fts_delete AFTER DELETE ON files BEGIN
    DELETE FROM paths_search_fts WHERE rowid = old.id;
END;

INSERT INTO symbols_search_fts (rowid, name, qualified_name, signature)
SELECT y.id, y.name, y.qualified_name, y.signature
FROM search_current c JOIN symbols y ON y.file_id = c.file_id
ORDER BY y.id;

INSERT INTO paths_search_fts (rowid, path)
SELECT f.id, f.path
FROM search_current c JOIN files f ON f.id = c.file_id
ORDER BY f.id;
