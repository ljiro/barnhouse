-- Barnhouse migration 0002: repository records (observed operational state).
-- Registrations themselves live in config.toml; rows are never deleted so
-- later snapshot/index tables can keep referencing them.

CREATE TABLE repositories (
    id                TEXT PRIMARY KEY NOT NULL,
    workspace_id      TEXT NOT NULL REFERENCES workspaces (id),
    name              TEXT NOT NULL,
    path              TEXT NOT NULL,
    remote_url        TEXT,
    default_branch    TEXT,
    current_branch    TEXT,
    head_commit       TEXT,
    indexed_commit    TEXT,
    status            TEXT NOT NULL
        CHECK (status IN ('active', 'missing', 'not_git', 'unregistered')),
    created_at        TEXT NOT NULL,
    updated_at        TEXT NOT NULL,
    last_inspected_at TEXT
) STRICT;

CREATE INDEX idx_repositories_workspace_status ON repositories (workspace_id, status);

-- At most one registered repository per path.
CREATE UNIQUE INDEX idx_repositories_registered_path
    ON repositories (workspace_id, path)
    WHERE status <> 'unregistered';
