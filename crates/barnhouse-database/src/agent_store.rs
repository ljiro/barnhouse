//! SQLite implementation of [`AgentStore`].

use barnhouse_domain::activity::{ActivityEntry, ActivityKind, ActivitySource, NewActivity};
use barnhouse_domain::agent::{
    AgentSession, Checkpoint, ClientInfo, FileChange, SESSION_EXPIRED, SessionStatus, Task,
    TaskStatus,
};
use barnhouse_domain::memory::{Actor, ActorKind};
use barnhouse_domain::ports::{
    ActivityFilter, AgentStore, FileChangeFilter, HookWrites, StoreError,
};
use barnhouse_domain::{Event, RepositoryId, WorkspaceId};
use barnhouse_shared::{Timestamp, Uid};
use rusqlite::{OptionalExtension, Row, params};

use crate::store::{SqliteStore, backend, insert_event};

fn corrupt(what: impl std::fmt::Display) -> StoreError {
    StoreError::Corrupt(format!("agent: {what}"))
}

fn json<T: serde::Serialize>(v: &T) -> Result<String, StoreError> {
    serde_json::to_string(v).map_err(|e| StoreError::Backend(e.to_string()))
}

fn uid(s: &str) -> Result<Uid, StoreError> {
    s.parse().map_err(|e| corrupt(format!("{s}: {e}")))
}

fn ts(s: &str) -> Result<Timestamp, StoreError> {
    Timestamp::parse(s).map_err(corrupt)
}

fn opt_ts(s: Option<String>) -> Result<Option<Timestamp>, StoreError> {
    s.as_deref().map(ts).transpose()
}

fn actor(kind: &str, id: String) -> Result<Actor, StoreError> {
    Ok(Actor {
        kind: ActorKind::parse(kind).ok_or_else(|| corrupt(kind))?,
        id,
        session: None,
    })
}

fn repo(s: &str) -> Result<RepositoryId, StoreError> {
    RepositoryId::new(s).map_err(|e| corrupt(format!("{s}: {e}")))
}

const TASK_COLUMNS: &str = "id, workspace_id, title, description, status, outcome, \
     created_by_kind, created_by_id, created_at, updated_at, completed_at";

const SESSION_COLUMNS: &str = "id, workspace_id, client_kind, client_version, external_id, \
     task_id, status, start_source, end_reason, started_at, last_seen_at, ended_at";

impl SqliteStore {
    fn task_row(&self, r: &Row<'_>) -> Result<Task, StoreError> {
        let id: String = r.get(0).map_err(backend)?;
        let ws: String = r.get(1).map_err(backend)?;
        let status: String = r.get(4).map_err(backend)?;
        let kind: String = r.get(6).map_err(backend)?;
        let created: String = r.get(8).map_err(backend)?;
        let updated: String = r.get(9).map_err(backend)?;
        let id = uid(&id)?;
        Ok(Task {
            id,
            workspace_id: WorkspaceId::new(ws).map_err(corrupt)?,
            title: r.get(2).map_err(backend)?,
            description: r.get(3).map_err(backend)?,
            status: TaskStatus::parse(&status).ok_or_else(|| corrupt(&status))?,
            outcome: r.get(5).map_err(backend)?,
            repositories: self.task_repositories(&id)?,
            created_by: actor(&kind, r.get(7).map_err(backend)?)?,
            created_at: ts(&created)?,
            updated_at: ts(&updated)?,
            completed_at: opt_ts(r.get(10).map_err(backend)?)?,
        })
    }

    fn task_repositories(&self, id: &Uid) -> Result<Vec<RepositoryId>, StoreError> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT repository_id FROM task_repositories WHERE task_id = ?1 ORDER BY repository_id",
            )
            .map_err(backend)?;
        let rows = stmt
            .query_map([id.to_string()], |r| r.get::<_, String>(0))
            .map_err(backend)?;
        rows.map(|r| r.map_err(backend).and_then(|s| repo(&s)))
            .collect()
    }

    fn write_repositories(conn: &rusqlite::Connection, task: &Task) -> Result<(), StoreError> {
        conn.execute(
            "DELETE FROM task_repositories WHERE task_id = ?1",
            [task.id.to_string()],
        )
        .map_err(backend)?;
        for r in &task.repositories {
            conn.execute(
                "INSERT INTO task_repositories (task_id, repository_id) VALUES (?1, ?2)",
                params![task.id.to_string(), r.as_str()],
            )
            .map_err(backend)?;
        }
        Ok(())
    }

    fn session_row(r: &Row<'_>) -> Result<AgentSession, StoreError> {
        let get = |i: usize| -> Result<String, StoreError> { r.get(i).map_err(backend) };
        let opt = |i: usize| -> Result<Option<String>, StoreError> { r.get(i).map_err(backend) };
        let status = get(6)?;
        Ok(AgentSession {
            id: uid(&get(0)?)?,
            workspace_id: WorkspaceId::new(get(1)?).map_err(corrupt)?,
            client: ClientInfo {
                kind: get(2)?,
                version: opt(3)?,
            },
            external_id: get(4)?,
            task_id: opt(5)?.as_deref().map(uid).transpose()?,
            status: SessionStatus::parse(&status).ok_or_else(|| corrupt(&status))?,
            start_source: opt(7)?,
            end_reason: opt(8)?,
            started_at: ts(&get(9)?)?,
            last_seen_at: ts(&get(10)?)?,
            ended_at: opt_ts(opt(11)?)?,
        })
    }
}

fn fk_not_found(what: String) -> impl Fn(rusqlite::Error) -> StoreError {
    move |e| match e {
        rusqlite::Error::SqliteFailure(c, _)
            if c.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            StoreError::NotFound { path: what.clone() }
        }
        other => backend(other),
    }
}

fn insert_activity_rows(
    conn: &rusqlite::Connection,
    entries: &[NewActivity],
) -> Result<(), StoreError> {
    for e in entries {
        conn.execute(
            "INSERT INTO activity (workspace_id, occurred_at, source, kind, actor, session_id,
                     task_id, tool, target, summary, result_count, packet_id, duration_ms, is_error)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            params![
                e.workspace_id.as_str(),
                e.occurred_at.to_rfc3339(),
                e.source.as_str(),
                e.kind.as_str(),
                e.actor,
                e.session_id.map(|s| s.to_string()),
                e.task_id.map(|t| t.to_string()),
                e.tool,
                e.target,
                e.summary,
                e.result_count,
                e.packet_id.map(|p| p.to_string()),
                e.duration_ms.map(|d| i64::try_from(d).unwrap_or(i64::MAX)),
                e.is_error,
            ],
        )
        .map_err(backend)?;
    }
    Ok(())
}

/// How many activity rows may pile up past the cap before a hook enforces it.
const COUNT_CAP_EVERY: i64 = 256;

fn prune_activity_rows(
    conn: &rusqlite::Connection,
    workspace: &WorkspaceId,
    before: Timestamp,
    keep: Option<u32>,
) -> Result<u64, StoreError> {
    let old = conn
        .execute(
            "DELETE FROM activity WHERE workspace_id = ?1 AND occurred_at < ?2",
            params![workspace.as_str(), before.to_rfc3339()],
        )
        .map_err(backend)?;
    // `None`: the count cap is skipped (its `OFFSET` walks up to `keep` index
    // entries, too much for every hook's write transaction).
    let excess = match keep {
        Some(keep) => conn
            .execute(
                "DELETE FROM activity WHERE workspace_id = ?1 AND id <= (
                     SELECT id FROM activity WHERE workspace_id = ?1
                     ORDER BY id DESC LIMIT 1 OFFSET ?2)",
                params![workspace.as_str(), keep],
            )
            .map_err(backend)?,
        None => 0,
    };
    Ok((old + excess) as u64)
}

fn record_file_change_rows(
    conn: &rusqlite::Connection,
    changes: &[FileChange],
) -> Result<(), StoreError> {
    for c in changes {
        // `task_id` may be NULL, which UNIQUE treats as distinct: match
        // existing rows explicitly.
        let updated = conn
            .execute(
                "UPDATE file_changes SET change_count = change_count + ?5, last_at = ?6,
                         tool = COALESCE(?7, tool)
                     WHERE session_id = ?1 AND task_id IS ?2 AND repository_id = ?3 AND path = ?4",
                params![
                    c.session_id.to_string(),
                    c.task_id.map(|t| t.to_string()),
                    c.repository_id.as_str(),
                    c.path,
                    c.count,
                    c.last_at.to_rfc3339(),
                    c.tool,
                ],
            )
            .map_err(backend)?;
        if updated == 0 {
            conn.execute(
                "INSERT INTO file_changes (session_id, task_id, repository_id, path, tool,
                         change_count, first_at, last_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    c.session_id.to_string(),
                    c.task_id.map(|t| t.to_string()),
                    c.repository_id.as_str(),
                    c.path,
                    c.tool,
                    c.count,
                    c.first_at.to_rfc3339(),
                    c.last_at.to_rfc3339(),
                ],
            )
            .map_err(fk_not_found(format!("session {}", c.session_id)))?;
        }
    }
    Ok(())
}

fn forget_delivered_rows(
    conn: &rusqlite::Connection,
    session: &Uid,
    prefix: &str,
) -> Result<usize, StoreError> {
    // substr, not LIKE: keys may contain `_` and `%`.
    conn.execute(
        "DELETE FROM context_deliveries
         WHERE session_id = ?1 AND agent_id = '' AND substr(item_key, 1, length(?2)) = ?2",
        params![session.to_string(), prefix],
    )
    .map_err(backend)
}

fn record_delivered_rows(
    conn: &rusqlite::Connection,
    session: &Uid,
    agent: &str,
    items: &[(String, String)],
    at: Timestamp,
) -> Result<(), StoreError> {
    for (key, fingerprint) in items {
        conn.prepare_cached(
            "INSERT INTO context_deliveries (session_id, agent_id, item_key, fingerprint, delivered_at)
                 VALUES (?1, ?5, ?2, ?3, ?4)
                 ON CONFLICT (session_id, agent_id, item_key) DO UPDATE SET
                     fingerprint = excluded.fingerprint, delivered_at = excluded.delivered_at",
        )
        .map_err(backend)?
        .execute(params![
            session.to_string(),
            key,
            fingerprint,
            at.to_rfc3339(),
            agent
        ])
        .map_err(backend)?;
    }
    Ok(())
}

fn expire_session_rows(
    conn: &rusqlite::Connection,
    workspace: &WorkspaceId,
    idle_before: Timestamp,
    at: Timestamp,
) -> Result<u64, StoreError> {
    let ended = conn
        .execute(
            "UPDATE agent_sessions SET status = 'ended', end_reason = ?4, ended_at = ?3
             WHERE workspace_id = ?1 AND last_seen_at < ?2 AND status = 'active'",
            params![
                workspace.as_str(),
                idle_before.to_rfc3339(),
                at.to_rfc3339(),
                SESSION_EXPIRED
            ],
        )
        .map_err(backend)?;
    Ok(ended as u64)
}

fn upsert_session(tx: &rusqlite::Connection, s: &AgentSession) -> Result<(), StoreError> {
    tx.execute(
        &format!(
            "INSERT INTO agent_sessions ({SESSION_COLUMNS})
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT (id) DO UPDATE SET client_version = ?4, task_id = ?6, status = ?7,
                     start_source = ?8, end_reason = ?9, last_seen_at = ?11, ended_at = ?12"
        ),
        params![
            s.id.to_string(),
            s.workspace_id.as_str(),
            s.client.kind,
            s.client.version,
            s.external_id,
            s.task_id.map(|t| t.to_string()),
            s.status.as_str(),
            s.start_source,
            s.end_reason,
            s.started_at.to_rfc3339(),
            s.last_seen_at.to_rfc3339(),
            s.ended_at.map(|t| t.to_rfc3339()),
        ],
    )
    .map_err(|e| match e {
        rusqlite::Error::SqliteFailure(c, _)
            if c.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            StoreError::Conflict(format!("session {} ({})", s.external_id, s.client.kind))
        }
        other => backend(other),
    })?;
    Ok(())
}

impl AgentStore for SqliteStore {
    fn insert_task(&self, t: &Task, event: &Event) -> Result<(), StoreError> {
        let tx = self.write_tx()?;
        tx.execute(
            &format!("INSERT INTO tasks ({TASK_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)"),
            params![
                t.id.to_string(),
                t.workspace_id.as_str(),
                t.title,
                t.description,
                t.status.as_str(),
                t.outcome,
                t.created_by.kind.as_str(),
                t.created_by.id,
                t.created_at.to_rfc3339(),
                t.updated_at.to_rfc3339(),
                t.completed_at.map(|c| c.to_rfc3339()),
            ],
        )
        .map_err(backend)?;
        Self::write_repositories(&tx, t)?;
        insert_event(&tx, event, &json(&event.payload)?)?;
        tx.commit().map_err(backend)
    }

    fn update_task(&self, t: &Task, event: &Event) -> Result<(), StoreError> {
        let tx = self.write_tx()?;
        let n = tx
            .execute(
                "UPDATE tasks SET title = ?2, description = ?3, status = ?4, outcome = ?5,
                     updated_at = ?6, completed_at = ?7
                 WHERE id = ?1",
                params![
                    t.id.to_string(),
                    t.title,
                    t.description,
                    t.status.as_str(),
                    t.outcome,
                    t.updated_at.to_rfc3339(),
                    t.completed_at.map(|c| c.to_rfc3339()),
                ],
            )
            .map_err(backend)?;
        if n == 0 {
            return Err(StoreError::NotFound {
                path: format!("task {}", t.id),
            });
        }
        Self::write_repositories(&tx, t)?;
        insert_event(&tx, event, &json(&event.payload)?)?;
        tx.commit().map_err(backend)
    }

    fn get_task(&self, id: &Uid) -> Result<Option<Task>, StoreError> {
        let mut stmt = self
            .conn
            .prepare_cached(&format!("SELECT {TASK_COLUMNS} FROM tasks WHERE id = ?1"))
            .map_err(backend)?;
        let mut rows = stmt.query([id.to_string()]).map_err(backend)?;
        match rows.next().map_err(backend)? {
            Some(r) => self.task_row(r).map(Some),
            None => Ok(None),
        }
    }

    fn find_task_ids(&self, fragment: &str) -> Result<Vec<Uid>, StoreError> {
        let fragment = fragment.trim().to_ascii_lowercase();
        if fragment.len() < 6 || !fragment.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare_cached("SELECT id FROM tasks WHERE id = ?1 OR id LIKE '%' || ?1 LIMIT 20")
            .map_err(backend)?;
        let rows = stmt
            .query_map([fragment], |r| r.get::<_, String>(0))
            .map_err(backend)?;
        rows.map(|r| r.map_err(backend).and_then(|s| uid(&s)))
            .collect()
    }

    fn list_tasks(
        &self,
        workspace: &WorkspaceId,
        statuses: &[TaskStatus],
        limit: u32,
    ) -> Result<Vec<Task>, StoreError> {
        let wanted: Vec<&str> = statuses.iter().map(TaskStatus::as_str).collect();
        let mut stmt = self
            .conn
            .prepare_cached(&format!(
                "SELECT {TASK_COLUMNS} FROM tasks WHERE workspace_id = ?1
                 ORDER BY updated_at DESC, id DESC"
            ))
            .map_err(backend)?;
        let mut rows = stmt.query([workspace.as_str()]).map_err(backend)?;
        let mut out = Vec::new();
        while let Some(r) = rows.next().map_err(backend)? {
            let status: String = r.get(4).map_err(backend)?;
            if wanted.is_empty() || wanted.contains(&status.as_str()) {
                out.push(self.task_row(r)?);
                if out.len() >= limit as usize {
                    break;
                }
            }
        }
        Ok(out)
    }

    fn set_focus(
        &self,
        workspace: &WorkspaceId,
        task: Option<&Uid>,
        at: Timestamp,
    ) -> Result<(), StoreError> {
        match task {
            Some(t) => self
                .conn
                .execute(
                    "INSERT INTO task_focus (workspace_id, task_id, focused_at) VALUES (?1, ?2, ?3)
                     ON CONFLICT (workspace_id) DO UPDATE SET task_id = ?2, focused_at = ?3",
                    params![workspace.as_str(), t.to_string(), at.to_rfc3339()],
                )
                .map_err(fk_not_found(format!("task {t}")))?,
            None => self
                .conn
                .execute(
                    "DELETE FROM task_focus WHERE workspace_id = ?1",
                    [workspace.as_str()],
                )
                .map_err(backend)?,
        };
        Ok(())
    }

    fn focus(&self, workspace: &WorkspaceId) -> Result<Option<Uid>, StoreError> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT task_id FROM task_focus WHERE workspace_id = ?1",
                [workspace.as_str()],
                |r| r.get(0),
            )
            .optional()
            .map_err(backend)?;
        raw.as_deref().map(uid).transpose()
    }

    fn insert_checkpoint(&self, c: &Checkpoint, event: &Event) -> Result<(), StoreError> {
        let tx = self.write_tx()?;
        tx.execute(
            "INSERT INTO checkpoints (id, task_id, session_id, summary, next_steps_json,
                 repositories_json, created_by_kind, created_by_id, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                c.id.to_string(),
                c.task_id.to_string(),
                c.session_id.map(|s| s.to_string()),
                c.summary,
                json(&c.next_steps)?,
                json(&c.repositories)?,
                c.created_by.kind.as_str(),
                c.created_by.id,
                c.created_at.to_rfc3339(),
            ],
        )
        .map_err(fk_not_found(format!("task {}", c.task_id)))?;
        insert_event(&tx, event, &json(&event.payload)?)?;
        tx.commit().map_err(backend)
    }

    fn list_checkpoints(&self, task: &Uid, limit: u32) -> Result<Vec<Checkpoint>, StoreError> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT id, session_id, summary, next_steps_json, repositories_json,
                     created_by_kind, created_by_id, created_at
                 FROM checkpoints WHERE task_id = ?1
                 ORDER BY created_at DESC, id DESC LIMIT ?2",
            )
            .map_err(backend)?;
        let mut rows = stmt
            .query(params![task.to_string(), limit])
            .map_err(backend)?;
        let mut out = Vec::new();
        while let Some(r) = rows.next().map_err(backend)? {
            let get = |i: usize| -> Result<String, StoreError> { r.get(i).map_err(backend) };
            let session: Option<String> = r.get(1).map_err(backend)?;
            out.push(Checkpoint {
                id: uid(&get(0)?)?,
                task_id: *task,
                session_id: session.as_deref().map(uid).transpose()?,
                summary: get(2)?,
                next_steps: serde_json::from_str(&get(3)?).map_err(corrupt)?,
                repositories: serde_json::from_str(&get(4)?).map_err(corrupt)?,
                created_by: actor(&get(5)?, get(6)?)?,
                created_at: ts(&get(7)?)?,
            });
        }
        Ok(out)
    }

    fn count_checkpoints(&self, task: &Uid) -> Result<u32, StoreError> {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM checkpoints WHERE task_id = ?1",
                [task.to_string()],
                |r| r.get(0),
            )
            .map_err(backend)
    }

    fn find_session(
        &self,
        workspace: &WorkspaceId,
        client_kind: &str,
        external_id: &str,
    ) -> Result<Option<AgentSession>, StoreError> {
        let mut stmt = self
            .conn
            .prepare_cached(&format!(
                "SELECT {SESSION_COLUMNS} FROM agent_sessions
                 WHERE workspace_id = ?1 AND client_kind = ?2 AND external_id = ?3"
            ))
            .map_err(backend)?;
        let mut rows = stmt
            .query(params![workspace.as_str(), client_kind, external_id])
            .map_err(backend)?;
        match rows.next().map_err(backend)? {
            Some(r) => Self::session_row(r).map(Some),
            None => Ok(None),
        }
    }

    fn touch_session(&self, seen: &AgentSession) -> Result<AgentSession, StoreError> {
        // Immediate: no other writer between the lookup and the write.
        let tx = self.write_tx()?;
        let found = self.find_session(&seen.workspace_id, &seen.client.kind, &seen.external_id)?;
        let session = AgentSession::touched(found, seen);
        upsert_session(&tx, &session)?;
        tx.commit().map_err(backend)?;
        Ok(session)
    }

    fn apply_hook_writes(&self, w: &HookWrites) -> Result<Option<AgentSession>, StoreError> {
        // Immediate: nothing else writes between the check and the writes.
        let tx = self.write_tx()?;
        let found = self.find_session(
            &w.seen.workspace_id,
            &w.seen.client.kind,
            &w.seen.external_id,
        )?;
        let touched = AgentSession::touched(found, &w.seen);
        if touched != w.expected {
            return Ok(None);
        }
        let session = w.save.clone().unwrap_or(touched);
        upsert_session(&tx, &session)?;
        for e in &w.events {
            insert_event(&tx, e, &json(&e.payload)?)?;
        }
        if let Some((ws, idle_before, at)) = &w.expire_idle {
            expire_session_rows(&tx, ws, *idle_before, *at)?;
        }
        if let Some(prefix) = &w.forget_delivered {
            forget_delivered_rows(&tx, &session.id, prefix)?;
        }
        record_file_change_rows(&tx, &w.file_changes)?;
        if !w.delivered.is_empty() {
            record_delivered_rows(&tx, &session.id, &w.agent, &w.delivered, w.delivered_at)?;
        }
        insert_activity_rows(&tx, &w.activity)?;
        if let Some((ws, before, keep)) = &w.prune_activity {
            // The count cap runs only when this write crossed a multiple of
            // `COUNT_CAP_EVERY` row ids, so the cap is approximate by at most
            // that many rows. The time-based retention runs every time.
            let last = tx.last_insert_rowid();
            let first = last - i64::try_from(w.activity.len()).unwrap_or(i64::MAX);
            let crossed = first.div_euclid(COUNT_CAP_EVERY) != last.div_euclid(COUNT_CAP_EVERY);
            prune_activity_rows(&tx, ws, *before, crossed.then_some(*keep))?;
        }
        tx.commit().map_err(backend)?;
        Ok(Some(session))
    }

    fn save_session(&self, s: &AgentSession, event: Option<&Event>) -> Result<(), StoreError> {
        let tx = self.write_tx()?;
        upsert_session(&tx, s)?;
        if let Some(e) = event {
            insert_event(&tx, e, &json(&e.payload)?)?;
        }
        tx.commit().map_err(backend)
    }

    fn list_sessions(
        &self,
        workspace: &WorkspaceId,
        active_only: bool,
        task: Option<&Uid>,
        limit: u32,
    ) -> Result<Vec<AgentSession>, StoreError> {
        let mut stmt = self
            .conn
            .prepare_cached(&format!(
                "SELECT {SESSION_COLUMNS} FROM agent_sessions
                 WHERE workspace_id = ?1 AND (?2 = 0 OR status = 'active')
                     AND (?3 IS NULL OR task_id = ?3)
                 ORDER BY last_seen_at DESC, id DESC LIMIT ?4"
            ))
            .map_err(backend)?;
        let mut rows = stmt
            .query(params![
                workspace.as_str(),
                i64::from(active_only),
                task.map(|t| t.to_string()),
                limit
            ])
            .map_err(backend)?;
        let mut out = Vec::new();
        while let Some(r) = rows.next().map_err(backend)? {
            out.push(Self::session_row(r)?);
        }
        Ok(out)
    }

    fn insert_activity(&self, entries: &[NewActivity]) -> Result<(), StoreError> {
        let tx = self.write_tx()?;
        insert_activity_rows(&tx, entries)?;
        tx.commit().map_err(backend)
    }

    fn prune_activity(
        &self,
        workspace: &WorkspaceId,
        before: Timestamp,
        keep: u32,
    ) -> Result<u64, StoreError> {
        prune_activity_rows(&self.conn, workspace, before, Some(keep))
    }

    fn list_activity(
        &self,
        workspace: &WorkspaceId,
        f: &ActivityFilter,
    ) -> Result<Vec<ActivityEntry>, StoreError> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT id, occurred_at, source, kind, actor, session_id, task_id, tool, target,
                     summary, result_count, packet_id, duration_ms, is_error
                 FROM activity
                 WHERE workspace_id = ?1 AND (?2 IS NULL OR id > ?2)
                     AND (?3 IS NULL OR session_id = ?3)
                 ORDER BY id DESC LIMIT ?4",
            )
            .map_err(backend)?;
        let mut rows = stmt
            .query(params![
                workspace.as_str(),
                f.after_id,
                f.session_id.map(|s| s.to_string()),
                f.limit
            ])
            .map_err(backend)?;
        let mut out = Vec::new();
        while let Some(r) = rows.next().map_err(backend)? {
            let get = |i: usize| -> Result<String, StoreError> { r.get(i).map_err(backend) };
            let opt =
                |i: usize| -> Result<Option<String>, StoreError> { r.get(i).map_err(backend) };
            let source = get(2)?;
            let kind = get(3)?;
            let duration: Option<i64> = r.get(12).map_err(backend)?;
            out.push(ActivityEntry {
                id: r.get(0).map_err(backend)?,
                entry: NewActivity {
                    workspace_id: workspace.clone(),
                    occurred_at: ts(&get(1)?)?,
                    source: ActivitySource::parse(&source).ok_or_else(|| corrupt(&source))?,
                    kind: ActivityKind::parse(&kind).ok_or_else(|| corrupt(&kind))?,
                    actor: get(4)?,
                    session_id: opt(5)?.as_deref().map(uid).transpose()?,
                    task_id: opt(6)?.as_deref().map(uid).transpose()?,
                    tool: opt(7)?,
                    target: opt(8)?,
                    summary: opt(9)?,
                    result_count: r.get(10).map_err(backend)?,
                    packet_id: opt(11)?.as_deref().map(uid).transpose()?,
                    duration_ms: duration.map(|d| u64::try_from(d).unwrap_or(0)),
                    is_error: r.get(13).map_err(backend)?,
                },
            });
        }
        Ok(out)
    }

    fn record_file_changes(&self, changes: &[FileChange]) -> Result<(), StoreError> {
        let tx = self.write_tx()?;
        record_file_change_rows(&tx, changes)?;
        tx.commit().map_err(backend)
    }

    fn delivered(
        &self,
        session: &Uid,
        agent: &str,
        item_keys: &[String],
    ) -> Result<std::collections::HashMap<String, String>, StoreError> {
        let mut out = std::collections::HashMap::new();
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT fingerprint FROM context_deliveries
                 WHERE session_id = ?1 AND agent_id = ?3 AND item_key = ?2",
            )
            .map_err(backend)?;
        for key in item_keys {
            if let Some(fp) = stmt
                .query_row(params![session.to_string(), key, agent], |r| {
                    r.get::<_, String>(0)
                })
                .optional()
                .map_err(backend)?
            {
                out.insert(key.clone(), fp);
            }
        }
        Ok(out)
    }

    fn delivered_keys(
        &self,
        session: &Uid,
        prefix: &str,
        limit: u32,
    ) -> Result<Vec<String>, StoreError> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT item_key FROM context_deliveries
                 WHERE session_id = ?1 AND agent_id = '' AND substr(item_key, 1, length(?2)) = ?2
                 ORDER BY delivered_at DESC, item_key LIMIT ?3",
            )
            .map_err(backend)?;
        let rows = stmt
            .query_map(params![session.to_string(), prefix, limit], |r| {
                r.get::<_, String>(0)
            })
            .map_err(backend)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(backend)
    }

    fn count_delivered(
        &self,
        session: &Uid,
        agent: &str,
        prefix: &str,
    ) -> Result<usize, StoreError> {
        let n: i64 = self
            .conn
            .query_row(
                "SELECT COUNT(*) FROM context_deliveries
                 WHERE session_id = ?1 AND agent_id = ?3
                   AND substr(item_key, 1, length(?2)) = ?2",
                params![session.to_string(), prefix, agent],
                |r| r.get(0),
            )
            .map_err(backend)?;
        Ok(usize::try_from(n).unwrap_or(0))
    }

    fn forget_delivered(&self, session: &Uid, prefix: &str) -> Result<usize, StoreError> {
        forget_delivered_rows(&self.conn, session, prefix)
    }

    fn record_delivered(
        &self,
        session: &Uid,
        agent: &str,
        items: &[(String, String)],
        at: Timestamp,
    ) -> Result<(), StoreError> {
        let tx = self.write_tx()?;
        record_delivered_rows(&tx, session, agent, items, at)?;
        tx.commit().map_err(backend)
    }

    fn record_session_processes(
        &self,
        session: &Uid,
        pids: &[u32],
        at: Timestamp,
    ) -> Result<(), StoreError> {
        let tx = self.write_tx()?;
        for pid in pids.iter().filter(|p| **p > 1) {
            tx.prepare_cached(
                "INSERT INTO agent_session_processes (session_id, pid, seen_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT (session_id, pid) DO UPDATE SET seen_at = excluded.seen_at",
            )
            .map_err(backend)?
            .execute(params![session.to_string(), pid, at.to_rfc3339()])
            .map_err(fk_not_found(format!("session {session}")))?;
        }
        tx.commit().map_err(backend)
    }

    fn expire_sessions(
        &self,
        workspace: &WorkspaceId,
        idle_before: Timestamp,
        at: Timestamp,
    ) -> Result<u64, StoreError> {
        expire_session_rows(&self.conn, workspace, idle_before, at)
    }

    fn session_for_process(
        &self,
        workspace: &WorkspaceId,
        pid: u32,
        idle_before: Timestamp,
    ) -> Result<Option<AgentSession>, StoreError> {
        let columns = SESSION_COLUMNS
            .split(", ")
            .map(|c| format!("s.{}", c.trim()))
            .collect::<Vec<_>>()
            .join(", ");
        let mut stmt = self
            .conn
            .prepare_cached(&format!(
                "SELECT {columns} FROM agent_session_processes p
                 JOIN agent_sessions s ON s.id = p.session_id
                 WHERE p.pid = ?1 AND s.workspace_id = ?2 AND s.ended_at IS NULL
                     AND s.last_seen_at >= ?3
                 ORDER BY p.seen_at DESC, s.last_seen_at DESC LIMIT 1"
            ))
            .map_err(backend)?;
        let mut rows = stmt
            .query(params![pid, workspace.as_str(), idle_before.to_rfc3339()])
            .map_err(backend)?;
        match rows.next().map_err(backend)? {
            Some(r) => Self::session_row(r).map(Some),
            None => Ok(None),
        }
    }

    fn list_file_changes(&self, f: &FileChangeFilter) -> Result<Vec<FileChange>, StoreError> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT session_id, task_id, repository_id, path, tool, change_count, first_at,
                     last_at
                 FROM file_changes
                 WHERE (?1 IS NULL OR task_id = ?1) AND (?2 IS NULL OR session_id = ?2)
                     AND (?3 IS NULL OR last_at > ?3)
                 ORDER BY last_at DESC, id DESC LIMIT ?4",
            )
            .map_err(backend)?;
        let mut rows = stmt
            .query(params![
                f.task_id.map(|t| t.to_string()),
                f.session_id.map(|s| s.to_string()),
                f.since.map(|s| s.to_rfc3339()),
                f.limit,
            ])
            .map_err(backend)?;
        let mut out = Vec::new();
        while let Some(r) = rows.next().map_err(backend)? {
            let get = |i: usize| -> Result<String, StoreError> { r.get(i).map_err(backend) };
            let task: Option<String> = r.get(1).map_err(backend)?;
            out.push(FileChange {
                session_id: uid(&get(0)?)?,
                task_id: task.as_deref().map(uid).transpose()?,
                repository_id: repo(&get(2)?)?,
                path: get(3)?,
                tool: r.get(4).map_err(backend)?,
                count: r.get(5).map_err(backend)?,
                first_at: ts(&get(6)?)?,
                last_at: ts(&get(7)?)?,
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
#[path = "agent_store_tests.rs"]
mod tests;
