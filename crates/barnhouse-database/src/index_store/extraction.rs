//! Writing a file version's extraction (symbols, imports, exports, calls).

use std::collections::HashMap;

use barnhouse_domain::ports::StoreError;
use barnhouse_domain::{Extraction, NewSnapshot};
use rusqlite::{Transaction, params};

use super::specifier_stem;
use crate::store::backend;

pub(super) fn insert_extraction(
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
