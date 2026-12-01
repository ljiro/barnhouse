//! SQLite implementation of [`ContextStore`].

use barnhouse_domain::Event;
use barnhouse_domain::WorkspaceId;
use barnhouse_domain::context::{ContextFeedback, ContextPacket, FeedbackRating, PacketSummary};
use barnhouse_domain::memory::{Actor, ActorKind};
use barnhouse_domain::ports::{ContextStore, StoreError};
use barnhouse_shared::{Timestamp, Uid};
use rusqlite::{OptionalExtension, params};

use crate::store::{SqliteStore, backend, insert_event};

fn corrupt(what: impl std::fmt::Display) -> StoreError {
    StoreError::Corrupt(format!("context: {what}"))
}

fn json<T: serde::Serialize>(v: &T) -> Result<String, StoreError> {
    serde_json::to_string(v).map_err(|e| StoreError::Backend(e.to_string()))
}

impl ContextStore for SqliteStore {
    fn insert_packet(&self, p: &ContextPacket, event: &Event) -> Result<(), StoreError> {
        if p.items.iter().any(|i| i.snippet.is_some()) {
            return Err(StoreError::Backend(
                "refusing to persist source snippets; strip them first".into(),
            ));
        }
        let tx = self.conn.unchecked_transaction().map_err(backend)?;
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
        let tx = self.conn.unchecked_transaction().map_err(backend)?;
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
            },
            items: vec![ContextItem {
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
}
