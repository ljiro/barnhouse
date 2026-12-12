//! SQLite implementation of [`ContextStore`].

use barnhouse_domain::Event;
use barnhouse_domain::{RepositoryId, WorkspaceId};
use std::collections::BTreeMap;

use barnhouse_domain::context::{
    ContextFeedback, ContextPacket, FeedbackRating, MemoryUsage, PacketSummary,
};
use barnhouse_domain::memory::{Actor, ActorKind};
use barnhouse_domain::ports::{ContextStore, StoreError};
use barnhouse_shared::{Timestamp, Uid};
use rusqlite::{OptionalExtension, params};

use crate::store::{SqliteStore, backend, insert_event, retry_schema_change};

fn corrupt(what: impl std::fmt::Display) -> StoreError {
    StoreError::Corrupt(format!("context: {what}"))
}

fn json<T: serde::Serialize>(v: &T) -> Result<String, StoreError> {
    serde_json::to_string(v).map_err(|e| StoreError::Backend(e.to_string()))
}

/// The usage record for a `memory:<lineage>` item key; none for other keys.
fn usage_entry<'a>(
    by_key: &'a mut BTreeMap<String, MemoryUsage>,
    key: &str,
) -> Option<&'a mut MemoryUsage> {
    let lineage = key.strip_prefix("memory:")?.parse::<Uid>().ok()?;
    Some(by_key.entry(key.to_owned()).or_insert(MemoryUsage {
        lineage_id: lineage,
        delivered: 0,
        sessions: 0,
        useful: 0,
        irrelevant: 0,
        last_delivered_at: None,
    }))
}

impl ContextStore for SqliteStore {
    fn insert_packet(&self, p: &ContextPacket, event: &Event) -> Result<(), StoreError> {
        if p.items.iter().any(|i| i.snippet.is_some()) {
            return Err(StoreError::Backend(
                "refusing to persist source snippets; strip them first".into(),
            ));
        }
        let tx = self.write_tx()?;
        tx.execute(
            "INSERT INTO context_packets (id, workspace_id, parent_id, task_ref, session_ref,
                 request_json, packet_json, item_count, estimated_tokens, token_budget, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                p.id.to_string(),
                p.workspace_id.as_str(),
                p.parent_id.map(|i| i.to_string()),
                p.request.task_ref,
                p.request.session_ref,
                json(&p.request)?,
                json(p)?,
                p.items.len() as i64,
                p.estimated_tokens,
                p.token_budget,
                p.created_at.to_rfc3339(),
            ],
        )
        .map_err(backend)?;
        insert_event(&tx, event, &json(&event.payload)?)?;
        tx.commit().map_err(backend)
    }

    fn get_packet(&self, id: &Uid) -> Result<Option<ContextPacket>, StoreError> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT packet_json FROM context_packets WHERE id = ?1",
                [id.to_string()],
                |r| r.get(0),
            )
            .optional()
            .map_err(backend)?;
        raw.map(|r| serde_json::from_str(&r).map_err(corrupt))
            .transpose()
    }

    fn find_packet_ids(&self, fragment: &str) -> Result<Vec<Uid>, StoreError> {
        let fragment = fragment.trim().to_ascii_lowercase();
        if fragment.len() < 6 || !fragment.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT id FROM context_packets WHERE id = ?1 OR id LIKE '%' || ?1 LIMIT 20",
            )
            .map_err(backend)?;
        let rows = stmt
            .query_map([fragment], |r| r.get::<_, String>(0))
            .map_err(backend)?;
        rows.map(|r| {
            r.map_err(backend)
                .and_then(|s| s.parse().map_err(|e| corrupt(format!("{s}: {e}"))))
        })
        .collect()
    }

    fn add_feedback(&self, f: &ContextFeedback, event: &Event) -> Result<(), StoreError> {
        let tx = self.write_tx()?;
        tx.execute(
            "INSERT INTO context_feedback (packet_id, item_key, rating, note, actor_kind, actor_id,
                 created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                f.packet_id.to_string(),
                f.item_key,
                f.rating.as_str(),
                f.note,
                f.actor.kind.as_str(),
                f.actor.id,
                f.created_at.to_rfc3339(),
            ],
        )
        .map_err(|e| match e {
            rusqlite::Error::SqliteFailure(c, _)
                if c.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                StoreError::NotFound {
                    path: format!("context packet {}", f.packet_id),
                }
            }
            other => backend(other),
        })?;
        insert_event(&tx, event, &json(&event.payload)?)?;
        tx.commit().map_err(backend)
    }

    fn list_feedback(&self, packet_id: &Uid) -> Result<Vec<ContextFeedback>, StoreError> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT item_key, rating, note, actor_kind, actor_id, created_at
                 FROM context_feedback WHERE packet_id = ?1 ORDER BY id",
            )
            .map_err(backend)?;
        let mut rows = stmt.query([packet_id.to_string()]).map_err(backend)?;
        let mut out = Vec::new();
        while let Some(r) = rows.next().map_err(backend)? {
            let rating: String = r.get(1).map_err(backend)?;
            let kind: String = r.get(3).map_err(backend)?;
            let at: String = r.get(5).map_err(backend)?;
            out.push(ContextFeedback {
                packet_id: *packet_id,
                item_key: r.get(0).map_err(backend)?,
                rating: FeedbackRating::parse(&rating).ok_or_else(|| corrupt(&rating))?,
                note: r.get(2).map_err(backend)?,
                actor: Actor {
                    kind: ActorKind::parse(&kind).ok_or_else(|| corrupt(&kind))?,
                    id: r.get(4).map_err(backend)?,
                    session: None,
                },
                created_at: Timestamp::parse(&at).map_err(corrupt)?,
            });
        }
        Ok(out)
    }

    fn list_packets(
        &self,
        workspace: &WorkspaceId,
        limit: u32,
    ) -> Result<Vec<PacketSummary>, StoreError> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT id, parent_id, created_at, request_json, task_ref, item_count,
                     estimated_tokens, token_budget
                 FROM context_packets WHERE workspace_id = ?1
                 ORDER BY created_at DESC, id DESC LIMIT ?2",
            )
            .map_err(backend)?;
        let mut rows = stmt
            .query(params![workspace.as_str(), limit])
            .map_err(backend)?;
        let mut out = Vec::new();
        while let Some(r) = rows.next().map_err(backend)? {
            let id: String = r.get(0).map_err(backend)?;
            let parent: Option<String> = r.get(1).map_err(backend)?;
            let at: String = r.get(2).map_err(backend)?;
            let request: String = r.get(3).map_err(backend)?;
            let request: serde_json::Value = serde_json::from_str(&request).map_err(corrupt)?;
            out.push(PacketSummary {
                id: id.parse().map_err(|e| corrupt(format!("{id}: {e}")))?,
                parent_id: parent
                    .map(|p| p.parse().map_err(|e| corrupt(format!("{p}: {e}"))))
                    .transpose()?,
                created_at: Timestamp::parse(&at).map_err(corrupt)?,
                task: request
                    .get("task")
                    .and_then(|t| t.as_str())
                    .unwrap_or_default()
                    .to_owned(),
                task_ref: r.get(4).map_err(backend)?,
                item_count: r.get(5).map_err(backend)?,
                estimated_tokens: r.get(6).map_err(backend)?,
                token_budget: r.get(7).map_err(backend)?,
            });
        }
        Ok(out)
    }

    fn agent_access(
        &self,
        workspace: &WorkspaceId,
        repo: &RepositoryId,
        paths: &[String],
        now: Timestamp,
        half_life_days: f64,
        exclude_session: Option<&str>,
    ) -> Result<BTreeMap<String, f64>, StoreError> {
        retry_schema_change(|| {
            self.agent_access_once(workspace, repo, paths, now, half_life_days, exclude_session)
        })
    }

    fn memory_usage(
        &self,
        workspace: &WorkspaceId,
        since: Timestamp,
    ) -> Result<Vec<MemoryUsage>, StoreError> {
        let since = since.to_rfc3339();
        let mut by_key: BTreeMap<String, MemoryUsage> = BTreeMap::new();
        // substr, not LIKE: keys may contain `_` and `%`.
        let mut deliveries = self
            .conn
            .prepare_cached(
                "SELECT d.item_key, COUNT(*), COUNT(DISTINCT d.session_id), MAX(d.delivered_at)
                 FROM context_deliveries d
                 JOIN agent_sessions s ON s.id = d.session_id
                 WHERE s.workspace_id = ?1 AND substr(d.item_key, 1, 7) = 'memory:'
                   AND d.delivered_at >= ?2
                 GROUP BY d.item_key",
            )
            .map_err(backend)?;
        let mut rows = deliveries
            .query(params![workspace.as_str(), since])
            .map_err(backend)?;
        while let Some(r) = rows.next().map_err(backend)? {
            let key: String = r.get(0).map_err(backend)?;
            let (delivered, sessions): (i64, i64) =
                (r.get(1).map_err(backend)?, r.get(2).map_err(backend)?);
            let last: String = r.get(3).map_err(backend)?;
            let Some(e) = usage_entry(&mut by_key, &key) else {
                continue;
            };
            e.delivered = u64::try_from(delivered).unwrap_or(0);
            e.sessions = u64::try_from(sessions).unwrap_or(0);
            e.last_delivered_at = Some(Timestamp::parse(&last).map_err(corrupt)?);
        }
        let mut ratings = self
            .conn
            .prepare_cached(
                "SELECT f.item_key, f.rating, COUNT(*)
                 FROM context_feedback f
                 JOIN context_packets p ON p.id = f.packet_id
                 WHERE p.workspace_id = ?1 AND substr(f.item_key, 1, 7) = 'memory:'
                   AND f.rating IN ('useful', 'irrelevant') AND f.created_at >= ?2
                 GROUP BY f.item_key, f.rating",
            )
            .map_err(backend)?;
        let mut rows = ratings
            .query(params![workspace.as_str(), since])
            .map_err(backend)?;
        while let Some(r) = rows.next().map_err(backend)? {
            let key: String = r.get(0).map_err(backend)?;
            let rating: String = r.get(1).map_err(backend)?;
            let n = u64::try_from(r.get::<_, i64>(2).map_err(backend)?).unwrap_or(0);
            let Some(e) = usage_entry(&mut by_key, &key) else {
                continue;
            };
            if rating == "useful" {
                e.useful = n;
            } else {
                e.irrelevant = n;
            }
        }
        let mut out: Vec<MemoryUsage> = by_key.into_values().collect();
        out.sort_by_key(|u| u.lineage_id);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use barnhouse_domain::context::*;
    use barnhouse_domain::memory::Actor;
    use barnhouse_domain::ports::{ContextStore, OpenMode, StoreError, WorkspaceStore};
    use barnhouse_domain::{Event, EventType, Workspace, WorkspaceId, WorkspaceName};
    use barnhouse_shared::{Timestamp, Uid};

    use crate::SqliteStore;

    fn store() -> (tempfile::TempDir, SqliteStore) {
        let dir = tempfile::tempdir().unwrap();
        let store = SqliteStore::open(&dir.path().join("b.db"), OpenMode::CreateIfMissing).unwrap();
        let now = Timestamp::now();
        let ws = Workspace {
            id: WorkspaceId::new("w").unwrap(),
            name: WorkspaceName::new("W").unwrap(),
            root_path: PathBuf::from("/w"),
            created_at: now,
            updated_at: now,
        };
        store
            .create_workspace(
                &ws,
                "{}",
                &Event::new(
                    ws.id.clone(),
                    EventType::WorkspaceInitialized,
                    serde_json::json!({}),
                ),
            )
            .unwrap();
        (dir, store)
    }

    fn packet() -> ContextPacket {
        ContextPacket {
            id: Uid::new(),
            parent_id: None,
            workspace_id: WorkspaceId::new("w").unwrap(),
            created_at: Timestamp::now(),
            request: ContextRequest::new("add pagination"),
            terms: vec!["pagination".into()],
            repositories: vec![],
            backends: vec!["native".into()],
            weights: ScoreWeights {
                relevance: 0.3,
                dependency_proximity: 0.25,
                freshness: 0.2,
                memory_relevance: 0.15,
                source_confidence: 0.1,
                change_frequency: 0.0,
                agent_access: 0.0,
            },
            items: vec![ContextItem {
                outline: false,
                key: "file:backend:src/a.ts".into(),
                kind: ItemKind::File,
                rank: 1,
                score: ScoreBreakdown::default(),
                mandatory: false,
                reasons: vec!["file search: pagination".into()],
                matched_terms: vec!["pagination".into()],
                estimated_tokens: 20,
                evidence: None,
                memory: None,
                snippet: Some("export const x = 1;".into()),
            }],
            excluded: vec![],
            excluded_total: 0,
            estimated_tokens: 20,
            token_budget: 100,
            token_estimation: TOKEN_ESTIMATION_METHOD.into(),
            warnings: vec![],
        }
    }

    fn event() -> Event {
        Event::new(
            WorkspaceId::new("w").unwrap(),
            EventType::ContextCompiled,
            serde_json::json!({}),
        )
    }

    #[test]
    fn packets_round_trip_without_snippets() {
        let (_d, store) = store();
        let p = packet();
        let err = store.insert_packet(&p, &event()).unwrap_err();
        assert!(err.to_string().contains("snippets"), "{err}");
        let stripped = p.without_snippets();
        store.insert_packet(&stripped, &event()).unwrap();
        assert_eq!(store.get_packet(&p.id).unwrap(), Some(stripped));
        let listed = store
            .list_packets(&WorkspaceId::new("w").unwrap(), 10)
            .unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, p.id);
        assert_eq!(listed[0].task, "add pagination");
        assert_eq!((listed[0].item_count, listed[0].token_budget), (1, 100));
        let raw: String = store
            .conn
            .query_row("SELECT packet_json FROM context_packets", [], |r| r.get(0))
            .unwrap();
        assert!(
            !raw.contains("export const x"),
            "no source text is persisted"
        );
        let full = p.id.to_string();
        assert_eq!(
            store.find_packet_ids(&full[full.len() - 8..]).unwrap(),
            vec![p.id]
        );
        assert!(store.find_packet_ids("abc").unwrap().is_empty());
    }

    #[test]
    fn feedback_round_trip() {
        let (_d, store) = store();
        let p = packet().without_snippets();
        store.insert_packet(&p, &event()).unwrap();
        let fb = ContextFeedback {
            packet_id: p.id,
            item_key: "file:backend:src/a.ts".into(),
            rating: FeedbackRating::Useful,
            note: Some("exactly what I needed".into()),
            actor: Actor::human("lead"),
            created_at: Timestamp::now(),
        };
        store.add_feedback(&fb, &event()).unwrap();
        assert_eq!(store.list_feedback(&p.id).unwrap(), vec![fb.clone()]);
        let orphan = ContextFeedback {
            packet_id: Uid::new(),
            ..fb
        };
        assert!(matches!(
            store.add_feedback(&orphan, &event()),
            Err(StoreError::NotFound { .. })
        ));
    }

    #[test]
    fn memory_usage_counts_deliveries_and_ratings_per_workspace() {
        let (_d, store) = store();
        let (a, b) = (Uid::new(), Uid::new());
        let sql = format!(
            "INSERT INTO workspaces VALUES ('x', 'X', '/x', '{{}}', '2026-01-01T00:00:00.000Z',
                 '2026-01-01T00:00:00.000Z');
             INSERT INTO agent_sessions VALUES ('s1', 'w', 'c', NULL, 's1', NULL, 'active', NULL,
                 NULL, '2026-12-01T00:00:00.000Z', '2026-12-01T00:00:00.000Z', NULL);
             INSERT INTO agent_sessions VALUES ('s2', 'w', 'c', NULL, 's2', NULL, 'active', NULL,
                 NULL, '2026-12-01T00:00:00.000Z', '2026-12-01T00:00:00.000Z', NULL);
             INSERT INTO agent_sessions VALUES ('sx', 'x', 'c', NULL, 'sx', NULL, 'active', NULL,
                 NULL, '2026-12-01T00:00:00.000Z', '2026-12-01T00:00:00.000Z', NULL);
             INSERT INTO context_deliveries (session_id, item_key, fingerprint, delivered_at) VALUES ('s1', 'memory:{a}', 'f', '2026-12-02T00:00:00.000Z');
             INSERT INTO context_deliveries (session_id, item_key, fingerprint, delivered_at) VALUES ('s2', 'memory:{a}', 'f', '2026-12-05T00:00:00.000Z');
             INSERT INTO context_deliveries (session_id, item_key, fingerprint, delivered_at) VALUES ('s1', 'memory:{b}', 'f', '2026-11-01T00:00:00.000Z');
             INSERT INTO context_deliveries (session_id, item_key, fingerprint, delivered_at) VALUES ('s1', 'dependents:r:p', 'f', '2026-12-02T00:00:00.000Z');
             INSERT INTO context_deliveries (session_id, item_key, fingerprint, delivered_at) VALUES ('sx', 'memory:{a}', 'f', '2026-12-03T00:00:00.000Z');"
        );
        store.conn.execute_batch(&sql).unwrap();
        let stripped = packet().without_snippets();
        store.insert_packet(&stripped, &event()).unwrap();
        let rate = |key: String, rating, at: &str| ContextFeedback {
            packet_id: stripped.id,
            item_key: key,
            rating,
            note: None,
            actor: Actor::human("me"),
            created_at: Timestamp::parse(at).unwrap(),
        };
        for f in [
            rate(
                format!("memory:{a}"),
                FeedbackRating::Useful,
                "2026-12-03T00:00:00Z",
            ),
            rate(
                format!("memory:{a}"),
                FeedbackRating::Irrelevant,
                "2026-12-04T00:00:00Z",
            ),
            rate(
                format!("memory:{a}"),
                FeedbackRating::Irrelevant,
                "2026-12-04T01:00:00Z",
            ),
            rate(
                format!("memory:{a}"),
                FeedbackRating::Missing,
                "2026-12-04T02:00:00Z",
            ),
            rate(
                format!("memory:{b}"),
                FeedbackRating::Useful,
                "2026-11-01T00:00:00Z",
            ),
            rate(
                "file:backend:src/a.ts".into(),
                FeedbackRating::Useful,
                "2026-12-04T00:00:00Z",
            ),
        ] {
            store.add_feedback(&f, &event()).unwrap();
        }
        let since = Timestamp::parse("2026-11-15T00:00:00Z").unwrap();
        let usage = store
            .memory_usage(&WorkspaceId::new("w").unwrap(), since)
            .unwrap();
        // `b` is older than `since`; the other workspace's session and
        // the non-memory keys do not count; `missing` is not a rating here.
        assert_eq!(usage.len(), 1, "{usage:?}");
        let u = &usage[0];
        assert_eq!(u.lineage_id, a);
        assert_eq!((u.delivered, u.sessions), (2, 2));
        assert_eq!((u.useful, u.irrelevant), (1, 2));
        assert_eq!(
            u.last_delivered_at,
            Some(Timestamp::parse("2026-12-05T00:00:00Z").unwrap())
        );
        let all = store
            .memory_usage(
                &WorkspaceId::new("w").unwrap(),
                Timestamp::parse("2020-01-01T00:00:00Z").unwrap(),
            )
            .unwrap();
        assert_eq!(all.len(), 2);
        assert!(all[0].lineage_id < all[1].lineage_id);
        let other = store
            .memory_usage(&WorkspaceId::new("x").unwrap(), since)
            .unwrap();
        assert_eq!((other.len(), other[0].delivered), (1, 1));
        assert_eq!((other[0].useful, other[0].irrelevant), (0, 0));
    }
}
