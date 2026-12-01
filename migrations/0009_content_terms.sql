-- Barnhouse migration 0009: content search terms. Additive only.
-- A contentless FTS5 index (no text is stored, only terms and positions) over
-- each indexed file version: path segments, symbol names, and identifier
-- parts and comment words of the source (never string literals). Rows are
-- added by the indexer and removed with their file row. Existing files get
-- terms on the next index run (parser version bump).

CREATE VIRTUAL TABLE file_terms_fts USING fts5 (
    path, symbols, body,
    content = '', contentless_delete = 1, tokenize = 'porter unicode61'
);

CREATE TRIGGER file_terms_fts_delete AFTER DELETE ON files BEGIN
    DELETE FROM file_terms_fts WHERE rowid = old.id;
END;
