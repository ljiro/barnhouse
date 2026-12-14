//! Which file list a snapshot has, completing a snapshot, and pruning history.

use barnhouse_domain::ports::StoreError;
use barnhouse_domain::{IndexCounters, NewSnapshot, RepositoryStatus};
use barnhouse_shared::Timestamp;
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::{SNAPSHOT_HISTORY, finish_job};
use crate::store::backend;

/// Where the file list of a snapshot is (migration 0018).
///
/// A file list ("membership") is stored under the id of the snapshot that
/// created it and belongs to the newest snapshot that shares it (the tip). A
/// snapshot that is not the tip still has a file list when the tip is the
/// refresh that started from it: the tip's list minus what that refresh added
/// plus what it removed (`snapshot_changes`). One level only; older snapshots
/// of a list have none, like a pruned snapshot.
pub(super) struct View {
    pub(super) repository: String,
    pub(super) membership: String,
    /// The refresh to undo to get the snapshot's list.
    pub(super) undo: Option<String>,
}

/// Resolve `snapshot` to its file list. Call inside one read transaction
/// with whatever reads the list, so a refresh in between cannot split them.
pub(super) fn resolve_view(conn: &Connection, snapshot: &str) -> Result<Option<View>, StoreError> {
    let row: Option<(String, Option<String>, String)> = conn
        .prepare_cached(
            "SELECT repository_id, membership_id, status FROM index_snapshots WHERE id = ?1",
        )
        .map_err(backend)?
        .query_row([snapshot], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()
        .map_err(backend)?;
    let Some((repository, membership, status)) = row else {
        return Ok(None);
    };
    let membership = membership.unwrap_or_else(|| snapshot.to_owned());
    // A snapshot that never completed owns the rows it wrote itself.
    if status != "complete" {
        return Ok(Some(View {
            repository,
            membership,
            undo: None,
        }));
    }
    let tip: Option<(String, Option<String>)> = conn
        .prepare_cached(
            "SELECT id, refreshed_from FROM index_snapshots
             WHERE membership_id = ?1 AND status = 'complete'
             ORDER BY completed_at DESC, rowid DESC LIMIT 1",
        )
        .map_err(backend)?
        .query_row([&membership], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .map_err(backend)?;
    Ok(match tip {
        Some((tip, _)) if tip == snapshot => Some(View {
            repository,
            membership,
            undo: None,
        }),
        Some((tip, Some(from))) if from == snapshot => Some(View {
            repository,
            membership,
            undo: Some(tip),
        }),
        _ => None,
    })
}

impl View {
    /// `(file_id, mtime_ns, size_bytes)` rows of the whole list, and the
    /// parameters it takes (`?1`, plus `?2` when a refresh is undone).
    pub(super) fn members(&self) -> (&'static str, Vec<String>) {
        match &self.undo {
            None => (
                "SELECT file_id, mtime_ns, size_bytes FROM snapshot_files WHERE snapshot_id = ?1",
                vec![self.membership.clone()],
            ),
            Some(tip) => (
                "SELECT sf.file_id, sf.mtime_ns, sf.size_bytes FROM snapshot_files sf
                 WHERE sf.snapshot_id = ?1 AND NOT EXISTS (
                     SELECT 1 FROM snapshot_changes c
                     WHERE c.snapshot_id = ?2 AND c.file_id = sf.file_id AND c.op = 'added')
                 UNION ALL
                 SELECT c.file_id, c.mtime_ns, c.size_bytes FROM snapshot_changes c
                 WHERE c.snapshot_id = ?2 AND c.op = 'removed'",
                vec![self.membership.clone(), tip.clone()],
            ),
        }
    }
}

/// A read transaction unless the connection is already inside one.
pub(super) fn read_tx(conn: &Connection) -> Result<Option<rusqlite::Transaction<'_>>, StoreError> {
    conn.is_autocommit()
        .then(|| conn.unchecked_transaction())
        .transpose()
        .map_err(backend)
}

/// Mark the snapshot complete and make it current. Returns the snapshot that
/// was current and whether the repository belongs in the full-text index.
pub(super) fn make_current(
    tx: &Transaction<'_>,
    s: &NewSnapshot,
    counters: &IndexCounters,
    file_count: i64,
    symbol_count: i64,
) -> Result<(Option<String>, bool), StoreError> {
    let snapshot_id = s.id.to_string();
    let repo = s.repository_id.as_str();
    let now = Timestamp::now().to_rfc3339();
    let (previous, status): (Option<String>, String) = tx
        .query_row(
            "SELECT current_snapshot_id, status FROM repositories WHERE id = ?1",
            [repo],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(backend)?;
    tx.execute(
        "UPDATE index_snapshots SET status = 'complete', file_count = ?2, symbol_count = ?3,
             completed_at = ?4
         WHERE id = ?1",
        params![snapshot_id, file_count, symbol_count, now],
    )
    .map_err(backend)?;
    tx.execute(
        "UPDATE repositories SET current_snapshot_id = ?2, indexed_commit = ?3, updated_at = ?4,
             current_membership_id = (SELECT membership_id FROM index_snapshots WHERE id = ?2)
         WHERE id = ?1",
        params![repo, snapshot_id, s.commit_sha, now],
    )
    .map_err(backend)?;
    finish_job(tx, s, "complete", None, counters, &now)?;
    // A repository unregistered while it was being indexed stays out of
    // the full-text index; registering it again brings the rows back.
    Ok((previous, status != RepositoryStatus::Unregistered.as_str()))
}

/// Drop finished snapshots beyond the most recent [`SNAPSHOT_HISTORY`] that
/// no stored file version or symbol names as its origin, and that own no
/// file list: a list is stored under its first snapshot's id, and deleting
/// that snapshot would cascade to the rows of a list later refreshes still
/// use. Re-indexing after
/// every edit would otherwise grow these tables without bound.
pub(super) fn prune_history(
    tx: &Transaction<'_>,
    repo: &str,
    current: &str,
    previous: Option<&str>,
) -> Result<(), StoreError> {
    let old = "SELECT s.id FROM index_snapshots s
               WHERE s.repository_id = ?1 AND s.id <> ?2 AND s.id IS NOT ?3
                 AND s.status <> 'running'
                 AND s.id NOT IN (SELECT id FROM index_snapshots WHERE repository_id = ?1
                                  ORDER BY started_at DESC, rowid DESC LIMIT ?4)
                 AND NOT EXISTS (SELECT 1 FROM files f WHERE f.snapshot_id = s.id)
                 AND NOT EXISTS (SELECT 1 FROM snapshot_files sf WHERE sf.snapshot_id = s.id)";
    let args = params![repo, current, previous, SNAPSHOT_HISTORY];
    tx.execute(
        &format!("DELETE FROM index_jobs WHERE snapshot_id IN ({old})"),
        args,
    )
    .map_err(backend)?;
    tx.execute(
        &format!("DELETE FROM index_snapshots WHERE id IN ({old})"),
        args,
    )
    .map_err(backend)?;
    Ok(())
}
