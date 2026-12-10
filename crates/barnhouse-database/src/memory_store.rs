//! SQLite implementation of [`MemoryStore`].

use std::collections::HashMap;

use barnhouse_domain::memory::{
    Actor, ActorKind, DecisionKind, MemoryCategory, MemoryDecisionRecord, MemoryQuery,
    MemoryRecord, MemoryScope, MemorySource, MemoryStatus, MemoryType, MemoryVerification,
    SourceKind,
};
use barnhouse_domain::ports::{MemoryStore, StoreError};
use barnhouse_domain::{Event, RepositoryId, WorkspaceId};
use barnhouse_shared::{Timestamp, Uid};
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter};

use crate::store::{SqliteStore, backend, insert_event, retry_schema_change};

const COLUMNS: &str = "m.id, m.lineage_id, m.version, m.scope, m.repository_id, m.package_path,
     m.scope_ref, m.memory_type, m.category, m.title, m.content, m.confidence, m.status,
     m.verification, m.verified_at, m.base_version_id, m.supersedes_lineage_id,
     m.superseded_by_id, m.author_kind, m.author_id, m.author_session, m.decided_by_kind,
     m.decided_by_id, m.decided_at, m.decision_reason, m.created_at, m.updated_at";

fn corrupt(what: impl std::fmt::Display) -> StoreError {
    StoreError::Corrupt(format!("memories: {what}"))
}

fn enum_of<T>(value: String, parse: fn(&str) -> Option<T>, what: &str) -> Result<T, StoreError> {
    parse(&value).ok_or_else(|| corrupt(format!("{what} `{value}`")))
}

fn uid(value: String) -> Result<Uid, StoreError> {
    value
        .parse()
        .map_err(|e| corrupt(format!("id `{value}`: {e}")))
}

fn opt_uid(value: Option<String>) -> Result<Option<Uid>, StoreError> {
    value.map(uid).transpose()
}

fn ts(value: String) -> Result<Timestamp, StoreError> {
    Timestamp::parse(&value).map_err(corrupt)
}

fn repo(value: String) -> Result<RepositoryId, StoreError> {
    RepositoryId::new(value).map_err(corrupt)
}

/// Map a row (without sources) to a record.
fn record(row: &Row<'_>) -> Result<MemoryRecord, StoreError> {
    let g = |i: usize| -> Result<Option<String>, StoreError> { row.get(i).map_err(backend) };
    let req = |i: usize| -> Result<String, StoreError> {
        g(i)?.ok_or_else(|| corrupt(format!("column {i} is null")))
    };
    let scope_kind = req(3)?;
    let repository = g(4)?.map(repo).transpose()?;
    let scope = match (scope_kind.as_str(), repository) {
        ("workspace", _) => MemoryScope::Workspace,
        ("repository", Some(repository_id)) => MemoryScope::Repository { repository_id },
        ("package", Some(repository_id)) => MemoryScope::Package {
            repository_id,
            path: g(5)?.unwrap_or_default(),
        },
        ("task", _) => MemoryScope::Task {
            task: g(6)?.unwrap_or_default(),
        },
        ("session", _) => MemoryScope::Session {
            session: g(6)?.unwrap_or_default(),
        },
        (other, _) => return Err(corrupt(format!("scope `{other}`"))),
    };
    let decision = match (g(21)?, g(22)?, g(23)?) {
        (Some(kind), Some(id), Some(at)) => Some(MemoryDecisionRecord {
            by: Actor {
                kind: enum_of(kind, ActorKind::parse, "actor kind")?,
                id,
                session: None,
            },
            at: ts(at)?,
            reason: g(24)?,
        }),
        _ => None,
    };
    Ok(MemoryRecord {
        id: uid(req(0)?)?,
        lineage_id: uid(req(1)?)?,
        version: row.get(2).map_err(backend)?,
        scope,
        memory_type: enum_of(req(7)?, MemoryType::parse, "type")?,
        category: enum_of(req(8)?, MemoryCategory::parse, "category")?,
        title: req(9)?,
        content: req(10)?,
        confidence: row.get(11).map_err(backend)?,
        status: enum_of(req(12)?, MemoryStatus::parse, "status")?,
        verification: enum_of(req(13)?, MemoryVerification::parse, "verification")?,
        verified_at: g(14)?.map(ts).transpose()?,
        base_version_id: opt_uid(g(15)?)?,
        supersedes_lineage_id: opt_uid(g(16)?)?,
        superseded_by_id: opt_uid(g(17)?)?,
        author: Actor {
            kind: enum_of(req(18)?, ActorKind::parse, "actor kind")?,
            id: req(19)?,
            session: g(20)?,
        },
        decision,
        sources: Vec::new(),
        created_at: ts(req(25)?)?,
        updated_at: ts(req(26)?)?,
    })
}

fn query_records(
    conn: &Connection,
    sql: &str,
    params: Vec<Value>,
) -> Result<Vec<MemoryRecord>, StoreError> {
    let mut stmt = conn.prepare_cached(sql).map_err(backend)?;
    let mut rows = stmt.query(params_from_iter(params)).map_err(backend)?;
    let mut out = Vec::new();
    while let Some(row) = rows.next().map_err(backend)? {
        out.push(record(row)?);
    }
    drop(rows);
    attach_sources(conn, &mut out)?;
    Ok(out)
}

/// SQL and parameters for a memory search. With `scored`, the BM25 score is
/// selected after the record columns (`0.0` when there is no text).
fn search_sql(workspace: &WorkspaceId, q: &MemoryQuery, scored: bool) -> (String, Vec<Value>) {
    let terms: Vec<String> = q
        .text
        .as_deref()
        .unwrap_or_default()
        .split_whitespace()
        .map(|t| {
            t.chars()
                .filter(|c| c.is_alphanumeric() || *c == '_')
                .collect::<String>()
        })
        .filter(|t| !t.is_empty())
        .collect();
    let mut params = Vec::new();
    let (mut sql, order) = if terms.is_empty() {
        let score = if scored { ", 0.0" } else { "" };
        (
            format!("SELECT {COLUMNS}{score} FROM memories m WHERE m.workspace_id = ?"),
            "m.updated_at DESC, m.id",
        )
    } else {
        let joiner = if q.match_any { " OR " } else { " " };
        params.push(Value::Text(
            terms
                .iter()
                .map(|t| format!("\"{t}\"*"))
                .collect::<Vec<_>>()
                .join(joiner),
        ));
        let score = if scored { ", bm25(memories_fts)" } else { "" };
        (
            format!(
                "SELECT {COLUMNS}{score} FROM memories_fts JOIN memories m ON m.rowid = memories_fts.rowid
                 WHERE memories_fts MATCH ? AND m.workspace_id = ?"
            ),
            "bm25(memories_fts), m.updated_at DESC",
        )
    };
    params.push(Value::Text(workspace.as_str().to_owned()));
    in_list(
        "m.status",
        q.statuses.iter().map(|s| s.as_str().to_owned()).collect(),
        &mut sql,
        &mut params,
    );
    in_list(
        "m.memory_type",
        q.types.iter().map(|s| s.as_str().to_owned()).collect(),
        &mut sql,
        &mut params,
    );
    in_list(
        "m.category",
        q.categories.iter().map(|s| s.as_str().to_owned()).collect(),
        &mut sql,
        &mut params,
    );
    in_list("m.scope", q.scope_kinds.clone(), &mut sql, &mut params);
    in_list(
        "m.repository_id",
        q.repositories
            .iter()
            .map(|r| r.as_str().to_owned())
            .collect(),
        &mut sql,
        &mut params,
    );
    sql.push_str(&format!(" ORDER BY {order} LIMIT ? OFFSET ?"));
    params.push(Value::Integer(i64::from(q.limit.max(1))));
    params.push(Value::Integer(i64::from(q.offset)));
    (sql, params)
}

/// Like [`query_records`] with a trailing score column (28th).
fn query_records_scored(
    conn: &Connection,
    sql: &str,
    params: Vec<Value>,
) -> Result<Vec<(MemoryRecord, f64)>, StoreError> {
    let mut stmt = conn.prepare_cached(sql).map_err(backend)?;
    let mut rows = stmt.query(params_from_iter(params)).map_err(backend)?;
    let mut out = Vec::new();
    let mut scores = Vec::new();
    while let Some(row) = rows.next().map_err(backend)? {
        out.push(record(row)?);
        scores.push(row.get::<_, f64>(27).map_err(backend)?);
    }
    drop(rows);
    attach_sources(conn, &mut out)?;
    Ok(out.into_iter().zip(scores).collect())
}

/// Load sources for all records with one query (no N+1).
fn attach_sources(conn: &Connection, records: &mut [MemoryRecord]) -> Result<(), StoreError> {
    if records.is_empty() {
        return Ok(());
    }
    let ids: Vec<Value> = records
        .iter()
        .map(|r| Value::Text(r.id.to_string()))
        .collect();
    let sql = format!(
        "SELECT memory_id, kind, repository_id, path, symbol, start_line, end_line, content_hash,
                commit_sha, uri, note
         FROM memory_sources WHERE memory_id IN ({}) ORDER BY memory_id, position",
        vec!["?"; ids.len()].join(", ")
    );
    let mut stmt = conn.prepare(&sql).map_err(backend)?;
    let mut rows = stmt.query(params_from_iter(ids)).map_err(backend)?;
    let mut by_id: HashMap<String, Vec<MemorySource>> = HashMap::new();
    while let Some(row) = rows.next().map_err(backend)? {
        let g = |i: usize| -> Result<Option<String>, StoreError> { row.get(i).map_err(backend) };
        let start: Option<u32> = row.get(5).map_err(backend)?;
        let end: Option<u32> = row.get(6).map_err(backend)?;
        let source = MemorySource {
            kind: Some(enum_of(
                g(1)?.unwrap_or_default(),
                SourceKind::parse,
                "source kind",
            )?),
            repository_id: g(2)?.map(repo).transpose()?,
            path: g(3)?,
            symbol: g(4)?,
            lines: start.zip(end.or(start)),
            content_hash: g(7)?,
            commit_sha: g(8)?,
            uri: g(9)?,
            note: g(10)?,
        };
        by_id
            .entry(g(0)?.unwrap_or_default())
            .or_default()
            .push(source);
    }
    for r in records.iter_mut() {
        r.sources = by_id.remove(&r.id.to_string()).unwrap_or_default();
    }
    Ok(())
}

fn get_in(conn: &Connection, id: &Uid) -> Result<Option<MemoryRecord>, StoreError> {
    let sql = format!("SELECT {COLUMNS} FROM memories m WHERE m.id = ?1");
    Ok(
        query_records(conn, &sql, vec![Value::Text(id.to_string())])?
            .into_iter()
            .next(),
    )
}

fn in_list(column: &str, values: Vec<String>, sql: &mut String, params: &mut Vec<Value>) {
    if values.is_empty() {
        return;
    }
    sql.push_str(&format!(
        " AND {column} IN ({})",
        vec!["?"; values.len()].join(", ")
    ));
    params.extend(values.into_iter().map(Value::Text));
}

impl MemoryStore for SqliteStore {
    fn insert_memory(&self, r: &MemoryRecord, event: &Event) -> Result<(), StoreError> {
        let tx = self.write_tx()?;
        let workspace = event.workspace_id.as_str();
        let (repository, package_path, scope_ref) = match &r.scope {
            MemoryScope::Workspace => (None, None, None),
            MemoryScope::Repository { repository_id } => (Some(repository_id.as_str()), None, None),
            MemoryScope::Package {
                repository_id,
                path,
            } => (Some(repository_id.as_str()), Some(path.as_str()), None),
            MemoryScope::Task { task } => (None, None, Some(task.as_str())),
            MemoryScope::Session { session } => (None, None, Some(session.as_str())),
        };
        let result = tx.execute(
            "INSERT INTO memories (id, lineage_id, version, workspace_id, scope, repository_id,
                 package_path, scope_ref, memory_type, category, title, content, confidence, status,
                 verification, verified_at, base_version_id, supersedes_lineage_id, superseded_by_id,
                 author_kind, author_id, author_session, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                     ?18, NULL, ?19, ?20, ?21, ?22, ?23)",
            params![
                r.id.to_string(),
                r.lineage_id.to_string(),
                r.version,
                workspace,
                r.scope.kind_str(),
                repository,
                package_path,
                scope_ref,
                r.memory_type.as_str(),
                r.category.as_str(),
                r.title,
                r.content,
                r.confidence,
                r.status.as_str(),
                r.verification.as_str(),
                r.verified_at.map(|t| t.to_rfc3339()),
                r.base_version_id.map(|i| i.to_string()),
                r.supersedes_lineage_id.map(|i| i.to_string()),
                r.author.kind.as_str(),
                r.author.id,
                r.author.session,
                r.created_at.to_rfc3339(),
                r.updated_at.to_rfc3339(),
            ],
        );
        match result {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(e, msg))
                if e.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                let msg = msg.unwrap_or_else(|| e.to_string());
                if msg.contains("FOREIGN KEY") {
                    return Err(StoreError::Backend(
                        "memory references an unknown workspace or repository".into(),
                    ));
                }
                return Err(StoreError::Conflict(msg));
            }
            Err(e) => return Err(backend(e)),
        }
        for (position, s) in r.sources.iter().enumerate() {
            tx.prepare_cached(
                "INSERT INTO memory_sources (memory_id, position, kind, repository_id, path, symbol,
                     start_line, end_line, content_hash, commit_sha, uri, note)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            )
            .map_err(backend)?
            .execute(params![
                r.id.to_string(),
                i64::try_from(position).unwrap_or(i64::MAX),
                s.kind().as_str(),
                s.repository_id.as_ref().map(RepositoryId::as_str),
                s.path,
                s.symbol,
                s.lines.map(|l| l.0),
                s.lines.map(|l| l.1),
                s.content_hash,
                s.commit_sha,
                s.uri,
                s.note,
            ])
            .map_err(backend)?;
        }
        let payload = serde_json::to_string(&event.payload)
            .map_err(|e| StoreError::Backend(e.to_string()))?;
        insert_event(&tx, event, &payload)?;
        tx.commit().map_err(backend)
    }

    fn get_memory(&self, id: &Uid) -> Result<Option<MemoryRecord>, StoreError> {
        get_in(&self.conn, id)
    }

    fn find_memory_ids(&self, fragment: &str) -> Result<Vec<Uid>, StoreError> {
        let fragment = fragment.trim().to_ascii_lowercase();
        if fragment.len() < 6 || !fragment.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
            return Ok(Vec::new());
        }
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT id FROM memories WHERE id = ?1 OR id LIKE '%' || ?1
                 UNION SELECT lineage_id FROM memories WHERE lineage_id = ?1 OR lineage_id LIKE '%' || ?1
                 LIMIT 20",
            )
            .map_err(backend)?;
        let rows = stmt
            .query_map([fragment], |r| r.get::<_, String>(0))
            .map_err(backend)?;
        rows.map(|r| r.map_err(backend).and_then(uid)).collect()
    }

    fn lineage(&self, lineage_id: &Uid) -> Result<Vec<MemoryRecord>, StoreError> {
        let sql =
            format!("SELECT {COLUMNS} FROM memories m WHERE m.lineage_id = ?1 ORDER BY m.version");
        query_records(&self.conn, &sql, vec![Value::Text(lineage_id.to_string())])
    }

    fn decide_memory(
        &self,
        id: &Uid,
        decision: DecisionKind,
        d: &MemoryDecisionRecord,
        event: &Event,
    ) -> Result<MemoryRecord, StoreError> {
        let tx = self.write_tx()?;
        let target = get_in(&tx, id)?.ok_or_else(|| StoreError::NotFound {
            path: format!("memory {id}"),
        })?;
        if target.status != MemoryStatus::Proposed {
            return Err(StoreError::Conflict(format!(
                "version {} is {}, not proposed",
                target.version, target.status
            )));
        }
        let now = d.at.to_rfc3339();
        let decide = |status: &str| {
            tx.execute(
                "UPDATE memories SET status = ?2, decided_by_kind = ?3, decided_by_id = ?4,
                     decided_at = ?5, decision_reason = ?6, updated_at = ?5
                 WHERE id = ?1",
                params![
                    id.to_string(),
                    status,
                    d.by.kind.as_str(),
                    d.by.id,
                    now,
                    d.reason
                ],
            )
            .map_err(backend)
        };
        match decision {
            DecisionKind::Reject => {
                decide("rejected")?;
            }
            DecisionKind::Approve => {
                let current: Option<String> = tx
                    .query_row(
                        "SELECT id FROM memories WHERE lineage_id = ?1 AND status = 'approved'",
                        [target.lineage_id.to_string()],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(backend)?;
                let current = opt_uid(current)?;
                if current != target.base_version_id {
                    return Err(StoreError::Conflict(format!(
                        "the approved version changed since this proposal was made (now {}); \
                         propose again from the current version",
                        current.map_or_else(|| "none".to_owned(), |c| c.to_string())
                    )));
                }
                if let Some(previous) = current {
                    tx.execute(
                        "UPDATE memories SET status = 'superseded', superseded_by_id = ?2, updated_at = ?3
                         WHERE id = ?1",
                        params![previous.to_string(), id.to_string(), now],
                    )
                    .map_err(backend)?;
                }
                if let Some(other) = target.supersedes_lineage_id
                    && other != target.lineage_id
                {
                    tx.execute(
                        "UPDATE memories SET status = 'superseded', superseded_by_id = ?2, updated_at = ?3
                         WHERE lineage_id = ?1 AND status = 'approved'",
                        params![other.to_string(), id.to_string(), now],
                    )
                    .map_err(backend)?;
                }
                decide("approved")?;
            }
        }
        let payload = serde_json::to_string(&event.payload)
            .map_err(|e| StoreError::Backend(e.to_string()))?;
        insert_event(&tx, event, &payload)?;
        let updated = get_in(&tx, id)?.ok_or_else(|| corrupt("decided version vanished"))?;
        tx.commit().map_err(backend)?;
        Ok(updated)
    }

    fn search_memories(
        &self,
        workspace: &WorkspaceId,
        q: &MemoryQuery,
    ) -> Result<Vec<MemoryRecord>, StoreError> {
        let (sql, params) = search_sql(workspace, q, false);
        retry_schema_change(|| query_records(&self.conn, &sql, params.clone()))
    }

    fn search_memories_scored(
        &self,
        workspace: &WorkspaceId,
        q: &MemoryQuery,
    ) -> Result<Vec<(MemoryRecord, f64)>, StoreError> {
        let (sql, params) = search_sql(workspace, q, true);
        retry_schema_change(|| query_records_scored(&self.conn, &sql, params.clone()))
    }

    fn memories_citing(
        &self,
        workspace: &WorkspaceId,
        repository: &RepositoryId,
        path: &str,
        symbols: &[String],
        limit: u32,
    ) -> Result<Vec<MemoryRecord>, StoreError> {
        // Two index lookups on (repository_id, path), merged. An `OR` inside
        // one `EXISTS` made SQLite scan every source of the repository for
        // each memory: quadratic in the number of memories.
        let mut params = vec![
            Value::Text(workspace.as_str().to_owned()),
            Value::Text(repository.as_str().to_owned()),
            Value::Text(path.to_owned()),
        ];
        let symbol_branch = if symbols.is_empty() {
            String::new()
        } else {
            params.push(Value::Text(repository.as_str().to_owned()));
            params.extend(symbols.iter().map(|s| Value::Text(s.clone())));
            format!(
                " UNION SELECT memory_id FROM memory_sources
                       WHERE repository_id = ? AND path IS NULL AND symbol IN ({})",
                vec!["?"; symbols.len()].join(", ")
            )
        };
        params.push(Value::Integer(i64::from(limit.max(1))));
        let sql = format!(
            "SELECT {COLUMNS} FROM memories m
             WHERE m.workspace_id = ? AND m.status = 'approved'
               AND m.id IN (SELECT memory_id FROM memory_sources
                            WHERE repository_id = ? AND path = ?{symbol_branch})
             ORDER BY m.updated_at DESC, m.id LIMIT ?"
        );
        query_records(&self.conn, &sql, params)
    }

    fn set_memory_verification(
        &self,
        id: &Uid,
        verification: MemoryVerification,
        at: Timestamp,
    ) -> Result<(), StoreError> {
        let n = self
            .conn
            .execute(
                "UPDATE memories SET verification = ?2, verified_at = ?3 WHERE id = ?1",
                params![id.to_string(), verification.as_str(), at.to_rfc3339()],
            )
            .map_err(backend)?;
        if n == 0 {
            return Err(StoreError::NotFound {
                path: format!("memory {id}"),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "memory_store_tests.rs"]
mod tests;
