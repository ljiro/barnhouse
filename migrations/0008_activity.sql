-- Barnhouse migration 0008: agent activity timeline. Additive only.
-- Labels, paths, counts and ids only: no file contents, prompts,
-- transcripts, search patterns or command text. Entries are pruned after
-- 14 days and beyond 50,000 per workspace.

CREATE TABLE activity (
    id           INTEGER PRIMARY KEY,
    workspace_id TEXT NOT NULL REFERENCES workspaces (id),
    occurred_at  TEXT NOT NULL,
    source       TEXT NOT NULL CHECK (source IN ('mcp', 'hook')),
    kind         TEXT NOT NULL CHECK (kind IN ('session_started', 'session_ended',
                     'context_injected', 'tool_call', 'file_read', 'file_edit', 'tool_used')),
    actor        TEXT NOT NULL,
    session_id   TEXT REFERENCES agent_sessions (id),
    task_id      TEXT REFERENCES tasks (id),
    tool         TEXT,
    target       TEXT,
    summary      TEXT,
    result_count INTEGER,
    packet_id    TEXT,
    duration_ms  INTEGER,
    is_error     INTEGER NOT NULL DEFAULT 0 CHECK (is_error IN (0, 1))
) STRICT;

CREATE INDEX idx_activity_workspace ON activity (workspace_id, id);
CREATE INDEX idx_activity_time ON activity (occurred_at);
CREATE INDEX idx_activity_session ON activity (session_id);
