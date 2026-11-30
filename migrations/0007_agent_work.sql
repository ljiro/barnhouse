-- Barnhouse migration 0007: tasks, checkpoints, agent sessions and reported
-- file changes. Additive only: new tables, no change to existing ones.
-- No transcripts, prompts, file contents or credentials are stored.

CREATE TABLE tasks (
    id               TEXT PRIMARY KEY NOT NULL,
    workspace_id     TEXT NOT NULL REFERENCES workspaces (id),
    title            TEXT NOT NULL,
    description      TEXT,
    status           TEXT NOT NULL
        CHECK (status IN ('open', 'in_progress', 'blocked', 'done', 'cancelled')),
    outcome          TEXT,
    created_by_kind  TEXT NOT NULL CHECK (created_by_kind IN ('human', 'agent', 'barnhouse')),
    created_by_id    TEXT NOT NULL,
    created_at       TEXT NOT NULL,
    updated_at       TEXT NOT NULL,
    completed_at     TEXT
) STRICT;

CREATE INDEX idx_tasks_workspace_status ON tasks (workspace_id, status, updated_at);

-- Repository ids are workspace registrations (config.toml); no FK so that
-- unregistering a repository never rewrites task history.
CREATE TABLE task_repositories (
    task_id       TEXT NOT NULL REFERENCES tasks (id),
    repository_id TEXT NOT NULL,
    PRIMARY KEY (task_id, repository_id)
) STRICT;

-- The task new agent work is attributed to (at most one per workspace).
CREATE TABLE task_focus (
    workspace_id TEXT PRIMARY KEY NOT NULL REFERENCES workspaces (id),
    task_id      TEXT NOT NULL REFERENCES tasks (id),
    focused_at   TEXT NOT NULL
) STRICT;

CREATE TABLE agent_sessions (
    id             TEXT PRIMARY KEY NOT NULL,
    workspace_id   TEXT NOT NULL REFERENCES workspaces (id),
    client_kind    TEXT NOT NULL,
    client_version TEXT,
    external_id    TEXT NOT NULL,
    task_id        TEXT REFERENCES tasks (id),
    status         TEXT NOT NULL CHECK (status IN ('active', 'ended')),
    start_source   TEXT,
    end_reason     TEXT,
    started_at     TEXT NOT NULL,
    last_seen_at   TEXT NOT NULL,
    ended_at       TEXT,
    UNIQUE (workspace_id, client_kind, external_id)
) STRICT;

CREATE INDEX idx_agent_sessions_task ON agent_sessions (task_id);
CREATE INDEX idx_agent_sessions_seen ON agent_sessions (workspace_id, last_seen_at);

CREATE TABLE checkpoints (
    id               TEXT PRIMARY KEY NOT NULL,
    task_id          TEXT NOT NULL REFERENCES tasks (id),
    session_id       TEXT REFERENCES agent_sessions (id),
    summary          TEXT NOT NULL,
    next_steps_json  TEXT NOT NULL,
    repositories_json TEXT NOT NULL,
    created_by_kind  TEXT NOT NULL CHECK (created_by_kind IN ('human', 'agent', 'barnhouse')),
    created_by_id    TEXT NOT NULL,
    created_at       TEXT NOT NULL
) STRICT;

CREATE INDEX idx_checkpoints_task ON checkpoints (task_id, created_at);

-- Aggregated per session and file: paths and counts only.
CREATE TABLE file_changes (
    id            INTEGER PRIMARY KEY,
    session_id    TEXT NOT NULL REFERENCES agent_sessions (id),
    task_id       TEXT REFERENCES tasks (id),
    repository_id TEXT NOT NULL,
    path          TEXT NOT NULL,
    tool          TEXT,
    change_count  INTEGER NOT NULL,
    first_at      TEXT NOT NULL,
    last_at       TEXT NOT NULL,
    UNIQUE (session_id, task_id, repository_id, path)
) STRICT;

CREATE INDEX idx_file_changes_task ON file_changes (task_id, last_at);
