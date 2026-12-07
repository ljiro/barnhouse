//! Age-based deletion (`[retention]`), part of database maintenance. Nothing
//! is deleted for an unset cut-off. Records tied to an open task or a
//! checkpoint are kept.

use barnhouse_domain::agent::{SESSION_EXPIRED, SESSION_IDLE_DAYS};
use barnhouse_domain::ports::{RetentionCutoffs, RetentionReport, StoreError};
use barnhouse_shared::Timestamp;
use rusqlite::{Connection, params};

use crate::store::backend;

const OPEN_TASKS: &str = "SELECT id FROM tasks WHERE status IN ('open', 'in_progress', 'blocked')";

/// Sessions working on an open task or named by a checkpoint.
const TIED_SESSIONS: &str = "SELECT id FROM agent_sessions
     WHERE task_id IN (SELECT id FROM tasks
                       WHERE status IN ('open', 'in_progress', 'blocked'))
     UNION SELECT session_id FROM checkpoints WHERE session_id IS NOT NULL";

/// A packet's `task_ref` is free text: it names a task by its id or the end
/// of it.
fn packet_of_open_task() -> String {
    format!(
        "EXISTS (SELECT 1 FROM ({OPEN_TASKS}) t
                 WHERE t.id = context_packets.task_ref
                    OR (length(context_packets.task_ref) >= 8
                        AND t.id LIKE '%' || context_packets.task_ref))"
    )
}

fn delete(conn: &Connection, sql: &str, before: Timestamp) -> Result<u64, StoreError> {
    conn.execute(sql, params![before.to_rfc3339()])
        .map(|n| n as u64)
        .map_err(backend)
}

/// Mark idle sessions of every workspace ended.
pub(crate) fn expire_sessions(conn: &Connection, now: Timestamp) -> Result<u64, StoreError> {
    conn.execute(
        "UPDATE agent_sessions SET status = 'ended', end_reason = ?3, ended_at = ?2
         WHERE last_seen_at < ?1 AND status = 'active'",
        params![
            now.minus_days(SESSION_IDLE_DAYS).to_rfc3339(),
            now.to_rfc3339(),
            SESSION_EXPIRED
        ],
    )
    .map(|n| n as u64)
    .map_err(backend)
}

/// Delete in foreign-key order: feedback before packets; file changes and
/// deliveries before sessions.
pub(crate) fn prune(
    conn: &Connection,
    cutoffs: &RetentionCutoffs,
) -> Result<RetentionReport, StoreError> {
    let mut report = RetentionReport::default();
    let open_packet = packet_of_open_task();
    if let Some(before) = cutoffs.feedback {
        report.feedback = delete(
            conn,
            &format!(
                "DELETE FROM context_feedback WHERE created_at < ?1
                 AND packet_id NOT IN (SELECT id FROM context_packets WHERE {open_packet})"
            ),
            before,
        )?;
    }
    if let Some(before) = cutoffs.packets {
        // Repeated: deleting a follow-up can free its parent.
        loop {
            let n = delete(
                conn,
                &format!(
                    "DELETE FROM context_packets WHERE created_at < ?1
                     AND NOT {open_packet}
                     AND id NOT IN (SELECT packet_id FROM context_feedback)
                     AND id NOT IN (SELECT parent_id FROM context_packets
                                    WHERE parent_id IS NOT NULL)"
                ),
                before,
            )?;
            report.packets += n;
            if n == 0 {
                break;
            }
        }
    }
    if let Some(before) = cutoffs.events {
        report.events = delete(
            conn,
            &format!(
                "DELETE FROM events WHERE created_at < ?1
                 AND (task_id IS NULL OR task_id NOT IN ({OPEN_TASKS}))"
            ),
            before,
        )?;
    }
    if let Some(before) = cutoffs.file_changes {
        report.file_changes = delete(
            conn,
            &format!(
                "DELETE FROM file_changes WHERE last_at < ?1
                 AND (task_id IS NULL OR task_id NOT IN ({OPEN_TASKS}))
                 AND session_id NOT IN ({TIED_SESSIONS})"
            ),
            before,
        )?;
    }
    if let Some(before) = cutoffs.deliveries {
        report.deliveries = delete(
            conn,
            &format!(
                "DELETE FROM context_deliveries WHERE delivered_at < ?1
                 AND session_id IN (SELECT id FROM agent_sessions WHERE status = 'ended')
                 AND session_id NOT IN ({TIED_SESSIONS})"
            ),
            before,
        )?;
    }
    if let Some(before) = cutoffs.sessions {
        let doomed = format!(
            "SELECT id FROM agent_sessions WHERE status = 'ended' AND last_seen_at < ?1
             AND id NOT IN ({TIED_SESSIONS})
             AND id NOT IN (SELECT session_id FROM file_changes)
             AND id NOT IN (SELECT session_id FROM activity WHERE session_id IS NOT NULL)"
        );
        // Deleted here rather than by cascade, so that they are counted.
        report.deliveries += delete(
            conn,
            &format!("DELETE FROM context_deliveries WHERE session_id IN ({doomed})"),
            before,
        )?;
        report.sessions = delete(
            conn,
            &format!("DELETE FROM agent_sessions WHERE id IN ({doomed})"),
            before,
        )?;
    }
    Ok(report)
}

#[cfg(test)]
#[path = "retention_tests.rs"]
mod tests;
