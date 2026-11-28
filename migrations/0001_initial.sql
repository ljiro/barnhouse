-- Barnhouse migration 0001: workspace registry and audit events.
-- Later milestones add tables in new numbered migrations; never edit an
-- applied migration (the runner verifies BLAKE3 checksums).

CREATE TABLE workspaces (
    id          TEXT PRIMARY KEY NOT NULL,
    name        TEXT NOT NULL,
    root_path   TEXT NOT NULL,
    config_json TEXT NOT NULL,
    created_at  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
) STRICT;

CREATE TABLE events (
    id           TEXT PRIMARY KEY NOT NULL,
    workspace_id TEXT NOT NULL REFERENCES workspaces (id),
    -- References tasks(id) once the tasks table exists (M8).
    task_id      TEXT,
    event_type   TEXT NOT NULL,
    payload_json TEXT NOT NULL,
    created_at   TEXT NOT NULL
) STRICT;

CREATE INDEX idx_events_workspace_created ON events (workspace_id, created_at);
