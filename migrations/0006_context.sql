-- Barnhouse migration 0006: compiled context packets and retrieval feedback.
-- Additive only. Packets are stored without source snippets (no source-code
-- duplication); explain/expand work from the stored evidence references.

CREATE TABLE context_packets (
    id               TEXT PRIMARY KEY NOT NULL,
    workspace_id     TEXT NOT NULL REFERENCES workspaces (id),
    parent_id        TEXT REFERENCES context_packets (id),
    task_ref         TEXT,
    session_ref      TEXT,
    request_json     TEXT NOT NULL,
    packet_json      TEXT NOT NULL,
    item_count       INTEGER NOT NULL,
    estimated_tokens INTEGER NOT NULL,
    token_budget     INTEGER NOT NULL,
    created_at       TEXT NOT NULL
) STRICT;

CREATE INDEX idx_context_packets_workspace ON context_packets (workspace_id, created_at);
CREATE INDEX idx_context_packets_task ON context_packets (task_ref);

CREATE TABLE context_feedback (
    id         INTEGER PRIMARY KEY,
    packet_id  TEXT NOT NULL REFERENCES context_packets (id),
    item_key   TEXT NOT NULL,
    rating     TEXT NOT NULL CHECK (rating IN ('useful', 'irrelevant', 'missing')),
    note       TEXT,
    actor_kind TEXT NOT NULL CHECK (actor_kind IN ('human', 'agent', 'barnhouse')),
    actor_id   TEXT NOT NULL,
    created_at TEXT NOT NULL
) STRICT;

CREATE INDEX idx_context_feedback_packet ON context_feedback (packet_id);
