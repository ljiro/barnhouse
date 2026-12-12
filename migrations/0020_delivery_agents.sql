-- Barnhouse migration 0020: deliveries per agent.
--
-- A subagent has its own conversation, so what its parent was given is not
-- in its context. Claude Code names the subagent in hook input (`agent_id`,
-- inside subagents only); deliveries are now remembered per (session, agent)
-- so the parent and each subagent get an item once each. `agent_id` is ''
-- for the main agent: every existing row is the main agent's, and old hook
-- input without an agent behaves as before.
--
-- The primary key changes, so the table is rebuilt (rows are small: items
-- given per session, pruned with the session). Nothing references it.

CREATE TABLE context_deliveries_new (
    session_id   TEXT NOT NULL REFERENCES agent_sessions (id) ON DELETE CASCADE,
    agent_id     TEXT NOT NULL DEFAULT '',
    item_key     TEXT NOT NULL,
    fingerprint  TEXT NOT NULL,
    delivered_at TEXT NOT NULL,
    PRIMARY KEY (session_id, agent_id, item_key)
) STRICT, WITHOUT ROWID;

INSERT INTO context_deliveries_new (session_id, agent_id, item_key, fingerprint, delivered_at)
    SELECT session_id, '', item_key, fingerprint, delivered_at FROM context_deliveries;

DROP TABLE context_deliveries;
ALTER TABLE context_deliveries_new RENAME TO context_deliveries;
