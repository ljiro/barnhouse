-- Barnhouse migration 0012: context deliveries. Additive only.
-- What edit-time and prompt-time context was given to which agent session,
-- so the same item is not given twice unless it changed. Item keys name
-- memories (`memory:<lineage>`), dependents of a file (`dependents:<repo>:<path>`)
-- or code locations; the fingerprint changes when the item does. Prompts are
-- never stored.

CREATE TABLE context_deliveries (
    session_id   TEXT NOT NULL REFERENCES agent_sessions (id) ON DELETE CASCADE,
    item_key     TEXT NOT NULL,
    fingerprint  TEXT NOT NULL,
    delivered_at TEXT NOT NULL,
    PRIMARY KEY (session_id, item_key)
) STRICT, WITHOUT ROWID;
