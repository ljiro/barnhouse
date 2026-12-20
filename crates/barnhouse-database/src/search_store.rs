//! SQLite implementation of [`SearchStore`]: FTS5 (trigram) symbol and path
//! search restricted to current snapshots, plus current-snapshot listings.

use barnhouse_domain::ports::{SearchStore, StoreError};
use barnhouse_domain::search::{
    ApiCallRow, CallRow, ContentHit, ContentQuery, EndpointRow, FileHit, ImportRow, SnapshotRef,
    StoreSearch, SymbolHit,
};
use barnhouse_domain::{
    ExtractionMethod, FileStatus, ImportKind, Language, RepositoryId, SymbolKind,
};
use rusqlite::types::Value;
use rusqlite::{Row, params_from_iter};

use crate::store::{SqliteStore, backend, retry_schema_change};

/// The trigram tokenizer needs at least this many characters per term.
const MIN_FTS_TERM: usize = 3;

/// Content search ranks at most this many best-scoring current files (in the
/// requested repositories) before the final sort and limit; it bounds the
/// work for very common terms.
const CONTENT_CANDIDATES: usize = 5000;

/// Rows of every repository's current snapshot. The full-text tables hold
/// current file versions of registered repositories only (migration 0014),
/// but this join still supplies the snapshot columns and keeps unregistered
/// repositories out of the tables that are not full-text (e.g. `files`).
const CURRENT: &str = "JOIN snapshot_files sf ON sf.file_id = f.id
     JOIN repositories r ON r.current_membership_id = sf.snapshot_id AND r.status <> 'unregistered'
     JOIN index_snapshots s ON s.id = r.current_snapshot_id";

const IMPORT_COLUMNS: &str = "f.path, i.specifier, i.kind, i.type_only, i.line, i.bindings_json";
const CALL_COLUMNS: &str = "f.path, c.line, y.qualified_name, c.callee, c.receiver";

fn import_row(row: &rusqlite::Row<'_>) -> Result<ImportRow, StoreError> {
    let kind: String = row.get(2).map_err(backend)?;
    Ok(ImportRow {
        path: row.get(0).map_err(backend)?,
        specifier: row.get(1).map_err(backend)?,
        kind: parse(&kind, ImportKind::parse, "import kind")?,
        type_only: row.get(3).map_err(backend)?,
        line: row.get(4).map_err(backend)?,
        bindings: parse_bindings(&row.get::<_, String>(5).map_err(backend)?),
    })
}

fn call_row(row: &rusqlite::Row<'_>) -> Result<CallRow, StoreError> {
    Ok(CallRow {
        path: row.get(0).map_err(backend)?,
        line: row.get(1).map_err(backend)?,
        caller: row.get(2).map_err(backend)?,
        callee: row.get(3).map_err(backend)?,
        receiver: row.get(4).map_err(backend)?,
    })
}

/// A JSON array of strings, for `json_each`.
fn json_list(values: &[String]) -> String {
    serde_json::Value::from(values.to_vec()).to_string()
}

fn corrupt(what: String) -> StoreError {
    StoreError::Corrupt(what)
}

fn parse<T>(value: &str, f: fn(&str) -> Option<T>, what: &str) -> Result<T, StoreError> {
    f(value).ok_or_else(|| corrupt(format!("{what} `{value}`")))
}

/// Quote a term for an FTS5 MATCH expression (no operators leak through).
fn fts_term(term: &str) -> String {
    format!("\"{}\"", term.replace('"', "\"\""))
}

/// Import bindings stored as `[[imported, local], …]`.
fn parse_bindings(json: &str) -> Vec<barnhouse_domain::ImportBinding> {
    serde_json::from_str::<Vec<(String, String)>>(json)
        .unwrap_or_default()
        .into_iter()
        .map(|(imported, local)| barnhouse_domain::ImportBinding { imported, local })
        .collect()
}

/// Shared WHERE fragments for scope filters. Appends parameters.
/// `repository_column` is the column the repository filter tests (`r.id`, or
/// `f.repository_id` where the snapshot join has not happened yet).
fn scope_filters(q: &StoreSearch, repository_column: &str, params: &mut Vec<Value>) -> String {
    let mut sql = String::new();
    if !q.repositories.is_empty() {
        sql.push_str(&format!(" AND {repository_column} IN ("));
        sql.push_str(&vec!["?"; q.repositories.len()].join(", "));
        sql.push(')');
        params.extend(
            q.repositories
                .iter()
                .map(|r| Value::Text(r.as_str().to_owned())),
        );
    }
    if !q.languages.is_empty() {
        sql.push_str(" AND f.language IN (");
        sql.push_str(&vec!["?"; q.languages.len()].join(", "));
        sql.push(')');
        params.extend(
            q.languages
                .iter()
                .map(|l| Value::Text(l.as_str().to_owned())),
        );
    }
    if let Some(prefix) = &q.path_prefix {
        sql.push_str(" AND substr(f.path, 1, length(?)) = ?");
        params.push(Value::Text(prefix.clone()));
        params.push(Value::Text(prefix.clone()));
    }
    sql
}

/// Split terms into FTS-capable ones and short ones (matched with `instr`).
fn split_terms(terms: &[String]) -> (Vec<&str>, Vec<&str>) {
    let terms = terms.iter().map(|t| t.trim()).filter(|t| !t.is_empty());
    terms.partition(|t| t.chars().count() >= MIN_FTS_TERM)
}

fn snapshot_ref(row: &Row<'_>, base: usize) -> Result<SnapshotRef, StoreError> {
    let repo: String = row.get(base).map_err(backend)?;
    let snap: String = row.get(base + 1).map_err(backend)?;
    Ok(SnapshotRef {
        repository_id: RepositoryId::new(repo).map_err(|e| corrupt(e.to_string()))?,
        snapshot_id: snap
            .parse::<barnhouse_shared::Uid>()
            .map_err(|e| corrupt(e.to_string()))?,
        commit_sha: row.get(base + 2).map_err(backend)?,
    })
}

const SYMBOL_COLUMNS: &str =
    "r.id, s.id, s.commit_sha, f.path, f.language, y.name, y.qualified_name,
     y.kind, y.start_line, y.end_line, y.signature, y.extraction_method, y.confidence";

fn symbol_hit(row: &Row<'_>) -> Result<SymbolHit, StoreError> {
    let language: String = row.get(4).map_err(backend)?;
    let kind: String = row.get(7).map_err(backend)?;
    let method: String = row.get(11).map_err(backend)?;
    Ok(SymbolHit {
        snapshot: snapshot_ref(row, 0)?,
        path: row.get(3).map_err(backend)?,
        language: parse(&language, Language::parse, "language")?,
        name: row.get(5).map_err(backend)?,
        qualified_name: row.get(6).map_err(backend)?,
        kind: parse(&kind, SymbolKind::parse, "symbol kind")?,
        start_line: row.get(8).map_err(backend)?,
        end_line: row.get(9).map_err(backend)?,
        signature: row.get(10).map_err(backend)?,
        method: parse(&method, ExtractionMethod::parse, "extraction method")?,
        confidence: row.get(12).map_err(backend)?,
    })
}

const FILE_COLUMNS: &str =
    "r.id, s.id, s.commit_sha, f.path, f.language, f.status, f.error, f.content_hash";

fn file_hit(row: &Row<'_>) -> Result<FileHit, StoreError> {
    let language: String = row.get(4).map_err(backend)?;
    let status: String = row.get(5).map_err(backend)?;
    Ok(FileHit {
        snapshot: snapshot_ref(row, 0)?,
        path: row.get(3).map_err(backend)?,
        language: parse(&language, Language::parse, "language")?,
        status: parse(&status, FileStatus::parse, "file status")?,
        error: row.get(6).map_err(backend)?,
        content_hash: row.get(7).map_err(backend)?,
    })
}

impl SqliteStore {
    fn collect<T>(
        &self,
        sql: &str,
        params: Vec<Value>,
        map: fn(&Row<'_>) -> Result<T, StoreError>,
    ) -> Result<Vec<T>, StoreError> {
        retry_schema_change(|| {
            let mut stmt = self.conn.prepare_cached(sql).map_err(backend)?;
            let mut rows = stmt
                .query(params_from_iter(params.iter()))
                .map_err(backend)?;
            let mut out = Vec::new();
            while let Some(row) = rows.next().map_err(backend)? {
                out.push(map(row)?);
            }
            Ok(out)
        })
    }
}

impl SearchStore for SqliteStore {
    fn search_symbols(&self, q: &StoreSearch) -> Result<Vec<SymbolHit>, StoreError> {
        let (long, short) = split_terms(&q.terms);
        let mut params = Vec::new();
        if long.is_empty() {
            // No full-text table to rely on: `symbols` also holds versions
            // kept for earlier snapshots, so the snapshot join filters.
            let mut sql = format!(
                "SELECT {SYMBOL_COLUMNS} FROM symbols y JOIN files f ON f.id = y.file_id
                 {CURRENT} WHERE 1 = 1"
            );
            for t in short {
                sql.push_str(" AND instr(lower(y.qualified_name), lower(?)) > 0");
                params.push(Value::Text(t.to_owned()));
            }
            if !q.kinds.is_empty() {
                sql.push_str(" AND y.kind IN (");
                sql.push_str(&vec!["?"; q.kinds.len()].join(", "));
                sql.push(')');
                params.extend(q.kinds.iter().map(|k| Value::Text(k.as_str().to_owned())));
            }
            sql.push_str(&scope_filters(q, "r.id", &mut params));
            // Ties are broken by location, not row id: row ids depend on the
            // indexing history, so an incremental index would order equal hits
            // differently from a fresh one.
            sql.push_str(
                " ORDER BY lower(y.name) = lower(?) DESC, length(y.qualified_name),
                    f.path, y.start_line, y.qualified_name, r.id
                  LIMIT ? OFFSET ?",
            );
            params.push(Value::Text(q.exact.clone()));
            params.push(Value::Integer(i64::from(q.limit)));
            params.push(Value::Integer(i64::from(q.offset)));
            return self.collect(&sql, params, symbol_hit);
        }
        // The full-text table holds current file versions of registered
        // repositories only (migration 0014), so the snapshot join filters
        // nothing: rank, limit and offset first, then join the snapshot
        // columns for the surviving rows. The ordering columns are repeated
        // outside because a join does not keep the order.
        params.push(Value::Text(q.exact.clone()));
        params.push(Value::Text(
            long.iter()
                .map(|t| fts_term(t))
                .collect::<Vec<_>>()
                .join(" "),
        ));
        let mut sql = "SELECT y.id AS yid, f.id AS fid, f.repository_id AS rid,
                lower(y.name) = lower(?) AS ex, bm25(symbols_search_fts) AS rk,
                length(y.qualified_name) AS ln, f.path AS p, y.start_line AS sl,
                y.qualified_name AS qn
             FROM symbols_search_fts JOIN symbols y ON y.id = symbols_search_fts.rowid
             JOIN files f ON f.id = y.file_id
             WHERE symbols_search_fts MATCH ?"
            .to_owned();
        for t in short {
            sql.push_str(" AND instr(lower(y.qualified_name), lower(?)) > 0");
            params.push(Value::Text(t.to_owned()));
        }
        if !q.kinds.is_empty() {
            sql.push_str(" AND y.kind IN (");
            sql.push_str(&vec!["?"; q.kinds.len()].join(", "));
            sql.push(')');
            params.extend(q.kinds.iter().map(|k| Value::Text(k.as_str().to_owned())));
        }
        sql.push_str(&scope_filters(q, "f.repository_id", &mut params));
        // Ties are broken by location, not row id (see above).
        sql.push_str(" ORDER BY ex DESC, rk, ln, p, sl, qn, rid LIMIT ? OFFSET ?");
        params.push(Value::Integer(i64::from(q.limit)));
        params.push(Value::Integer(i64::from(q.offset)));
        let sql = format!(
            "SELECT {SYMBOL_COLUMNS} FROM ({sql}) top
             CROSS JOIN symbols y ON y.id = top.yid
             CROSS JOIN files f ON f.id = top.fid {CURRENT}
             ORDER BY top.ex DESC, top.rk, top.ln, top.p, top.sl, top.qn, top.rid"
        );
        self.collect(&sql, params, symbol_hit)
    }

    fn search_files(&self, q: &StoreSearch) -> Result<Vec<FileHit>, StoreError> {
        let (long, short) = split_terms(&q.terms);
        let mut params = Vec::new();
        if long.is_empty() {
            let mut sql = format!("SELECT {FILE_COLUMNS} FROM files f {CURRENT} WHERE 1 = 1");
            for t in short {
                sql.push_str(" AND instr(lower(f.path), lower(?)) > 0");
                params.push(Value::Text(t.to_owned()));
            }
            sql.push_str(&scope_filters(q, "r.id", &mut params));
            sql.push_str(
                " ORDER BY lower(f.path) = lower(?) DESC, length(f.path), f.path, r.id
                  LIMIT ? OFFSET ?",
            );
            params.push(Value::Text(q.exact.clone()));
            params.push(Value::Integer(i64::from(q.limit)));
            params.push(Value::Integer(i64::from(q.offset)));
            return self.collect(&sql, params, file_hit);
        }
        // Limit before the snapshot join (see `search_symbols`).
        params.push(Value::Text(q.exact.clone()));
        params.push(Value::Text(
            long.iter()
                .map(|t| fts_term(t))
                .collect::<Vec<_>>()
                .join(" "),
        ));
        let mut sql = "SELECT f.id AS fid, f.repository_id AS rid,
                lower(f.path) = lower(?) AS ex, bm25(paths_search_fts) AS rk,
                length(f.path) AS ln, f.path AS p
             FROM paths_search_fts JOIN files f ON f.id = paths_search_fts.rowid
             WHERE paths_search_fts MATCH ?"
            .to_owned();
        for t in short {
            sql.push_str(" AND instr(lower(f.path), lower(?)) > 0");
            params.push(Value::Text(t.to_owned()));
        }
        sql.push_str(&scope_filters(q, "f.repository_id", &mut params));
        sql.push_str(" ORDER BY ex DESC, rk, ln, p, rid LIMIT ? OFFSET ?");
        params.push(Value::Integer(i64::from(q.limit)));
        params.push(Value::Integer(i64::from(q.offset)));
        let sql = format!(
            "SELECT {FILE_COLUMNS} FROM ({sql}) top
             CROSS JOIN files f ON f.id = top.fid {CURRENT}
             ORDER BY top.ex DESC, top.rk, top.ln, top.p, top.rid"
        );
        self.collect(&sql, params, file_hit)
    }

    fn lookup_symbol(
        &self,
        qualified_name: &str,
        repository: Option<&RepositoryId>,
    ) -> Result<Vec<SymbolHit>, StoreError> {
        let mut params = vec![Value::Text(qualified_name.to_owned())];
        let mut sql = format!(
            "SELECT {SYMBOL_COLUMNS} FROM symbols y JOIN files f ON f.id = y.file_id {CURRENT}
             WHERE y.qualified_name = ?"
        );
        if let Some(repo) = repository {
            sql.push_str(" AND r.id = ?");
            params.push(Value::Text(repo.as_str().to_owned()));
        }
        sql.push_str(" ORDER BY r.id, f.path, y.start_line LIMIT 200");
        self.collect(&sql, params, symbol_hit)
    }

    fn current_files(&self, repository: &RepositoryId) -> Result<Vec<FileHit>, StoreError> {
        let sql =
            format!("SELECT {FILE_COLUMNS} FROM files f {CURRENT} WHERE r.id = ? ORDER BY f.path");
        self.collect(
            &sql,
            vec![Value::Text(repository.as_str().to_owned())],
            file_hit,
        )
    }

    fn current_file(
        &self,
        repository: &RepositoryId,
        path: &str,
    ) -> Result<Option<FileHit>, StoreError> {
        let sql = format!(
            "SELECT {FILE_COLUMNS} FROM files f {CURRENT}
             WHERE f.repository_id = ?1 AND f.path = ?2 AND r.id = ?1 LIMIT 1"
        );
        let mut hits = self.collect(
            &sql,
            vec![
                Value::Text(repository.as_str().to_owned()),
                Value::Text(path.to_owned()),
            ],
            file_hit,
        )?;
        Ok(hits.pop())
    }

    fn current_imports(&self, repository: &RepositoryId) -> Result<Vec<ImportRow>, StoreError> {
        let sql = format!(
            "SELECT {IMPORT_COLUMNS}
             FROM files f {CURRENT} JOIN file_imports i ON i.file_id = f.id
             WHERE r.id = ? ORDER BY f.path, i.line, i.id"
        );
        self.collect(
            &sql,
            vec![Value::Text(repository.as_str().to_owned())],
            import_row,
        )
    }

    fn current_imports_binding(
        &self,
        repository: &RepositoryId,
        names: &[String],
    ) -> Result<Vec<ImportRow>, StoreError> {
        // A quoted name in the stored bindings: no row is decoded to find
        // the few that match.
        let sql = format!(
            "SELECT {IMPORT_COLUMNS}
             FROM file_imports i CROSS JOIN files f ON f.id = i.file_id {CURRENT}
             WHERE EXISTS (SELECT 1 FROM json_each(?1) n
                           WHERE instr(i.bindings_json, '\"' || n.value || '\"') > 0)
               AND r.id = ?2
             ORDER BY f.path, i.line, i.id"
        );
        self.collect(
            &sql,
            vec![
                Value::Text(json_list(names)),
                Value::Text(repository.as_str().to_owned()),
            ],
            import_row,
        )
    }

    fn current_imports_matching(
        &self,
        repository: &RepositoryId,
        importers: &[String],
        needles: &[String],
    ) -> Result<Vec<ImportRow>, StoreError> {
        // A relative import can mean a needle's file only through its last path
        // segment (`./stem`, `./stem.js`, `./stem/index`, or a directory named
        // like the needle), whose part before the first dot is the stored
        // `specifier_stem`; imports ending in `.`/`..` take their directory
        // from the importer and are always kept (stem `.`).
        let sql = format!(
            "WITH wanted (id) AS (
                 SELECT i.id FROM json_each(?1) p
                 CROSS JOIN files f ON f.repository_id = ?3 AND f.path = p.value
                 CROSS JOIN file_imports i ON i.file_id = f.id
                 UNION
                 SELECT i.id FROM json_each(?2) n
                 CROSS JOIN file_imports i
                     ON i.specifier_stem = substr(n.value, 1, instr(n.value || '.', '.') - 1)
                 UNION
                 SELECT i.id FROM file_imports i WHERE i.specifier_stem = '.'
             )
             SELECT {IMPORT_COLUMNS}
             FROM wanted w CROSS JOIN file_imports i ON i.id = w.id
             CROSS JOIN files f ON f.id = i.file_id {CURRENT}
             WHERE r.id = ?3 ORDER BY f.path, i.line, i.id"
        );
        self.collect(
            &sql,
            vec![
                Value::Text(json_list(importers)),
                Value::Text(json_list(needles)),
                Value::Text(repository.as_str().to_owned()),
            ],
            import_row,
        )
    }

    fn current_paths_among(
        &self,
        repository: &RepositoryId,
        paths: &[String],
    ) -> Result<Vec<String>, StoreError> {
        let sql = format!(
            "SELECT f.path FROM json_each(?1) p
             CROSS JOIN files f ON f.repository_id = ?2 AND f.path = p.value {CURRENT}
             WHERE r.id = ?2"
        );
        self.collect(
            &sql,
            vec![
                Value::Text(json_list(paths)),
                Value::Text(repository.as_str().to_owned()),
            ],
            |row| row.get(0).map_err(backend),
        )
    }

    fn search_content(&self, q: &ContentQuery) -> Result<Vec<ContentHit>, StoreError> {
        let terms: Vec<String> = q
            .terms
            .iter()
            .filter(|t| !t.trim().is_empty())
            .map(|t| fts_term(t))
            .collect();
        if terms.is_empty() || q.limit == 0 {
            return Ok(Vec::new());
        }
        // Path matches weigh most, then symbol names, then body terms. The
        // full-text table holds current file versions of registered
        // repositories only (migration 0014), so the candidate limit applies
        // before the snapshot join; the repository filter stays inside it so
        // other repositories cannot use up the candidates.
        let mut params = vec![Value::Text(terms.join(" OR "))];
        let mut inner = "SELECT f.id AS fid, f.repository_id AS rid,
                    bm25(file_terms_fts, 4.0, 2.0, 1.0) AS rk, f.path AS p
                 FROM file_terms_fts JOIN files f ON f.id = file_terms_fts.rowid
                 WHERE file_terms_fts MATCH ?"
            .to_owned();
        if !q.repositories.is_empty() {
            inner.push_str(&format!(
                " AND f.repository_id IN ({})",
                vec!["?"; q.repositories.len()].join(", ")
            ));
            params.extend(
                q.repositories
                    .iter()
                    .map(|r| Value::Text(r.as_str().to_owned())),
            );
        }
        // Equal scores are broken by path and repository, not row id, so the
        // same candidates survive the limit in incremental and fresh indexes.
        let sql = format!(
            "SELECT {FILE_COLUMNS}, -top.rk AS score
             FROM ({inner} ORDER BY rk, p, rid LIMIT {CONTENT_CANDIDATES}) top
             CROSS JOIN files f ON f.id = top.fid {CURRENT}
             ORDER BY score DESC, f.path, r.id LIMIT ?"
        );
        params.push(Value::Integer(i64::from(q.limit)));
        self.collect(&sql, params, |row| {
            Ok(ContentHit {
                file: file_hit(row)?,
                score: row.get(8).map_err(backend)?,
            })
        })
    }

    fn current_calls(&self, repository: &RepositoryId) -> Result<Vec<CallRow>, StoreError> {
        let sql = format!(
            "SELECT {CALL_COLUMNS}
             FROM files f {CURRENT} JOIN symbol_calls c ON c.file_id = f.id
             LEFT JOIN symbols y ON y.id = c.caller_symbol_id
             WHERE r.id = ? ORDER BY f.path, c.line, c.id"
        );
        self.collect(
            &sql,
            vec![Value::Text(repository.as_str().to_owned())],
            call_row,
        )
    }

    fn current_calls_named(
        &self,
        repository: &RepositoryId,
        names: &[String],
    ) -> Result<Vec<CallRow>, StoreError> {
        if names.is_empty() {
            return Ok(Vec::new());
        }
        let sql = format!(
            "SELECT {CALL_COLUMNS}
             FROM symbol_calls c CROSS JOIN files f ON f.id = c.file_id {CURRENT}
             LEFT JOIN symbols y ON y.id = c.caller_symbol_id
             WHERE c.callee IN (SELECT value FROM json_each(?1)) AND r.id = ?2
             ORDER BY f.path, c.line, c.id"
        );
        self.collect(
            &sql,
            vec![
                Value::Text(json_list(names)),
                Value::Text(repository.as_str().to_owned()),
            ],
            call_row,
        )
    }

    fn current_symbols(&self, repository: &RepositoryId) -> Result<Vec<SymbolHit>, StoreError> {
        let sql = format!(
            "SELECT {SYMBOL_COLUMNS} FROM symbols y JOIN files f ON f.id = y.file_id {CURRENT}
             WHERE r.id = ? ORDER BY f.path, y.start_line, y.id"
        );
        self.collect(
            &sql,
            vec![Value::Text(repository.as_str().to_owned())],
            symbol_hit,
        )
    }

    fn current_go_modules(
        &self,
        repository: &RepositoryId,
    ) -> Result<Vec<(String, String)>, StoreError> {
        // Filter the (few) files first, then reach symbols by `idx_symbols_file`.
        let sql = format!(
            "SELECT f.path, y.qualified_name
             FROM files f {CURRENT} CROSS JOIN symbols y ON y.file_id = f.id
             WHERE r.id = ? AND y.kind = 'module'
               AND (f.path = 'go.mod' OR substr(f.path, -7) = '/go.mod')
             ORDER BY f.path, y.start_line, y.id"
        );
        self.collect(
            &sql,
            vec![Value::Text(repository.as_str().to_owned())],
            |row| {
                Ok((
                    row.get::<_, String>(0).map_err(backend)?,
                    row.get::<_, String>(1).map_err(backend)?,
                ))
            },
        )
    }

    fn current_symbols_named(
        &self,
        repository: &RepositoryId,
        names: &[String],
    ) -> Result<Vec<SymbolHit>, StoreError> {
        let sql = format!(
            "SELECT {SYMBOL_COLUMNS}
             FROM symbols y CROSS JOIN files f ON f.id = y.file_id {CURRENT}
             WHERE y.name IN (SELECT value FROM json_each(?1)) AND r.id = ?2
             ORDER BY f.path, y.start_line, y.id"
        );
        self.collect(
            &sql,
            vec![
                Value::Text(json_list(names)),
                Value::Text(repository.as_str().to_owned()),
            ],
            symbol_hit,
        )
    }

    fn current_endpoints(&self, repository: &RepositoryId) -> Result<Vec<EndpointRow>, StoreError> {
        let sql = format!(
            "SELECT f.path, y.start_line, y.metadata_json
             FROM files f {CURRENT} JOIN symbols y ON y.file_id = f.id
             WHERE r.id = ? AND y.kind = 'api_endpoint' ORDER BY f.path, y.start_line"
        );
        let rows = self.collect(
            &sql,
            vec![Value::Text(repository.as_str().to_owned())],
            |row| {
                let meta: Option<String> = row.get(2).map_err(backend)?;
                Ok((
                    row.get::<_, String>(0).map_err(backend)?,
                    row.get::<_, u32>(1).map_err(backend)?,
                    meta,
                ))
            },
        )?;
        // Endpoints without a method and pattern in their metadata are skipped.
        Ok(rows
            .into_iter()
            .filter_map(|(path, line, meta)| {
                let m: serde_json::Value = serde_json::from_str(meta.as_deref()?).ok()?;
                Some(EndpointRow {
                    path,
                    line,
                    http_method: m.get("http_method")?.as_str()?.to_owned(),
                    pattern: m.get("route_pattern")?.as_str()?.to_owned(),
                })
            })
            .collect())
    }

    fn current_api_calls(&self, repository: &RepositoryId) -> Result<Vec<ApiCallRow>, StoreError> {
        let sql = format!(
            "SELECT f.path, a.line, a.http_method, a.pattern, a.client
             FROM files f {CURRENT} JOIN file_api_calls a ON a.file_id = f.id
             WHERE r.id = ? ORDER BY f.path, a.line"
        );
        self.collect(
            &sql,
            vec![Value::Text(repository.as_str().to_owned())],
            |row| {
                Ok(ApiCallRow {
                    path: row.get(0).map_err(backend)?,
                    line: row.get(1).map_err(backend)?,
                    http_method: row.get(2).map_err(backend)?,
                    pattern: row.get(3).map_err(backend)?,
                    client: row.get(4).map_err(backend)?,
                })
            },
        )
    }
}

#[cfg(test)]
#[path = "search_store_tests.rs"]
mod tests;
