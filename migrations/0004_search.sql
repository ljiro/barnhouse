-- Barnhouse migration 0004: persisted HTTP client calls and lexical search.
-- Additive only. FTS tables use external content (no text duplication) and
-- the trigram tokenizer, so identifiers match by substring regardless of
-- camelCase or snake_case. Triggers keep them in sync; symbols and files are
-- never updated in place (versions are inserted or deleted).

CREATE TABLE file_api_calls (
    id                INTEGER PRIMARY KEY,
    file_id           INTEGER NOT NULL REFERENCES files (id) ON DELETE CASCADE,
    http_method       TEXT NOT NULL,
    pattern           TEXT NOT NULL,
    client            TEXT NOT NULL,
    line              INTEGER NOT NULL,
    extraction_method TEXT NOT NULL,
    confidence        REAL NOT NULL
) STRICT;

CREATE INDEX idx_file_api_calls_file ON file_api_calls (file_id);
CREATE INDEX idx_file_api_calls_pattern ON file_api_calls (pattern);

CREATE VIRTUAL TABLE symbols_fts USING fts5 (
    name, qualified_name, signature,
    content = 'symbols', content_rowid = 'id', tokenize = 'trigram'
);

CREATE TRIGGER symbols_fts_insert AFTER INSERT ON symbols BEGIN
    INSERT INTO symbols_fts (rowid, name, qualified_name, signature)
    VALUES (new.id, new.name, new.qualified_name, new.signature);
END;

CREATE TRIGGER symbols_fts_delete AFTER DELETE ON symbols BEGIN
    INSERT INTO symbols_fts (symbols_fts, rowid, name, qualified_name, signature)
    VALUES ('delete', old.id, old.name, old.qualified_name, old.signature);
END;

CREATE VIRTUAL TABLE files_path_fts USING fts5 (
    path,
    content = 'files', content_rowid = 'id', tokenize = 'trigram'
);

CREATE TRIGGER files_path_fts_insert AFTER INSERT ON files BEGIN
    INSERT INTO files_path_fts (rowid, path) VALUES (new.id, new.path);
END;

CREATE TRIGGER files_path_fts_delete AFTER DELETE ON files BEGIN
    INSERT INTO files_path_fts (files_path_fts, rowid, path) VALUES ('delete', old.id, old.path);
END;

-- Index rows that already exist.
INSERT INTO symbols_fts (symbols_fts) VALUES ('rebuild');
INSERT INTO files_path_fts (files_path_fts) VALUES ('rebuild');
