-- Barnhouse migration 0011: refresh queue. Additive only.
-- Repository paths reported changed (by agent hooks or freshness checks) and
-- not yet re-indexed. Re-queuing a path replaces its row with a new id, so a
-- refresh that read an older id never removes a newer request.

CREATE TABLE index_refresh_queue (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    repository_id TEXT NOT NULL REFERENCES repositories (id) ON DELETE CASCADE,
    path          TEXT NOT NULL,
    queued_at     TEXT NOT NULL,
    UNIQUE (repository_id, path)
) STRICT;
