-- Barnhouse migration 0003: native index storage.
--
-- Files are content-addressed per (repository, path, hash, parser version):
-- an unchanged file keeps its row (and its symbols) across snapshots, and
-- rows written by an interrupted run are reused when indexing resumes.
-- `snapshot_files` defines which file versions belong to a snapshot.
-- Readers use `repositories.current_snapshot_id`, which switches atomically
-- when a snapshot completes.

CREATE TABLE index_snapshots (
    id             TEXT PRIMARY KEY NOT NULL,
    repository_id  TEXT NOT NULL REFERENCES repositories (id),
    commit_sha     TEXT,
    branch         TEXT,
    dirty          INTEGER NOT NULL CHECK (dirty IN (0, 1)),
    status         TEXT NOT NULL
        CHECK (status IN ('running', 'complete', 'failed', 'cancelled', 'interrupted')),
    file_count     INTEGER NOT NULL DEFAULT 0,
    symbol_count   INTEGER NOT NULL DEFAULT 0,
    parser_version TEXT NOT NULL,
    started_at     TEXT NOT NULL,
    completed_at   TEXT,
    error          TEXT
) STRICT;

CREATE INDEX idx_snapshots_repository ON index_snapshots (repository_id, started_at);

CREATE TABLE files (
    id              INTEGER PRIMARY KEY,
    repository_id   TEXT NOT NULL REFERENCES repositories (id),
    -- Snapshot that first produced this file version (provenance).
    snapshot_id     TEXT NOT NULL REFERENCES index_snapshots (id),
    path            TEXT NOT NULL,
    language        TEXT NOT NULL,
    content_hash    TEXT NOT NULL,
    size_bytes      INTEGER NOT NULL,
    status          TEXT NOT NULL,
    parser_version  TEXT NOT NULL,
    error_count     INTEGER NOT NULL DEFAULT 0,
    error           TEXT,
    last_indexed_at TEXT NOT NULL
) STRICT;

CREATE UNIQUE INDEX idx_files_version
    ON files (repository_id, path, content_hash, parser_version);

CREATE TABLE snapshot_files (
    snapshot_id TEXT NOT NULL REFERENCES index_snapshots (id) ON DELETE CASCADE,
    file_id     INTEGER NOT NULL REFERENCES files (id),
    mtime_ns    INTEGER,
    size_bytes  INTEGER NOT NULL,
    PRIMARY KEY (snapshot_id, file_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX idx_snapshot_files_file ON snapshot_files (file_id);

CREATE TABLE symbols (
    id                INTEGER PRIMARY KEY,
    repository_id     TEXT NOT NULL REFERENCES repositories (id),
    file_id           INTEGER NOT NULL REFERENCES files (id) ON DELETE CASCADE,
    snapshot_id       TEXT NOT NULL REFERENCES index_snapshots (id),
    parent_symbol_id  INTEGER REFERENCES symbols (id) ON DELETE CASCADE,
    name              TEXT NOT NULL,
    qualified_name    TEXT NOT NULL,
    kind              TEXT NOT NULL,
    start_line        INTEGER NOT NULL,
    end_line          INTEGER NOT NULL,
    signature         TEXT,
    content_hash      TEXT NOT NULL,
    extraction_method TEXT NOT NULL,
    confidence        REAL NOT NULL,
    metadata_json     TEXT
) STRICT;

CREATE INDEX idx_symbols_file ON symbols (file_id);
CREATE INDEX idx_symbols_parent ON symbols (parent_symbol_id);
CREATE INDEX idx_symbols_name ON symbols (name);
CREATE INDEX idx_symbols_qualified_name ON symbols (qualified_name);

CREATE TABLE file_imports (
    id                INTEGER PRIMARY KEY,
    file_id           INTEGER NOT NULL REFERENCES files (id) ON DELETE CASCADE,
    specifier         TEXT NOT NULL,
    kind              TEXT NOT NULL,
    type_only         INTEGER NOT NULL CHECK (type_only IN (0, 1)),
    bindings_json     TEXT NOT NULL,
    line              INTEGER NOT NULL,
    extraction_method TEXT NOT NULL,
    confidence        REAL NOT NULL
) STRICT;

CREATE INDEX idx_file_imports_file ON file_imports (file_id);
CREATE INDEX idx_file_imports_specifier ON file_imports (specifier);

CREATE TABLE file_exports (
    id                INTEGER PRIMARY KEY,
    file_id           INTEGER NOT NULL REFERENCES files (id) ON DELETE CASCADE,
    name              TEXT NOT NULL,
    local_name        TEXT,
    kind              TEXT NOT NULL,
    source            TEXT,
    line              INTEGER NOT NULL,
    extraction_method TEXT NOT NULL,
    confidence        REAL NOT NULL
) STRICT;

CREATE INDEX idx_file_exports_file ON file_exports (file_id);
CREATE INDEX idx_file_exports_name ON file_exports (name);

CREATE TABLE index_jobs (
    id            TEXT PRIMARY KEY NOT NULL,
    repository_id TEXT NOT NULL REFERENCES repositories (id),
    snapshot_id   TEXT NOT NULL REFERENCES index_snapshots (id),
    status        TEXT NOT NULL,
    full_rebuild  INTEGER NOT NULL CHECK (full_rebuild IN (0, 1)),
    started_at    TEXT NOT NULL,
    finished_at   TEXT,
    files_seen    INTEGER NOT NULL DEFAULT 0,
    files_parsed  INTEGER NOT NULL DEFAULT 0,
    files_reused  INTEGER NOT NULL DEFAULT 0,
    files_deleted INTEGER NOT NULL DEFAULT 0,
    files_skipped INTEGER NOT NULL DEFAULT 0,
    error         TEXT
) STRICT;

CREATE INDEX idx_index_jobs_repository ON index_jobs (repository_id, started_at);

ALTER TABLE repositories ADD COLUMN current_snapshot_id TEXT REFERENCES index_snapshots (id);
