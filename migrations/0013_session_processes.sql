-- Barnhouse migration 0013: agent session processes. Additive only.
-- Process ids of the agent client that ran a session's hooks (the hook's
-- parent, and its parent), recorded when the session starts. An MCP server
-- started by the same client looks itself up by its own parent process id
-- to attribute tool calls to the session. Process ids only; nothing else
-- about the process is stored.

CREATE TABLE agent_session_processes (
    session_id TEXT NOT NULL REFERENCES agent_sessions (id) ON DELETE CASCADE,
    pid        INTEGER NOT NULL CHECK (pid > 1),
    seen_at    TEXT NOT NULL,
    PRIMARY KEY (session_id, pid)
) STRICT, WITHOUT ROWID;

CREATE INDEX idx_agent_session_processes_pid ON agent_session_processes (pid, seen_at);
