//! The agent-access prior's query (Phase 37d): which files agents opened
//! on their own, from rows Barnhouse already keeps (`activity`,
//! `context_deliveries`, `context_packets`). Nothing is stored for it.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use barnhouse_domain::ports::StoreError;
use barnhouse_domain::{RepositoryId, WorkspaceId};
use barnhouse_shared::Timestamp;
use rusqlite::{OptionalExtension, params, params_from_iter};

use crate::history_store::decay;
use crate::store::{SqliteStore, backend};

/// Paths per statement (SQLite's variable limit is far above this).
const CHUNK: usize = 400;

impl SqliteStore {
    pub(crate) fn agent_access_once(
        &self,
        workspace: &WorkspaceId,
        repo: &RepositoryId,
        paths: &[String],
        now: Timestamp,
        half_life_days: f64,
        exclude_session: Option<&str>,
    ) -> Result<BTreeMap<String, f64>, StoreError> {
        let mut out = BTreeMap::new();
        if paths.is_empty() || half_life_days <= 0.0 {
            return Ok(out);
        }
        let now_text = now.to_rfc3339();

        // Sessions of the caller are left out: they would boost what the
        // agent is already looking at.
        let mut excluded: BTreeSet<String> = BTreeSet::new();
        if let Some(external) = exclude_session {
            let mut stmt = self
                .conn
                .prepare_cached(
                    "SELECT id FROM agent_sessions WHERE workspace_id = ?1 AND external_id = ?2",
                )
                .map_err(backend)?;
            let rows = stmt
                .query_map(params![workspace.as_str(), external], |r| {
                    r.get::<_, String>(0)
                })
                .map_err(backend)?;
            for id in rows {
                excluded.insert(id.map_err(backend)?);
            }
        }

        // The first read or edit of each file by each session.
        let mut first: Vec<(String, String, String)> = Vec::new(); // path, session, at
        for chunk in paths.chunks(CHUNK) {
            let marks = vec!["?"; chunk.len()].join(", ");
            let sql = format!(
                "SELECT target, session_id, MIN(occurred_at) FROM activity
                 WHERE workspace_id = ?1 AND kind IN ('file_read', 'file_edit')
                   AND session_id IS NOT NULL AND occurred_at <= ?2 AND target IN ({marks})
                 GROUP BY target, session_id"
            );
            let mut args: Vec<String> = vec![workspace.as_str().to_owned(), now_text.clone()];
            args.extend(chunk.iter().map(|p| format!("{repo}:{p}")));
            let mut stmt = self.conn.prepare_cached(&sql).map_err(backend)?;
            let mut rows = stmt.query(params_from_iter(args.iter())).map_err(backend)?;
            let prefix = format!("{repo}:");
            while let Some(r) = rows.next().map_err(backend)? {
                let target: String = r.get(0).map_err(backend)?;
                let session: String = r.get(1).map_err(backend)?;
                let at: String = r.get(2).map_err(backend)?;
                if excluded.contains(&session) {
                    continue;
                }
                if let Some(path) = target.strip_prefix(&prefix) {
                    first.push((path.to_owned(), session, at));
                }
            }
        }
        if first.is_empty() {
            return Ok(out);
        }

        // What each such session was shown: deliveries of `file:` items and
        // the stored packets it compiled or looked at, restricted to the
        // paths asked about. Parsed once per packet.
        let wanted: BTreeSet<&str> = paths.iter().map(String::as_str).collect();
        let mut packet_paths: HashMap<String, BTreeSet<String>> = HashMap::new();
        let mut session_packets: HashMap<String, Vec<(String, String)>> = HashMap::new();
        for (path, session, at) in &first {
            let delivered: Option<String> = self
                .conn
                .prepare_cached(
                    "SELECT MIN(delivered_at) FROM context_deliveries
                     WHERE session_id = ?1 AND item_key = ?2",
                )
                .map_err(backend)?
                .query_row(params![session, format!("file:{repo}:{path}")], |r| {
                    r.get::<_, Option<String>>(0)
                })
                .optional()
                .map_err(backend)?
                .flatten();
            let mut shown = delivered.is_some_and(|d| d.as_str() <= at.as_str());
            if !shown {
                if !session_packets.contains_key(session) {
                    let mut stmt = self
                        .conn
                        .prepare_cached(
                            "SELECT p.id, p.created_at FROM context_packets p
                             WHERE p.workspace_id = ?1 AND (
                                 p.id IN (SELECT packet_id FROM activity
                                          WHERE session_id = ?2 AND packet_id IS NOT NULL)
                              OR p.session_ref IN (SELECT external_id FROM agent_sessions
                                                   WHERE id = ?2 AND workspace_id = ?1))",
                        )
                        .map_err(backend)?;
                    let rows = stmt
                        .query_map(params![workspace.as_str(), session], |r| {
                            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                        })
                        .map_err(backend)?;
                    let mut list = Vec::new();
                    for row in rows {
                        list.push(row.map_err(backend)?);
                    }
                    session_packets.insert(session.clone(), list);
                }
                for (id, created) in &session_packets[session] {
                    if created.as_str() > at.as_str() {
                        continue;
                    }
                    if !packet_paths.contains_key(id) {
                        let json: Option<String> = self
                            .conn
                            .prepare_cached("SELECT packet_json FROM context_packets WHERE id = ?1")
                            .map_err(backend)?
                            .query_row([id], |r| r.get(0))
                            .optional()
                            .map_err(backend)?;
                        packet_paths.insert(
                            id.clone(),
                            json.map(|j| shown_paths(&j, repo, &wanted))
                                .unwrap_or_default(),
                        );
                    }
                    if packet_paths[id].contains(path) {
                        shown = true;
                        break;
                    }
                }
            }
            if shown {
                continue;
            }
            let Ok(first_at) = Timestamp::parse(at) else {
                continue;
            };
            *out.entry(path.clone()).or_insert(0.0) += decay(
                now.unix_seconds() - first_at.unix_seconds(),
                Some(half_life_days),
            );
        }
        Ok(out)
    }
}

/// Paths of `repo` among `wanted` that a stored packet showed as items.
fn shown_paths(
    packet_json: &str,
    repo: &RepositoryId,
    wanted: &BTreeSet<&str>,
) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let Ok(v) = serde_json::from_str::<serde_json::Value>(packet_json) else {
        return out;
    };
    let Some(items) = v.get("items").and_then(|i| i.as_array()) else {
        return out;
    };
    for item in items {
        let Some(e) = item.get("evidence") else {
            continue;
        };
        let same_repo = e.get("repository_id").and_then(|r| r.as_str()) == Some(repo.as_str());
        if let (true, Some(path)) = (same_repo, e.get("path").and_then(|p| p.as_str()))
            && wanted.contains(path)
        {
            out.insert(path.to_owned());
        }
    }
    out
}

#[cfg(test)]
#[path = "access_prior_tests.rs"]
mod tests;
