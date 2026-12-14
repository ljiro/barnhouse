//! Full-text rows: terms stored per file version, and the current-only rule (ADR 0034).

use barnhouse_domain::Extraction;
use barnhouse_domain::ports::StoreError;
use rusqlite::{Transaction, params};

use crate::store::backend;

/// Store the file version's search terms (path, symbol names, body terms).
/// They enter the full-text index only while the version is current
/// ([`sync_search_rows`]).
pub(super) fn insert_terms(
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
pub(super) fn remove_search_rows(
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
pub(super) fn add_search_rows(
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
