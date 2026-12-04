-- Barnhouse migration 0015: commit history per repository, used as
-- evidence of "similar past commits" in retrieval. A repository's history
-- is replaced as a whole whenever it is read again; it counts only while
-- `history_state.head_sha` equals the commit of the current snapshot.
-- The full-text index holds search terms only, never raw commit bodies.

-- When and at which HEAD each repository's history was last read.
CREATE TABLE history_state (
    repository_id TEXT PRIMARY KEY REFERENCES repositories (id),
    head_sha      TEXT NOT NULL,
    commit_count  INTEGER NOT NULL,
    read_ms       INTEGER NOT NULL,
    read_at       TEXT NOT NULL
) STRICT;

CREATE TABLE history_commits (
    id            INTEGER PRIMARY KEY,
    repository_id TEXT NOT NULL REFERENCES repositories (id),
    sha           TEXT NOT NULL,
    committed_at  INTEGER NOT NULL,
    subject       TEXT NOT NULL,
    UNIQUE (repository_id, sha)
) STRICT;

-- Paths a commit touched (repository-relative, `/` separated).
CREATE TABLE history_commit_files (
    commit_id INTEGER NOT NULL REFERENCES history_commits (id) ON DELETE CASCADE,
    path      TEXT NOT NULL,
    PRIMARY KEY (commit_id, path)
) STRICT, WITHOUT ROWID;

-- Search terms of each commit's subject and body; rowid = history_commits.id.
CREATE VIRTUAL TABLE history_fts USING fts5 (
    subject, body,
    content = '', contentless_delete = 1, tokenize = 'porter unicode61'
);

CREATE TRIGGER history_fts_delete AFTER DELETE ON history_commits BEGIN
    DELETE FROM history_fts WHERE rowid = old.id;
END;
