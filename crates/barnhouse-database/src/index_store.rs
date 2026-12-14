//! SQLite implementation of [`IndexStore`].

use std::collections::HashMap;

use barnhouse_domain::ports::{IndexStore, StoreError};
use barnhouse_domain::{
    BaselineFile, ExportKind, ExtractedApiCall, ExtractedCall, ExtractedExport, ExtractedImport,
    ExtractedSymbol, Extraction, ExtractionMethod, FileStatus, ImportBinding, ImportKind,
    IndexCounters, IndexedFile, Language, LanguageCoverage, NewSnapshot, RepositoryId,
    RepositoryStatus, SnapshotEntry, SnapshotStatus, SnapshotSummary, StoredFile, SymbolKind,
};
use barnhouse_shared::{Timestamp, Uid};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::store::{SqliteStore, backend};

fn corrupt(what: impl std::fmt::Display) -> StoreError {
    StoreError::Corrupt(what.to_string())
}

fn to_i64(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

fn to_u64(v: i64) -> u64 {
    u64::try_from(v).unwrap_or(0)
}

const SNAPSHOT_COLUMNS: &str = "id, repository_id, commit_sha, branch, dirty, status, file_count, \
     symbol_count, parser_version, started_at, completed_at, error";

fn snapshot_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawSnapshot> {
    Ok(RawSnapshot {
        id: row.get(0)?,
        repository_id: row.get(1)?,
        commit_sha: row.get(2)?,
        branch: row.get(3)?,
        dirty: row.get(4)?,
        status: row.get(5)?,
        file_count: row.get(6)?,
        symbol_count: row.get(7)?,
        parser_version: row.get(8)?,
        started_at: row.get(9)?,
        completed_at: row.get(10)?,
        error: row.get(11)?,
    })
}

struct RawSnapshot {
    id: String,
    repository_id: String,
    commit_sha: Option<String>,
    branch: Option<String>,
    dirty: bool,
    status: String,
    file_count: i64,
    symbol_count: i64,
    parser_version: String,
    started_at: String,
    completed_at: Option<String>,
    error: Option<String>,
}

impl RawSnapshot {
    fn into_domain(self) -> Result<SnapshotSummary, StoreError> {
        let ts = |v: &str| Timestamp::parse(v).map_err(corrupt);
        Ok(SnapshotSummary {
            id: self.id.parse().map_err(corrupt)?,
            repository_id: RepositoryId::new(self.repository_id).map_err(corrupt)?,
            commit_sha: self.commit_sha,
            branch: self.branch,
            dirty: self.dirty,
            status: SnapshotStatus::parse(&self.status)
                .ok_or_else(|| corrupt(format!("snapshot status `{}`", self.status)))?,
            file_count: to_u64(self.file_count),
            symbol_count: to_u64(self.symbol_count),
            parser_version: self.parser_version,
            started_at: ts(&self.started_at)?,
            completed_at: self.completed_at.as_deref().map(ts).transpose()?,
            error: self.error,
        })
    }
}

fn query_snapshot(
    conn: &Connection,
    sql_where: &str,
    param: &str,
) -> Result<Option<SnapshotSummary>, StoreError> {
    let sql = format!("SELECT {SNAPSHOT_COLUMNS} FROM index_snapshots WHERE {sql_where}");
    conn.prepare_cached(&sql)
        .map_err(backend)?
        .query_row([param], snapshot_from_row)
        .optional()
        .map_err(backend)?
        .map(RawSnapshot::into_domain)
        .transpose()
}

/// Insert a file version (or find the existing identical version) and its
/// extraction. Returns the file id.
fn upsert_file(
    tx: &Transaction<'_>,
    snapshot: &NewSnapshot,
    file: &IndexedFile,
    now: &str,
) -> Result<i64, StoreError> {
    let repo = snapshot.repository_id.as_str();
    let existing: Option<i64> = tx
        .prepare_cached(
            "SELECT id FROM files
             WHERE repository_id = ?1 AND path = ?2 AND content_hash = ?3 AND parser_version = ?4",
        )
        .map_err(backend)?
        .query_row(
            params![repo, file.path, file.content_hash, file.parser_version],
            |r| r.get(0),
        )
        .optional()
        .map_err(backend)?;
    if let Some(id) = existing {
        return Ok(id);
    }

    let error_count = file.extraction.as_ref().map_or(0, |e| e.error_count);
    tx.prepare_cached(
        "INSERT INTO files (repository_id, snapshot_id, path, language, content_hash, size_bytes,
             status, parser_version, error_count, error, last_indexed_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
    )
    .map_err(backend)?
    .execute(params![
        repo,
        snapshot.id.to_string(),
        file.path,
        file.language.as_str(),
        file.content_hash,
        to_i64(file.size_bytes),
        file.status.as_str(),
        file.parser_version,
        error_count,
        file.error,
        now,
    ])
    .map_err(backend)?;
    let file_id = tx.last_insert_rowid();

    if let Some(x) = &file.extraction {
        insert_extraction(tx, snapshot, file_id, x)?;
    }
    insert_terms(tx, file_id, &file.path, file.extraction.as_ref())?;
    Ok(file_id)
}

/// Store the file version's search terms (path, symbol names, body terms).
/// They enter the full-text index only while the version is current
/// ([`sync_search_rows`]).
fn insert_terms(
    tx: &Transaction<'_>,
    file_id: i64,
    path: &str,
    x: Option<&Extraction>,
) -> Result<(), StoreError> {
    use barnhouse_domain::search::search_tokens;
    let path_terms = search_tokens(path).join(" ");
    let symbol_terms = x
        .map(|x| {
            x.symbols
                .iter()
                .flat_map(|s| search_tokens(&s.name))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .unwrap_or_default();
    let body = x.map(|x| x.terms.as_str()).unwrap_or_default();
    tx.prepare_cached(
        "INSERT INTO file_terms (file_id, path, symbols, body) VALUES (?1, ?2, ?3, ?4)",
    )
    .map_err(backend)?
    .execute(params![file_id, path_terms, symbol_terms, body])
    .map_err(backend)?;
    Ok(())
}

/// Make the full-text tables hold exactly the file versions of the
/// repository's new current snapshot (migration 0014). FTS5 ranks with
/// statistics over all rows, so rows of versions kept only for the previous
/// snapshot would make an incremental index rank differently from a fresh
/// one. Runs in the completion transaction, after the switch and before
/// pruning.
pub(crate) fn sync_search_rows(
    tx: &Transaction<'_>,
    repo: &str,
    snapshot: &str,
) -> Result<(), StoreError> {
    // (a) Versions that left the current snapshot.
    let stale = "SELECT c.file_id FROM search_current c
                 WHERE c.repository_id = ?1 AND NOT EXISTS (
                     SELECT 1 FROM snapshot_files sf
                     WHERE sf.snapshot_id = ?2 AND sf.file_id = c.file_id)";
    remove_search_rows(tx, stale, params![repo, snapshot])?;
    // (b) Versions that became current.
    let fresh = "SELECT sf.file_id FROM snapshot_files sf
                 WHERE sf.snapshot_id = ?1 AND NOT EXISTS (
                     SELECT 1 FROM search_current c WHERE c.file_id = sf.file_id)";
    add_search_rows(tx, fresh, [snapshot])
}

/// Drop the full-text rows of the file ids selected by `ids`.
fn remove_search_rows(
    tx: &Transaction<'_>,
    ids: &str,
    args: impl rusqlite::Params + Copy,
) -> Result<(), StoreError> {
    for sql in [
        format!("DELETE FROM file_terms_fts WHERE rowid IN ({ids})"),
        format!("DELETE FROM paths_search_fts WHERE rowid IN ({ids})"),
        format!(
            "DELETE FROM symbols_search_fts WHERE rowid IN (
                 SELECT y.id FROM symbols y WHERE y.file_id IN ({ids}))"
        ),
        // Last: `ids` may read this table.
        format!("DELETE FROM search_current WHERE file_id IN ({ids})"),
    ] {
        tx.execute(&sql, args).map_err(backend)?;
    }
    Ok(())
}

/// Add full-text rows for the file ids selected by `ids`, none of which may
/// have rows yet.
fn add_search_rows(
    tx: &Transaction<'_>,
    ids: &str,
    args: impl rusqlite::Params + Copy,
) -> Result<(), StoreError> {
    for sql in [
        format!(
            "INSERT INTO file_terms_fts (rowid, path, symbols, body)
             SELECT t.file_id, t.path, t.symbols, t.body FROM file_terms t
             WHERE t.file_id IN ({ids}) ORDER BY t.file_id"
        ),
        format!(
            "INSERT INTO paths_search_fts (rowid, path)
             SELECT f.id, f.path FROM files f WHERE f.id IN ({ids}) ORDER BY f.id"
        ),
        format!(
            "INSERT INTO symbols_search_fts (rowid, name, qualified_name, signature)
             SELECT y.id, y.name, y.qualified_name, y.signature FROM symbols y
             WHERE y.file_id IN ({ids}) ORDER BY y.id"
        ),
        // Last: `ids` may read this table.
        format!(
            "INSERT INTO search_current (file_id, repository_id)
             SELECT f.id, f.repository_id FROM files f WHERE f.id IN ({ids}) ORDER BY f.id"
        ),
    ] {
        tx.execute(&sql, args).map_err(backend)?;
    }
    Ok(())
}

/// What migration 0021 stores in `file_imports.specifier_stem`: for a relative
/// specifier, its last path segment up to the first dot (`.` when it ends in a
/// dot); `None` otherwise. Keep in step with the migration's backfill.
pub(crate) fn specifier_stem(specifier: &str) -> Option<&str> {
    if !(".".."/").contains(&specifier) {
        return None;
    }
    let path = specifier.trim_end_matches('/');
    if path.ends_with('.') {
        return Some(".");
    }
    let last = path.rsplit('/').next().unwrap_or_default();
    Some(last.split('.').next().unwrap_or_default())
}

fn insert_extraction(
    tx: &Transaction<'_>,
    snapshot: &NewSnapshot,
    file_id: i64,
    x: &Extraction,
) -> Result<(), StoreError> {
    let snapshot_id = snapshot.id.to_string();
    let mut ids: HashMap<u32, i64> = HashMap::with_capacity(x.symbols.len());
    {
        let mut stmt = tx
            .prepare_cached(
                "INSERT INTO symbols (repository_id, file_id, snapshot_id, parent_symbol_id, name,
                     qualified_name, kind, start_line, end_line, signature, content_hash,
                     extraction_method, confidence, metadata_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            )
            .map_err(backend)?;
        for s in &x.symbols {
            let parent = match s.parent {
                Some(p) => Some(*ids.get(&p).ok_or_else(|| {
                    StoreError::Backend(format!("symbol `{}` references a later parent", s.name))
                })?),
                None => None,
            };
            let metadata = (!s.metadata.is_null()).then(|| s.metadata.to_string());
            stmt.execute(params![
                snapshot.repository_id.as_str(),
                file_id,
                snapshot_id,
                parent,
                s.name,
                s.qualified_name,
                s.kind.as_str(),
                s.start_line,
                s.end_line,
                s.signature,
                s.content_hash,
                s.method.as_str(),
                s.confidence,
                metadata,
            ])
            .map_err(backend)?;
            ids.insert(s.local_id, tx.last_insert_rowid());
        }
    }
    {
        let mut stmt = tx
            .prepare_cached(
                "INSERT INTO file_imports (file_id, specifier, kind, type_only, bindings_json, line,
                     extraction_method, confidence, specifier_stem)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )
            .map_err(backend)?;
        for i in &x.imports {
            let bindings: Vec<serde_json::Value> = i
                .bindings
                .iter()
                .map(|b| serde_json::json!([b.imported, b.local]))
                .collect();
            stmt.execute(params![
                file_id,
                i.specifier,
                i.kind.as_str(),
                i.type_only,
                serde_json::Value::Array(bindings).to_string(),
                i.line,
                i.method.as_str(),
                i.confidence,
                specifier_stem(&i.specifier),
            ])
            .map_err(backend)?;
        }
    }
    {
        let mut stmt = tx
            .prepare_cached(
                "INSERT INTO symbol_calls (file_id, caller_symbol_id, callee, receiver, line)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )
            .map_err(backend)?;
        for c in &x.calls {
            let caller = c.caller.and_then(|id| ids.get(&id).copied());
            stmt.execute(params![file_id, caller, c.name, c.receiver, c.line])
                .map_err(backend)?;
        }
    }
    {
        let mut stmt = tx
            .prepare_cached(
                "INSERT INTO file_api_calls (file_id, http_method, pattern, client, line,
                     extraction_method, confidence)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            )
            .map_err(backend)?;
        for c in &x.api_calls {
            stmt.execute(params![
                file_id,
                c.http_method,
                c.pattern,
                c.client,
                c.line,
                c.method.as_str(),
                c.confidence,
            ])
            .map_err(backend)?;
        }
    }
    {
        let mut stmt = tx
            .prepare_cached(
                "INSERT INTO file_exports (file_id, name, local_name, kind, source, line,
                     extraction_method, confidence)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )
            .map_err(backend)?;
        for e in &x.exports {
            stmt.execute(params![
                file_id,
                e.name,
                e.local_name,
                e.kind.as_str(),
                e.source,
                e.line,
                e.method.as_str(),
                e.confidence,
            ])
            .map_err(backend)?;
        }
    }
    Ok(())
}

fn parse_enum<T>(value: &str, parse: fn(&str) -> Option<T>, what: &str) -> Result<T, StoreError> {
    parse(value).ok_or_else(|| corrupt(format!("{what} `{value}`")))
}

/// Rows of (id, path, hash, parser version, size, mtime, status); the first
/// row per path wins.
fn baseline_rows(
    conn: &Connection,
    sql: &str,
    args: impl rusqlite::Params,
) -> Result<Vec<BaselineFile>, StoreError> {
    let mut stmt = conn.prepare_cached(sql).map_err(backend)?;
    let rows = stmt
        .query_map(args, |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, Option<i64>>(5)?,
                r.get::<_, String>(6)?,
            ))
        })
        .map_err(backend)?;
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for row in rows {
        let (file_id, path, hash, pv, size, mtime, status) = row.map_err(backend)?;
        if !seen.insert(path.clone()) {
            continue;
        }
        out.push(BaselineFile {
            file_id,
            path,
            content_hash: hash,
            parser_version: pv,
            size_bytes: to_u64(size),
            mtime_ns: mtime,
            status: parse_enum(&status, FileStatus::parse, "file status")?,
        });
    }
    Ok(out)
}

/// Add `entries` to the file list `membership` (the snapshot's own list for
/// a full run), storing new file versions with `s` as their origin. Returns
/// the file id of each entry.
fn insert_entries(
    tx: &Transaction<'_>,
    s: &NewSnapshot,
    membership: &str,
    entries: &[SnapshotEntry],
) -> Result<Vec<i64>, StoreError> {
    let now = Timestamp::now().to_rfc3339();
    let mut written = Vec::with_capacity(entries.len());
    for entry in entries {
        let (entry, unverified) = match entry {
            SnapshotEntry::Verified(inner) => (inner.as_ref(), false),
            other => (other, true),
        };
        let (file_id, size, mtime) = match entry {
            SnapshotEntry::Reused {
                file_id,
                size_bytes,
                mtime_ns,
            } => (*file_id, *size_bytes, *mtime_ns),
            SnapshotEntry::New(file) => (
                upsert_file(tx, s, file, &now)?,
                file.size_bytes,
                file.mtime_ns,
            ),
            SnapshotEntry::Verified(_) => return Err(corrupt("entry verified twice")),
        };
        written.push(file_id);
        tx.prepare_cached(
            "INSERT INTO snapshot_files (snapshot_id, file_id, mtime_ns, size_bytes, unverified)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (snapshot_id, file_id) DO UPDATE SET
                 mtime_ns = excluded.mtime_ns, size_bytes = excluded.size_bytes,
                 unverified = excluded.unverified",
        )
        .map_err(backend)?
        .execute(params![
            membership,
            file_id,
            mtime,
            to_i64(size),
            unverified
        ])
        .map_err(backend)?;
    }
    Ok(written)
}

/// File ids as a JSON array, for `json_each`.
fn id_list(ids: &[i64]) -> String {
    serde_json::Value::from(ids.to_vec()).to_string()
}

/// Where the file list of a snapshot is (migration 0018).
///
/// A file list ("membership") is stored under the id of the snapshot that
/// created it and belongs to the newest snapshot that shares it (the tip). A
/// snapshot that is not the tip still has a file list when the tip is the
/// refresh that started from it: the tip's list minus what that refresh added
/// plus what it removed (`snapshot_changes`). One level only; older snapshots
/// of a list have none, like a pruned snapshot.
struct View {
    repository: String,
    membership: String,
    /// The refresh to undo to get the snapshot's list.
    undo: Option<String>,
}

/// Resolve `snapshot` to its file list. Call inside one read transaction
/// with whatever reads the list, so a refresh in between cannot split them.
fn resolve_view(conn: &Connection, snapshot: &str) -> Result<Option<View>, StoreError> {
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
    fn members(&self) -> (&'static str, Vec<String>) {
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
fn read_tx(conn: &Connection) -> Result<Option<rusqlite::Transaction<'_>>, StoreError> {
    conn.is_autocommit()
        .then(|| conn.unchecked_transaction())
        .transpose()
        .map_err(backend)
}

fn require_running(tx: &Transaction<'_>, snapshot: &str, repo: &str) -> Result<(), StoreError> {
    let status: Option<String> = tx
        .query_row(
            "SELECT status FROM index_snapshots WHERE id = ?1 AND repository_id = ?2",
            params![snapshot, repo],
            |r| r.get(0),
        )
        .optional()
        .map_err(backend)?;
    if status.as_deref() != Some("running") {
        return Err(corrupt(format!(
            "snapshot {snapshot} is {status:?}, expected running"
        )));
    }
    Ok(())
}

/// Mark the snapshot complete and make it current. Returns the snapshot that
/// was current and whether the repository belongs in the full-text index.
fn make_current(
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

/// File ids selected by `sql`.
fn ids(
    tx: &Transaction<'_>,
    sql: &str,
    args: impl rusqlite::Params,
) -> Result<Vec<i64>, StoreError> {
    let mut stmt = tx.prepare_cached(sql).map_err(backend)?;
    let rows = stmt.query_map(args, |r| r.get(0)).map_err(backend)?;
    rows.collect::<Result<_, _>>().map_err(backend)
}

/// Up to this many paths are looked up one by one.
const PATH_LOOKUPS: usize = 5_000;

/// Finished snapshots kept per repository (with their jobs) for history.
pub const SNAPSHOT_HISTORY: i64 = 20;

/// Drop finished snapshots beyond the most recent [`SNAPSHOT_HISTORY`] that
/// no stored file version or symbol names as its origin, and that own no
/// file list: a list is stored under its first snapshot's id, and deleting
/// that snapshot would cascade to the rows of a list later refreshes still
/// use. Re-indexing after
/// every edit would otherwise grow these tables without bound.
fn prune_history(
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

/// Record a new running snapshot and job; any other `running` snapshot of
/// the repository is marked `interrupted` (its process died). `shares` is the
/// list a refresh takes over and the snapshot it starts from; a full run owns
/// its list.
fn begin_in(
    tx: &Transaction<'_>,
    s: &NewSnapshot,
    shares: Option<(&str, &str)>,
) -> Result<(), StoreError> {
    let repo = s.repository_id.as_str();
    tx.execute(
        "UPDATE index_snapshots SET status = 'interrupted', completed_at = ?2,
             error = 'process ended before the snapshot completed'
         WHERE repository_id = ?1 AND status = 'running'",
        params![repo, s.started_at.to_rfc3339()],
    )
    .map_err(backend)?;
    tx.execute(
        "UPDATE index_jobs SET status = 'interrupted', finished_at = ?2
         WHERE repository_id = ?1 AND status = 'running'",
        params![repo, s.started_at.to_rfc3339()],
    )
    .map_err(backend)?;
    let (membership, from) = match shares {
        Some((membership, from)) => (membership.to_owned(), Some(from)),
        None => (s.id.to_string(), None),
    };
    tx.execute(
        "INSERT INTO index_snapshots (id, repository_id, commit_sha, branch, dirty, status,
             parser_version, started_at, membership_id, refreshed_from)
         VALUES (?1, ?2, ?3, ?4, ?5, 'running', ?6, ?7, ?8, ?9)",
        params![
            s.id.to_string(),
            repo,
            s.commit_sha,
            s.branch,
            s.dirty,
            s.parser_version,
            s.started_at.to_rfc3339(),
            membership,
            from,
        ],
    )
    .map_err(backend)?;
    tx.execute(
        "INSERT INTO index_jobs (id, repository_id, snapshot_id, status, full_rebuild, started_at)
         VALUES (?1, ?2, ?3, 'running', ?4, ?5)",
        params![
            s.job_id.to_string(),
            repo,
            s.id.to_string(),
            s.full_rebuild,
            s.started_at.to_rfc3339()
        ],
    )
    .map_err(backend)?;
    Ok(())
}

impl IndexStore for SqliteStore {
    fn begin_snapshot(&self, s: &NewSnapshot) -> Result<(), StoreError> {
        let tx = self.write_tx()?;
        begin_in(&tx, s, None)?;
        tx.commit().map_err(backend)
    }

    fn baseline(&self, repository: &RepositoryId) -> Result<Vec<BaselineFile>, StoreError> {
        // Current snapshot plus any snapshot started after it (interrupted or
        // abandoned work), newest first; first occurrence per path wins.
        baseline_rows(
            &self.conn,
            "WITH cur AS (
                 SELECT s.started_at FROM repositories r
                 JOIN index_snapshots s ON s.id = r.current_snapshot_id
                 WHERE r.id = ?1
             )
             SELECT f.id, f.path, f.content_hash, f.parser_version, sf.size_bytes,
                    sf.mtime_ns, f.status
             FROM index_snapshots s
             JOIN snapshot_files sf ON sf.snapshot_id = s.membership_id
             JOIN files f ON f.id = sf.file_id
             WHERE s.repository_id = ?1
               AND (s.id = (SELECT current_snapshot_id FROM repositories WHERE id = ?1)
                    OR s.started_at > COALESCE((SELECT started_at FROM cur), ''))
             ORDER BY s.started_at DESC, s.rowid DESC",
            [repository.as_str()],
        )
    }

    fn enqueue_refresh(
        &self,
        repository: &RepositoryId,
        paths: &[String],
    ) -> Result<(), StoreError> {
        let tx = self.write_tx()?;
        let now = Timestamp::now().to_rfc3339();
        for path in paths {
            tx.prepare_cached(
                "INSERT OR REPLACE INTO index_refresh_queue (repository_id, path, queued_at)
                 VALUES (?1, ?2, ?3)",
            )
            .map_err(backend)?
            .execute(params![repository.as_str(), path, now])
            .map_err(backend)?;
        }
        tx.commit().map_err(backend)
    }

    fn queued_refresh(
        &self,
        repository: &RepositoryId,
        limit: u32,
    ) -> Result<Vec<(i64, String)>, StoreError> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT id, path FROM index_refresh_queue WHERE repository_id = ?1
                 ORDER BY id LIMIT ?2",
            )
            .map_err(backend)?;
        let rows = stmt
            .query_map(params![repository.as_str(), limit], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .map_err(backend)?;
        rows.collect::<Result<_, _>>().map_err(backend)
    }

    fn dequeue_refresh(&self, ids: &[i64]) -> Result<(), StoreError> {
        let tx = self.write_tx()?;
        for id in ids {
            tx.prepare_cached("DELETE FROM index_refresh_queue WHERE id = ?1")
                .map_err(backend)?
                .execute([id])
                .map_err(backend)?;
        }
        tx.commit().map_err(backend)
    }

    fn dequeue_refresh_through(
        &self,
        repository: &RepositoryId,
        max_id: i64,
    ) -> Result<u64, StoreError> {
        self.conn
            .execute(
                "DELETE FROM index_refresh_queue WHERE repository_id = ?1 AND id <= ?2",
                params![repository.as_str(), max_id],
            )
            .map(|n| n as u64)
            .map_err(backend)
    }

    fn queued_refresh_counts(&self) -> Result<Vec<(RepositoryId, u64)>, StoreError> {
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT repository_id, COUNT(*) FROM index_refresh_queue
                 GROUP BY repository_id ORDER BY repository_id",
            )
            .map_err(backend)?;
        let rows = stmt
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
            .map_err(backend)?;
        let mut out = Vec::new();
        for row in rows {
            let (id, n) = row.map_err(backend)?;
            let id = RepositoryId::new(id).map_err(|e| corrupt(e.to_string()))?;
            out.push((id, to_u64(n)));
        }
        Ok(out)
    }

    fn previous_snapshot(
        &self,
        repository: &RepositoryId,
    ) -> Result<Option<SnapshotSummary>, StoreError> {
        // One read transaction: a refresh in between would move "current".
        let _read = read_tx(&self.conn)?;
        // A refresh's previous snapshot is the one it started from (its file
        // list is rebuilt from the journal); after a full run it is the
        // snapshot that was current before.
        let from: Option<String> = self
            .conn
            .prepare_cached(
                "SELECT s.refreshed_from FROM repositories r
                 JOIN index_snapshots s ON s.id = r.current_snapshot_id
                 WHERE r.id = ?1",
            )
            .map_err(backend)?
            .query_row([repository.as_str()], |r| r.get(0))
            .optional()
            .map_err(backend)?
            .flatten();
        if let Some(from) = from {
            return query_snapshot(&self.conn, "id = ?1 AND status = 'complete'", &from);
        }
        query_snapshot(
            &self.conn,
            "repository_id = ?1 AND status = 'complete'
               AND id IS NOT (SELECT current_snapshot_id FROM repositories WHERE id = ?1)
             ORDER BY completed_at DESC, rowid DESC LIMIT 1",
            repository.as_str(),
        )
    }

    fn snapshot_versions(&self, snapshot: &Uid) -> Result<Vec<BaselineFile>, StoreError> {
        let _read = read_tx(&self.conn)?;
        let Some(view) = resolve_view(&self.conn, &snapshot.to_string())? else {
            return Ok(Vec::new());
        };
        let (members, args) = view.members();
        baseline_rows(
            &self.conn,
            &format!(
                "SELECT f.id, f.path, f.content_hash, f.parser_version, m.size_bytes,
                        m.mtime_ns, f.status
                 FROM ({members}) m JOIN files f ON f.id = m.file_id
                 ORDER BY f.path"
            ),
            rusqlite::params_from_iter(args),
        )
    }

    fn current_versions_of(
        &self,
        repository: &RepositoryId,
        paths: &[String],
    ) -> Result<Vec<BaselineFile>, StoreError> {
        let mut out = Vec::new();
        for path in paths {
            // CROSS JOIN fixes the order: find the path's versions by index,
            // then see which one the current snapshot holds.
            out.extend(baseline_rows(
                &self.conn,
                "SELECT f.id, f.path, f.content_hash, f.parser_version, sf.size_bytes,
                        sf.mtime_ns, f.status
                 FROM repositories r
                 CROSS JOIN index_snapshots s ON s.id = r.current_snapshot_id
                 CROSS JOIN files f ON f.repository_id = r.id AND f.path = ?2
                 CROSS JOIN snapshot_files sf
                     ON sf.snapshot_id = s.membership_id AND sf.file_id = f.id
                 WHERE r.id = ?1",
                params![repository.as_str(), path],
            )?);
        }
        Ok(out)
    }

    fn versions_to_check(
        &self,
        repository: &RepositoryId,
        paths: &[String],
    ) -> Result<Vec<BaselineFile>, StoreError> {
        let mut out = baseline_rows(
            &self.conn,
            "SELECT f.id, f.path, f.content_hash, f.parser_version, sf.size_bytes,
                    sf.mtime_ns, f.status
             FROM repositories r
             CROSS JOIN index_snapshots s ON s.id = r.current_snapshot_id
             CROSS JOIN snapshot_files sf
                 ON sf.snapshot_id = s.membership_id AND sf.unverified = 1
             CROSS JOIN files f ON f.id = sf.file_id
             WHERE r.id = ?1",
            [repository.as_str()],
        )?;
        let have: std::collections::HashSet<String> = out.iter().map(|b| b.path.clone()).collect();
        let wanted: std::collections::BTreeSet<&String> =
            paths.iter().filter(|p| !have.contains(*p)).collect();
        // Many paths (a sparse checkout flags most of the tree): one pass
        // over the snapshot is cheaper than a lookup each.
        if wanted.len() > PATH_LOOKUPS {
            out.extend(
                self.current_versions_unordered(repository)?
                    .into_iter()
                    .filter(|b| wanted.contains(&b.path)),
            );
        } else {
            let wanted: Vec<String> = wanted.into_iter().cloned().collect();
            out.extend(self.current_versions_of(repository, &wanted)?);
        }
        Ok(out)
    }

    fn current_versions(&self, repository: &RepositoryId) -> Result<Vec<BaselineFile>, StoreError> {
        baseline_rows(
            &self.conn,
            "SELECT f.id, f.path, f.content_hash, f.parser_version, sf.size_bytes,
                    sf.mtime_ns, f.status
             FROM repositories r
             JOIN index_snapshots s ON s.id = r.current_snapshot_id
             JOIN snapshot_files sf ON sf.snapshot_id = s.membership_id
             JOIN files f ON f.id = sf.file_id
             WHERE r.id = ?1
             ORDER BY f.path",
            [repository.as_str()],
        )
    }

    fn current_versions_unordered(
        &self,
        repository: &RepositoryId,
    ) -> Result<Vec<BaselineFile>, StoreError> {
        // No `ORDER BY` and no de-duplication: `complete_snapshot` and
        // `refresh` reject a snapshot with two versions of one path.
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT f.id, f.path, f.content_hash, f.parser_version, sf.size_bytes,
                        sf.mtime_ns, f.status
                 FROM repositories r
                 JOIN index_snapshots s ON s.id = r.current_snapshot_id
                 JOIN snapshot_files sf ON sf.snapshot_id = s.membership_id
                 JOIN files f ON f.id = sf.file_id
                 WHERE r.id = ?1",
            )
            .map_err(backend)?;
        let rows = stmt
            .query_map([repository.as_str()], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, Option<i64>>(5)?,
                    r.get::<_, String>(6)?,
                ))
            })
            .map_err(backend)?;
        let mut out = Vec::new();
        for row in rows {
            let (file_id, path, hash, pv, size, mtime, status) = row.map_err(backend)?;
            out.push(BaselineFile {
                file_id,
                path,
                content_hash: hash,
                parser_version: pv,
                size_bytes: to_u64(size),
                mtime_ns: mtime,
                status: parse_enum(&status, FileStatus::parse, "file status")?,
            });
        }
        Ok(out)
    }

    fn write_entries(&self, s: &NewSnapshot, entries: &[SnapshotEntry]) -> Result<(), StoreError> {
        let tx = self.write_tx()?;
        insert_entries(&tx, s, &s.id.to_string(), entries)?;
        tx.commit().map_err(backend)
    }

    fn complete_snapshot(
        &self,
        s: &NewSnapshot,
        counters: &IndexCounters,
    ) -> Result<SnapshotSummary, StoreError> {
        let tx = self.write_tx()?;
        let snapshot_id = s.id.to_string();
        let repo = s.repository_id.as_str();

        // Consistency checks before the snapshot may become current.
        require_running(&tx, &snapshot_id, repo)?;
        let (file_count, foreign, paths): (i64, i64, i64) = tx
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(f.repository_id <> ?2), 0), COUNT(DISTINCT f.path)
                 FROM snapshot_files sf JOIN files f ON f.id = sf.file_id
                 WHERE sf.snapshot_id = ?1",
                params![snapshot_id, repo],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(backend)?;
        if to_u64(file_count) != counters.seen {
            return Err(corrupt(format!(
                "snapshot has {file_count} files but {} were indexed",
                counters.seen
            )));
        }
        if foreign != 0 {
            return Err(corrupt("snapshot references files of another repository"));
        }
        if paths != file_count {
            return Err(corrupt("snapshot contains more than one version of a path"));
        }
        let symbol_count: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM snapshot_files sf JOIN symbols y ON y.file_id = sf.file_id
                 WHERE sf.snapshot_id = ?1",
                [&snapshot_id],
                |r| r.get(0),
            )
            .map_err(backend)?;

        let (previous, searchable) = make_current(&tx, s, counters, file_count, symbol_count)?;
        sync_search_rows(&tx, repo, if searchable { &snapshot_id } else { "" })?;

        // Prune: keep file lists only for the new and the previous current
        // snapshot (a list is stored under its first snapshot's id, which may
        // not be the previous snapshot's own id), drop the journals of
        // refreshes (the previous snapshot's list is whole now), then drop
        // file versions nothing references.
        let kept_list: Option<String> = match &previous {
            Some(p) => tx
                .query_row(
                    "SELECT membership_id FROM index_snapshots WHERE id = ?1",
                    [p],
                    |r| r.get(0),
                )
                .optional()
                .map_err(backend)?
                .flatten(),
            None => None,
        };
        tx.execute(
            "DELETE FROM snapshot_files WHERE snapshot_id IN (
                 SELECT id FROM index_snapshots
                 WHERE repository_id = ?1 AND id <> ?2 AND id IS NOT ?3)",
            params![repo, snapshot_id, kept_list],
        )
        .map_err(backend)?;
        tx.execute(
            "DELETE FROM snapshot_changes WHERE snapshot_id IN (
                 SELECT id FROM index_snapshots WHERE repository_id = ?1)",
            [repo],
        )
        .map_err(backend)?;
        tx.execute(
            "DELETE FROM files WHERE repository_id = ?1
               AND NOT EXISTS (SELECT 1 FROM snapshot_files sf WHERE sf.file_id = files.id)
               AND NOT EXISTS (SELECT 1 FROM snapshot_changes c WHERE c.file_id = files.id)",
            [repo],
        )
        .map_err(backend)?;
        prune_history(&tx, repo, &snapshot_id, previous.as_deref())?;
        tx.commit().map_err(backend)?;

        query_snapshot(&self.conn, "id = ?1", &snapshot_id)?
            .ok_or_else(|| corrupt("completed snapshot vanished"))
    }

    fn refresh(
        &self,
        s: &NewSnapshot,
        counters: &IndexCounters,
        base: &Uid,
        paths: &[String],
        entries: &[SnapshotEntry],
    ) -> Result<SnapshotSummary, StoreError> {
        // The whole refresh is one transaction: it either happens completely
        // or leaves the previous state untouched, so there is no copy of the
        // file list to fall back on and none is needed.
        let tx = self.write_tx()?;
        refresh_in(&tx, s, counters, base, paths, entries, true)?;
        tx.commit().map_err(backend)?;
        query_snapshot(&self.conn, "id = ?1", &s.id.to_string())?
            .ok_or_else(|| corrupt("completed snapshot vanished"))
    }

    fn refresh_walk(
        &self,
        s: &NewSnapshot,
        counters: &IndexCounters,
        base: &Uid,
        paths: &[String],
        entries: &[SnapshotEntry],
    ) -> Result<SnapshotSummary, StoreError> {
        let tx = self.write_tx()?;
        refresh_in(&tx, s, counters, base, paths, entries, false)?;
        tx.commit().map_err(backend)?;
        query_snapshot(&self.conn, "id = ?1", &s.id.to_string())?
            .ok_or_else(|| corrupt("completed snapshot vanished"))
    }

    fn abandon_snapshot(
        &self,
        s: &NewSnapshot,
        status: SnapshotStatus,
        error: Option<&str>,
        counters: &IndexCounters,
    ) -> Result<(), StoreError> {
        let tx = self.write_tx()?;
        let now = Timestamp::now().to_rfc3339();
        tx.execute(
            "UPDATE index_snapshots SET status = ?2, completed_at = ?3, error = ?4
             WHERE id = ?1 AND status = 'running'",
            params![s.id.to_string(), status.as_str(), now, error],
        )
        .map_err(backend)?;
        finish_job(&tx, s, status.as_str(), error, counters, &now)?;
        tx.commit().map_err(backend)
    }

    fn current_snapshot(
        &self,
        repository: &RepositoryId,
    ) -> Result<Option<SnapshotSummary>, StoreError> {
        query_snapshot(
            &self.conn,
            "id = (SELECT current_snapshot_id FROM repositories WHERE id = ?1)",
            repository.as_str(),
        )
    }

    fn latest_snapshot(
        &self,
        repository: &RepositoryId,
    ) -> Result<Option<SnapshotSummary>, StoreError> {
        query_snapshot(
            &self.conn,
            "repository_id = ?1 ORDER BY started_at DESC, rowid DESC LIMIT 1",
            repository.as_str(),
        )
    }

    fn coverage(&self, snapshot: &Uid) -> Result<Vec<LanguageCoverage>, StoreError> {
        let _read = read_tx(&self.conn)?;
        let Some(view) = resolve_view(&self.conn, &snapshot.to_string())? else {
            return Ok(Vec::new());
        };
        let (members, args) = view.members();
        let mut stmt = self
            .conn
            .prepare_cached(&format!(
                "SELECT f.language,
                        COUNT(*),
                        SUM(f.status IN ('parsed', 'parsed_with_errors')),
                        SUM(f.status = 'parsed_with_errors'),
                        SUM(f.status NOT IN ('parsed', 'parsed_with_errors')),
                        COALESCE(SUM((SELECT COUNT(*) FROM symbols y WHERE y.file_id = f.id)), 0)
                 FROM ({members}) m JOIN files f ON f.id = m.file_id
                 GROUP BY f.language ORDER BY COUNT(*) DESC, f.language"
            ))
            .map_err(backend)?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(args), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            })
            .map_err(backend)?;
        rows.map(|row| {
            let (lang, files, parsed, errors, skipped, symbols) = row.map_err(backend)?;
            Ok(LanguageCoverage {
                language: parse_enum(&lang, Language::parse, "language")?,
                files: to_u64(files),
                parsed: to_u64(parsed),
                with_errors: to_u64(errors),
                skipped: to_u64(skipped),
                symbols: to_u64(symbols),
            })
        })
        .collect()
    }

    fn snapshot_file(&self, snapshot: &Uid, path: &str) -> Result<Option<StoredFile>, StoreError> {
        // One read transaction: pruning by a concurrent index run or
        // maintenance, or a refresh, must not change the list between these
        // queries.
        let _read = read_tx(&self.conn)?;
        let Some(view) = resolve_view(&self.conn, &snapshot.to_string())? else {
            return Ok(None);
        };
        // Versions of the path first (index on repository and path), then
        // whether the list holds one: the list is never scanned. A version is
        // in the list when the shared rows hold it and the undone refresh did
        // not add it, or when that refresh removed it.
        let row = self
            .conn
            .prepare_cached(
                "SELECT f.id, f.language, f.status, f.content_hash,
                        COALESCE(sf.size_bytes, c.size_bytes), f.error
                 FROM files f
                 LEFT JOIN snapshot_files sf ON sf.snapshot_id = ?1 AND sf.file_id = f.id
                 LEFT JOIN snapshot_changes c ON c.snapshot_id = ?2 AND c.file_id = f.id
                 WHERE f.repository_id = ?3 AND f.path = ?4
                   AND ((sf.file_id IS NOT NULL AND c.op IS NOT 'added') OR c.op = 'removed')",
            )
            .map_err(backend)?
            .query_row(
                params![view.membership, view.undo, view.repository, path],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, i64>(4)?,
                        r.get::<_, Option<String>>(5)?,
                    ))
                },
            )
            .optional()
            .map_err(backend)?;
        let Some((file_id, lang, status, hash, size, error)) = row else {
            return Ok(None);
        };
        let mut extraction = Extraction {
            error_count: self
                .conn
                .query_row(
                    "SELECT error_count FROM files WHERE id = ?1",
                    [file_id],
                    |r| r.get(0),
                )
                .map_err(backend)?,
            ..Extraction::default()
        };

        let mut local: HashMap<i64, u32> = HashMap::new();
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT id, parent_symbol_id, name, qualified_name, kind, start_line, end_line,
                        signature, content_hash, extraction_method, confidence, metadata_json
                 FROM symbols WHERE file_id = ?1 ORDER BY id",
            )
            .map_err(backend)?;
        let mut rows = stmt.query([file_id]).map_err(backend)?;
        while let Some(r) = rows.next().map_err(backend)? {
            let id: i64 = r.get(0).map_err(backend)?;
            let parent: Option<i64> = r.get(1).map_err(backend)?;
            let local_id = u32::try_from(extraction.symbols.len()).unwrap_or(u32::MAX);
            local.insert(id, local_id);
            let kind: String = r.get(4).map_err(backend)?;
            let method: String = r.get(9).map_err(backend)?;
            let metadata: Option<String> = r.get(11).map_err(backend)?;
            extraction.symbols.push(ExtractedSymbol {
                local_id,
                parent: parent.and_then(|p| local.get(&p).copied()),
                name: r.get(2).map_err(backend)?,
                qualified_name: r.get(3).map_err(backend)?,
                kind: parse_enum(&kind, SymbolKind::parse, "symbol kind")?,
                start_line: r.get(5).map_err(backend)?,
                end_line: r.get(6).map_err(backend)?,
                signature: r.get(7).map_err(backend)?,
                content_hash: r.get(8).map_err(backend)?,
                method: parse_enum(&method, ExtractionMethod::parse, "extraction method")?,
                confidence: r.get(10).map_err(backend)?,
                metadata: metadata
                    .map(|m| serde_json::from_str(&m).map_err(corrupt))
                    .transpose()?
                    .unwrap_or(serde_json::Value::Null),
            });
        }
        drop(rows);

        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT specifier, kind, type_only, bindings_json, line, extraction_method, confidence
                 FROM file_imports WHERE file_id = ?1 ORDER BY id",
            )
            .map_err(backend)?;
        let mut rows = stmt.query([file_id]).map_err(backend)?;
        while let Some(r) = rows.next().map_err(backend)? {
            let kind: String = r.get(1).map_err(backend)?;
            let bindings_json: String = r.get(3).map_err(backend)?;
            let method: String = r.get(5).map_err(backend)?;
            let pairs: Vec<(String, String)> =
                serde_json::from_str(&bindings_json).map_err(corrupt)?;
            extraction.imports.push(ExtractedImport {
                specifier: r.get(0).map_err(backend)?,
                kind: parse_enum(&kind, ImportKind::parse, "import kind")?,
                type_only: r.get(2).map_err(backend)?,
                bindings: pairs
                    .into_iter()
                    .map(|(imported, local)| ImportBinding { imported, local })
                    .collect(),
                line: r.get(4).map_err(backend)?,
                method: parse_enum(&method, ExtractionMethod::parse, "extraction method")?,
                confidence: r.get(6).map_err(backend)?,
            });
        }
        drop(rows);

        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT name, local_name, kind, source, line, extraction_method, confidence
                 FROM file_exports WHERE file_id = ?1 ORDER BY id",
            )
            .map_err(backend)?;
        let mut rows = stmt.query([file_id]).map_err(backend)?;
        while let Some(r) = rows.next().map_err(backend)? {
            let kind: String = r.get(2).map_err(backend)?;
            let method: String = r.get(5).map_err(backend)?;
            extraction.exports.push(ExtractedExport {
                name: r.get(0).map_err(backend)?,
                local_name: r.get(1).map_err(backend)?,
                kind: parse_enum(&kind, ExportKind::parse, "export kind")?,
                source: r.get(3).map_err(backend)?,
                line: r.get(4).map_err(backend)?,
                method: parse_enum(&method, ExtractionMethod::parse, "extraction method")?,
                confidence: r.get(6).map_err(backend)?,
            });
        }

        drop(rows);
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT http_method, pattern, client, line, extraction_method, confidence
                 FROM file_api_calls WHERE file_id = ?1 ORDER BY id",
            )
            .map_err(backend)?;
        let mut rows = stmt.query([file_id]).map_err(backend)?;
        while let Some(r) = rows.next().map_err(backend)? {
            let method: String = r.get(4).map_err(backend)?;
            extraction.api_calls.push(ExtractedApiCall {
                http_method: r.get(0).map_err(backend)?,
                pattern: r.get(1).map_err(backend)?,
                client: r.get(2).map_err(backend)?,
                line: r.get(3).map_err(backend)?,
                method: parse_enum(&method, ExtractionMethod::parse, "extraction method")?,
                confidence: r.get(5).map_err(backend)?,
            });
        }

        drop(rows);
        let mut stmt = self
            .conn
            .prepare_cached(
                "SELECT caller_symbol_id, callee, receiver, line
                 FROM symbol_calls WHERE file_id = ?1 ORDER BY id",
            )
            .map_err(backend)?;
        let mut rows = stmt.query([file_id]).map_err(backend)?;
        while let Some(r) = rows.next().map_err(backend)? {
            let caller: Option<i64> = r.get(0).map_err(backend)?;
            extraction.calls.push(ExtractedCall {
                caller: caller.and_then(|id| local.get(&id).copied()),
                name: r.get(1).map_err(backend)?,
                receiver: r.get(2).map_err(backend)?,
                line: r.get(3).map_err(backend)?,
            });
        }

        Ok(Some(StoredFile {
            path: path.to_owned(),
            language: parse_enum(&lang, Language::parse, "language")?,
            status: parse_enum(&status, FileStatus::parse, "file status")?,
            content_hash: hash,
            size_bytes: to_u64(size),
            error,
            extraction,
        }))
    }

    fn snapshot_paths(&self, snapshot: &Uid) -> Result<Vec<String>, StoreError> {
        let _read = read_tx(&self.conn)?;
        let Some(view) = resolve_view(&self.conn, &snapshot.to_string())? else {
            return Ok(Vec::new());
        };
        let (members, args) = view.members();
        let mut stmt = self
            .conn
            .prepare_cached(&format!(
                "SELECT f.path FROM ({members}) m JOIN files f ON f.id = m.file_id
                 ORDER BY f.path"
            ))
            .map_err(backend)?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(args), |r| r.get(0))
            .map_err(backend)?;
        rows.collect::<Result<_, _>>().map_err(backend)
    }
}

/// A row of a file list: `(file id, mtime, size)`.
type ListRow = (i64, Option<i64>, i64);

/// File versions of `path` in the file list `membership`, with the row
/// each has there.
fn list_versions_of(
    tx: &Transaction<'_>,
    repo: &str,
    membership: &str,
    path: &str,
) -> Result<Vec<ListRow>, StoreError> {
    let mut stmt = tx
        .prepare_cached(
            "SELECT f.id, sf.mtime_ns, sf.size_bytes FROM files f
             CROSS JOIN snapshot_files sf ON sf.snapshot_id = ?3 AND sf.file_id = f.id
             WHERE f.repository_id = ?1 AND f.path = ?2",
        )
        .map_err(backend)?;
    let rows = stmt
        .query_map(params![repo, path, membership], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .map_err(backend)?;
    rows.collect::<Result<_, _>>().map_err(backend)
}

/// The body of [`IndexStore::refresh`] and [`IndexStore::refresh_walk`] (which
/// is the only one to pass `same_commit = false`): change the current snapshot's file
/// list in place and make a new snapshot current, in the caller's
/// transaction. Every step reads or writes only the refreshed paths, the
/// versions they replaced, and the previous refresh's journal.
fn refresh_in(
    tx: &Transaction<'_>,
    s: &NewSnapshot,
    counters: &IndexCounters,
    base: &Uid,
    paths: &[String],
    entries: &[SnapshotEntry],
    same_commit: bool,
) -> Result<(), StoreError> {
    let repo = s.repository_id.as_str();
    let snapshot_id = s.id.to_string();
    let base_id = base.to_string();

    // A repeated path would record its changes twice (primary key of
    // `snapshot_changes`): take each path once, in order.
    let paths: Vec<String> = {
        let mut seen = std::collections::HashSet::new();
        paths
            .iter()
            .filter(|p| seen.insert(p.as_str()))
            .cloned()
            .collect()
    };
    let paths = paths.as_slice();

    // The state this refresh was computed from must still hold: `base` is
    // current, complete, and describes the commit and parser version that
    // `entries` were read for. (Data is read at the snapshot's commit, never
    // at `HEAD`: a refresh never changes the commit a snapshot describes.)
    type Base = (
        bool,
        String,
        Option<String>,
        Option<String>,
        String,
        i64,
        i64,
    );
    let base_row: Option<Base> = tx
        .query_row(
            "SELECT r.current_snapshot_id IS s.id, s.status, s.membership_id, s.commit_sha,
                    s.parser_version, s.file_count, s.symbol_count
             FROM index_snapshots s JOIN repositories r ON r.id = s.repository_id
             WHERE s.id = ?1 AND r.id = ?2",
            params![base_id, repo],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            },
        )
        .optional()
        .map_err(backend)?;
    let Some((current, status, membership, commit, parser, base_files, base_symbols)) = base_row
    else {
        return Err(corrupt("the refreshed snapshot does not exist"));
    };
    if !current || status != "complete" {
        return Err(corrupt("the refreshed snapshot is no longer current"));
    }
    if same_commit && commit != s.commit_sha {
        return Err(corrupt(
            "the repository's commit changed since the refresh was read",
        ));
    }
    if parser != s.parser_version {
        return Err(corrupt("the parser version changed during the refresh"));
    }
    let membership = membership.ok_or_else(|| corrupt("snapshot has no file list"))?;

    begin_in(tx, s, Some((&membership, &base_id)))?;

    // Versions the paths have now, and take them out of the list.
    let mut old: Vec<(&String, Vec<ListRow>)> = Vec::with_capacity(paths.len());
    for path in paths {
        let versions = list_versions_of(tx, repo, &membership, path)?;
        for (id, _, _) in &versions {
            tx.prepare_cached("DELETE FROM snapshot_files WHERE snapshot_id = ?1 AND file_id = ?2")
                .map_err(backend)?
                .execute(params![membership, id])
                .map_err(backend)?;
        }
        old.push((path, versions));
    }

    // Write the refreshed entries into the list; every entry must be a file
    // of this repository at one of the refreshed paths.
    let written = insert_entries(tx, s, &membership, entries)?;
    let wanted: std::collections::HashSet<&str> = paths.iter().map(String::as_str).collect();
    for id in &written {
        let (path, owner): (String, String) = tx
            .prepare_cached("SELECT path, repository_id FROM files WHERE id = ?1")
            .map_err(backend)?
            .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(backend)?;
        if owner != repo {
            return Err(corrupt("snapshot references files of another repository"));
        }
        if !wanted.contains(path.as_str()) {
            return Err(corrupt(format!(
                "refresh wrote `{path}`, which was not asked"
            )));
        }
    }

    // The differences: versions of `paths` in the list before and after.
    let (mut removed, mut added): (Vec<ListRow>, Vec<i64>) = (Vec::new(), Vec::new());
    for (path, before) in &old {
        let after: Vec<i64> = list_versions_of(tx, repo, &membership, path)?
            .into_iter()
            .map(|(id, _, _)| id)
            .collect();
        if after.len() > 1 {
            return Err(corrupt("snapshot contains more than one version of a path"));
        }
        let before_ids: Vec<i64> = before.iter().map(|(id, _, _)| *id).collect();
        if before_ids != after {
            removed.extend(before.iter().copied());
            added.extend(after);
        }
    }
    let count = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
    let file_count = base_files - count(removed.len()) + count(added.len());
    if to_u64(file_count) != counters.seen {
        return Err(corrupt(format!(
            "snapshot has {file_count} files but {} were indexed",
            counters.seen
        )));
    }
    let removed_ids = id_list(&removed.iter().map(|(id, _, _)| *id).collect::<Vec<_>>());
    let added_ids = id_list(&added);
    let symbols = |list: &str| -> Result<i64, StoreError> {
        tx.query_row(
            "SELECT COUNT(*) FROM symbols
             WHERE file_id IN (SELECT value FROM json_each(?1))",
            [list],
            |r| r.get(0),
        )
        .map_err(backend)
    };
    let symbol_count = base_symbols - symbols(&removed_ids)? + symbols(&added_ids)?;

    // The journal holds the last refresh only: this one replaces the base's,
    // so a snapshot older than `base` has no list (as when it was pruned).
    let released = ids(
        tx,
        "SELECT file_id FROM snapshot_changes WHERE snapshot_id = ?1",
        [&base_id],
    )?;
    tx.execute(
        "DELETE FROM snapshot_changes WHERE snapshot_id = ?1",
        [&base_id],
    )
    .map_err(backend)?;
    for (id, mtime, size) in &removed {
        tx.prepare_cached(
            "INSERT INTO snapshot_changes (snapshot_id, file_id, op, mtime_ns, size_bytes)
             VALUES (?1, ?2, 'removed', ?3, ?4)",
        )
        .map_err(backend)?
        .execute(params![snapshot_id, id, mtime, size])
        .map_err(backend)?;
    }
    for id in &added {
        tx.prepare_cached(
            "INSERT INTO snapshot_changes (snapshot_id, file_id, op) VALUES (?1, ?2, 'added')",
        )
        .map_err(backend)?
        .execute(params![snapshot_id, id])
        .map_err(backend)?;
    }

    let (_, searchable) = make_current(tx, s, counters, file_count, symbol_count)?;
    if searchable {
        remove_search_rows(tx, "SELECT value FROM json_each(?1)", [&removed_ids])?;
        add_search_rows(
            tx,
            "SELECT value FROM json_each(?1)
             WHERE value NOT IN (SELECT file_id FROM search_current)",
            [&added_ids],
        )?;
    } else {
        // Not searchable: nothing may stay in the full-text tables. Scanning
        // them is only needed when rows remain (the repository is indexed).
        let has_rows: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM search_current WHERE repository_id = ?1)",
                [repo],
                |r| r.get(0),
            )
            .map_err(backend)?;
        if has_rows {
            sync_search_rows(tx, repo, "")?;
        }
    }

    // File versions only the previous refresh's journal kept are no longer
    // needed; nothing else can have lost its last reference.
    tx.execute(
        "DELETE FROM files WHERE id IN (SELECT value FROM json_each(?1))
           AND NOT EXISTS (SELECT 1 FROM snapshot_files sf WHERE sf.file_id = files.id)
           AND NOT EXISTS (SELECT 1 FROM snapshot_changes c WHERE c.file_id = files.id)",
        [id_list(&released)],
    )
    .map_err(backend)?;
    prune_history(tx, repo, &snapshot_id, Some(&base_id))?;
    Ok(())
}

fn finish_job(
    tx: &Transaction<'_>,
    s: &NewSnapshot,
    status: &str,
    error: Option<&str>,
    c: &IndexCounters,
    now: &str,
) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE index_jobs SET status = ?2, finished_at = ?3, files_seen = ?4, files_parsed = ?5,
             files_reused = ?6, files_deleted = ?7, files_skipped = ?8, error = ?9
         WHERE id = ?1",
        params![
            s.job_id.to_string(),
            status,
            now,
            to_i64(c.seen),
            to_i64(c.parsed),
            to_i64(c.reused),
            to_i64(c.deleted),
            to_i64(c.skipped),
            error
        ],
    )
    .map_err(backend)?;
    Ok(())
}

#[cfg(test)]
#[path = "index_store_tests.rs"]
mod tests;
