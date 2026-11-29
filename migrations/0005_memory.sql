-- Barnhouse migration 0005: engineering memory.
-- Additive only. Each row is one immutable version; `lineage_id` groups the
-- versions of one memory. Content fields cannot be updated (trigger), at most
-- one version per lineage is approved (partial unique index), and versions
-- are never deleted (rejected/superseded instead).

CREATE TABLE memories (
    id                    TEXT PRIMARY KEY NOT NULL,
    lineage_id            TEXT NOT NULL,
    version               INTEGER NOT NULL CHECK (version >= 1),
    workspace_id          TEXT NOT NULL REFERENCES workspaces (id),
    scope                 TEXT NOT NULL
        CHECK (scope IN ('workspace', 'repository', 'package', 'task', 'session')),
    repository_id         TEXT REFERENCES repositories (id),
    package_path          TEXT,
    scope_ref             TEXT,
    memory_type           TEXT NOT NULL CHECK (memory_type IN (
        'architecture_decision', 'technical_constraint', 'repository_convention',
        'package_convention', 'api_contract', 'implementation_learning', 'known_bug',
        'task_outcome', 'operational_knowledge')),
    category              TEXT NOT NULL CHECK (category IN ('observed', 'derived', 'learned')),
    title                 TEXT NOT NULL,
    content               TEXT NOT NULL,
    confidence            REAL CHECK (confidence IS NULL OR (confidence >= 0 AND confidence <= 1)),
    status                TEXT NOT NULL
        CHECK (status IN ('proposed', 'approved', 'rejected', 'superseded')),
    verification          TEXT NOT NULL CHECK (verification IN ('unverified', 'verified', 'stale')),
    verified_at           TEXT,
    base_version_id       TEXT REFERENCES memories (id),
    supersedes_lineage_id TEXT,
    superseded_by_id      TEXT REFERENCES memories (id),
    author_kind           TEXT NOT NULL CHECK (author_kind IN ('human', 'agent', 'barnhouse')),
    author_id             TEXT NOT NULL,
    author_session        TEXT,
    decided_by_kind       TEXT,
    decided_by_id         TEXT,
    decided_at            TEXT,
    decision_reason       TEXT,
    created_at            TEXT NOT NULL,
    updated_at            TEXT NOT NULL,
    UNIQUE (lineage_id, version)
) STRICT;

CREATE UNIQUE INDEX idx_memories_one_approved ON memories (lineage_id) WHERE status = 'approved';
CREATE INDEX idx_memories_workspace_status ON memories (workspace_id, status);
CREATE INDEX idx_memories_repository ON memories (repository_id);
CREATE INDEX idx_memories_type ON memories (memory_type);

CREATE TRIGGER memories_immutable BEFORE UPDATE OF
    lineage_id, version, workspace_id, scope, repository_id, package_path, scope_ref,
    memory_type, category, title, content, confidence, base_version_id,
    supersedes_lineage_id, author_kind, author_id, author_session, created_at
ON memories BEGIN
    SELECT RAISE(ABORT, 'memory versions are immutable; propose a new version');
END;

CREATE TRIGGER memories_no_delete BEFORE DELETE ON memories BEGIN
    SELECT RAISE(ABORT, 'memory versions are never deleted; reject or supersede them');
END;

CREATE TABLE memory_sources (
    id            INTEGER PRIMARY KEY,
    memory_id     TEXT NOT NULL REFERENCES memories (id),
    position      INTEGER NOT NULL,
    kind          TEXT NOT NULL
        CHECK (kind IN ('file', 'symbol', 'commit', 'url', 'memory', 'note')),
    repository_id TEXT,
    path          TEXT,
    symbol        TEXT,
    start_line    INTEGER,
    end_line      INTEGER,
    content_hash  TEXT,
    commit_sha    TEXT,
    uri           TEXT,
    note          TEXT,
    UNIQUE (memory_id, position)
) STRICT;

CREATE INDEX idx_memory_sources_memory ON memory_sources (memory_id);
CREATE INDEX idx_memory_sources_location ON memory_sources (repository_id, path);

CREATE VIRTUAL TABLE memories_fts USING fts5 (
    title, content,
    content = 'memories', content_rowid = 'rowid', tokenize = 'porter unicode61'
);

CREATE TRIGGER memories_fts_insert AFTER INSERT ON memories BEGIN
    INSERT INTO memories_fts (rowid, title, content) VALUES (new.rowid, new.title, new.content);
END;
