//! Typed views of codebase-memory-mcp `format: "json"` payloads.
//!
//! Shapes were read from codebase-memory-mcp source (v0.12.1, commit
//! `d5e39e5`); see `docs/integrations/codebase-memory.md`. Columns are looked
//! up by name, never by position, so added columns do not break parsing; a
//! missing required column is a [`BackendError::Contract`] error.

use barnhouse_domain::knowledge::{BackendError, BackendResult, EvidenceFreshness, SourceState};
use serde_json::Value;

fn contract(what: impl Into<String>) -> BackendError {
    BackendError::Contract(what.into())
}

/// A `{ "cols": [...], "rows": [[...]] }` table.
struct Table<'a> {
    cols: Vec<&'a str>,
    rows: &'a [Value],
}

impl<'a> Table<'a> {
    fn from(value: &'a Value, what: &str) -> BackendResult<Self> {
        let cols = value
            .get("cols")
            .and_then(Value::as_array)
            .ok_or_else(|| contract(format!("{what}: missing `cols`")))?
            .iter()
            .map(|c| {
                c.as_str()
                    .ok_or_else(|| contract(format!("{what}: non-string column")))
            })
            .collect::<BackendResult<Vec<_>>>()?;
        let rows = value
            .get("rows")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default();
        Ok(Self { cols, rows })
    }

    fn column(&self, name: &str, what: &str) -> BackendResult<usize> {
        self.cols
            .iter()
            .position(|c| *c == name)
            .ok_or_else(|| contract(format!("{what}: missing column `{name}`")))
    }

    fn optional_column(&self, name: &str) -> Option<usize> {
        self.cols.iter().position(|c| *c == name)
    }
}

fn cell(row: &Value, index: usize) -> Option<&Value> {
    row.as_array().and_then(|r| r.get(index))
}

fn cell_str(row: &Value, index: usize) -> Option<&str> {
    cell(row, index).and_then(Value::as_str)
}

/// One `search_graph` result.
#[derive(Debug, Clone, PartialEq)]
pub struct SearchRow {
    pub qualified_name: String,
    pub label: String,
    /// Repository-relative path.
    pub file: String,
    pub lines: Option<(u32, u32)>,
}

/// Parse `"12-30"` (empty when unknown).
fn parse_lines(raw: &str) -> Option<(u32, u32)> {
    let (a, b) = raw.split_once('-')?;
    let (a, b) = (a.trim().parse::<u32>().ok()?, b.trim().parse::<u32>().ok()?);
    (a > 0 && b >= a).then_some((a, b))
}

/// `search_graph` payload rows, in result order. Accepts both shapes the
/// tool emits: the flat BM25 table (`cols: [qn, label, file, lines, rank]`)
/// and the grouped structural table (`groups: [{qn_prefix, file, rows}]`
/// with `cols: [name, label, lines, ...]`).
pub fn search_rows(payload: &Value) -> BackendResult<(Vec<SearchRow>, Option<u64>, bool)> {
    let what = "search_graph";
    let mut out = Vec::new();
    if let Some(groups) = payload.get("groups").and_then(Value::as_array) {
        let cols = payload
            .get("cols")
            .and_then(Value::as_array)
            .ok_or_else(|| contract(format!("{what}: missing `cols`")))?;
        let pos = |name: &str| cols.iter().position(|c| c.as_str() == Some(name));
        let name = pos("name").ok_or_else(|| contract(format!("{what}: missing column `name`")))?;
        let (label, lines) = (pos("label"), pos("lines"));
        for group in groups {
            let prefix = group
                .get("qn_prefix")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let file = group
                .get("file")
                .and_then(Value::as_str)
                .ok_or_else(|| contract(format!("{what}: group without `file`")))?;
            for row in group
                .get("rows")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or_default()
            {
                let n = cell_str(row, name)
                    .ok_or_else(|| contract(format!("{what}: row without name")))?;
                if n.is_empty() || file.is_empty() {
                    continue;
                }
                out.push(SearchRow {
                    qualified_name: if prefix.is_empty() {
                        n.to_owned()
                    } else {
                        format!("{prefix}.{n}")
                    },
                    label: label
                        .and_then(|i| cell_str(row, i))
                        .unwrap_or_default()
                        .to_owned(),
                    file: file.to_owned(),
                    lines: lines.and_then(|i| cell_str(row, i)).and_then(parse_lines),
                });
            }
        }
    } else {
        let table = Table::from(payload, what)?;
        let (qn, file) = (table.column("qn", what)?, table.column("file", what)?);
        let (label, lines) = (
            table.optional_column("label"),
            table.optional_column("lines"),
        );
        for row in table.rows {
            let (Some(q), Some(f)) = (cell_str(row, qn), cell_str(row, file)) else {
                return Err(contract(format!("{what}: row without qn/file")));
            };
            if q.is_empty() || f.is_empty() {
                continue;
            }
            out.push(SearchRow {
                qualified_name: q.to_owned(),
                label: label
                    .and_then(|i| cell_str(row, i))
                    .unwrap_or_default()
                    .to_owned(),
                file: f.to_owned(),
                lines: lines.and_then(|i| cell_str(row, i)).and_then(parse_lines),
            });
        }
    }
    let total = payload.get("total").and_then(Value::as_u64);
    let has_more = payload
        .get("has_more")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    Ok((out, total, has_more))
}

/// A project known to codebase-memory-mcp.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub name: String,
    pub root_path: String,
}

/// `list_projects` payload: projects plus the next offset, if any.
pub fn projects(payload: &Value) -> BackendResult<(Vec<Project>, Option<u64>)> {
    let list = payload
        .get("projects")
        .and_then(Value::as_array)
        .ok_or_else(|| contract("list_projects: missing `projects`"))?;
    let projects = list
        .iter()
        .filter_map(|p| {
            Some(Project {
                name: p.get("name")?.as_str()?.to_owned(),
                root_path: p.get("root_path")?.as_str()?.to_owned(),
            })
        })
        .filter(|p| !p.name.is_empty() && !p.root_path.is_empty())
        .collect();
    let next = payload
        .get("has_more")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        .then(|| payload.get("next_offset").and_then(Value::as_u64))
        .flatten();
    Ok((projects, next))
}

/// What `index_status` says about a project.
#[derive(Debug, Clone, PartialEq)]
pub struct IndexStatus {
    /// `ready`, `empty`, `error`, `no_project`, ...
    pub status: String,
    pub nodes: u64,
    pub freshness: EvidenceFreshness,
    pub source_state: SourceState,
    pub detail: String,
}

/// Map `index_status` (with `verbose: true`) to Barnhouse freshness.
///
/// The verdict is codebase-memory's own: `current` → fresh; `stale` →
/// dirty when the only reason is uncommitted tracked changes, else stale;
/// anything else → unknown.
pub fn index_status(payload: &Value) -> BackendResult<IndexStatus> {
    let status = payload
        .get("status")
        .and_then(Value::as_str)
        .ok_or_else(|| contract("index_status: missing `status`"))?
        .to_owned();
    let nodes = payload.get("nodes").and_then(Value::as_u64).unwrap_or(0);
    let f = payload.get("freshness");
    let verdict = f
        .and_then(|f| f.get("verdict"))
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let reasons: Vec<&str> = f
        .and_then(|f| f.get("reasons"))
        .and_then(Value::as_array)
        .map(|r| r.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let freshness = match verdict {
        "current" => EvidenceFreshness::Fresh,
        "stale" if reasons.iter().all(|r| *r == "tracked_changes_present") => {
            EvidenceFreshness::Dirty
        }
        "stale" => EvidenceFreshness::Stale,
        _ => EvidenceFreshness::Unknown,
    };
    let sha = f
        .and_then(|f| f.get("indexed_checkout_sha"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let generation = f
        .and_then(|f| f.get("indexed_generation"))
        .and_then(Value::as_str)
        .or_else(|| payload.get("indexed_at").and_then(Value::as_str))
        .filter(|s| !s.is_empty());
    let source_state = match (sha, generation) {
        (Some(sha), _) => SourceState::Commit {
            sha: sha.to_owned(),
        },
        (None, Some(g)) => SourceState::Generation {
            value: g.to_owned(),
        },
        (None, None) => SourceState::Unknown,
    };
    let detail = if reasons.is_empty() {
        format!("codebase-memory: {status}, verdict {verdict}")
    } else {
        format!(
            "codebase-memory: {status}, verdict {verdict} ({})",
            reasons.join(", ")
        )
    };
    Ok(IndexStatus {
        status,
        nodes,
        freshness,
        source_state,
        detail,
    })
}

/// One node reached by `trace_path`.
#[derive(Debug, Clone, PartialEq)]
pub struct TraceRow {
    pub qualified_name: String,
    pub hop: u8,
    /// Resolution class: `lsp`, `language_rule`, `heuristic`, `unresolved`.
    pub strategy: Option<String>,
    pub confidence: Option<f64>,
}

/// Rows of one `trace_path` leg (`callees` or `callers`), plus whether the
/// leg was truncated.
pub fn trace_leg(payload: &Value, leg: &str) -> BackendResult<Vec<TraceRow>> {
    let Some(value) = payload.get(leg) else {
        return Ok(Vec::new());
    };
    let what = "trace_path";
    let cols = value
        .get("cols")
        .and_then(Value::as_array)
        .ok_or_else(|| contract(format!("{what}.{leg}: missing `cols`")))?;
    let pos = |name: &str| cols.iter().position(|c| c.as_str() == Some(name));
    let name = pos("name").ok_or_else(|| contract(format!("{what}.{leg}: missing `name`")))?;
    let hop = pos("hop").ok_or_else(|| contract(format!("{what}.{leg}: missing `hop`")))?;
    let (strategy, confidence) = (pos("strategy"), pos("confidence"));
    let groups = value
        .get("groups")
        .and_then(Value::as_array)
        .ok_or_else(|| contract(format!("{what}.{leg}: missing `groups`")))?;
    let mut out = Vec::new();
    for group in groups {
        let prefix = group
            .get("qn_prefix")
            .and_then(Value::as_str)
            .unwrap_or_default();
        for row in group
            .get("rows")
            .and_then(Value::as_array)
            .map(Vec::as_slice)
            .unwrap_or_default()
        {
            let Some(n) = cell_str(row, name) else {
                return Err(contract(format!("{what}.{leg}: row without name")));
            };
            let qualified_name = if prefix.is_empty() {
                n.to_owned()
            } else {
                format!("{prefix}.{n}")
            };
            out.push(TraceRow {
                qualified_name,
                hop: cell(row, hop)
                    .and_then(Value::as_u64)
                    .map_or(1, |h| h.min(u64::from(u8::MAX)) as u8),
                strategy: strategy
                    .and_then(|i| cell_str(row, i))
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned),
                confidence: confidence
                    .and_then(|i| cell(row, i))
                    .and_then(Value::as_f64)
                    .filter(|c| (0.0..=1.0).contains(c)),
            });
        }
    }
    Ok(out)
}

/// The qualified-name prefix codebase-memory-mcp gives symbols defined in
/// `rel_path` of `project`: the project, then the path segments with the
/// file extension removed, dropping a final `index` / `__init__` segment.
pub fn module_prefix(project: &str, rel_path: &str) -> String {
    let mut segments: Vec<&str> = vec![project];
    let path = rel_path.replace('\\', "/");
    let mut parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let stem;
    if let Some(last) = parts.pop() {
        stem = match last.rfind('.') {
            Some(i) if i > 0 => &last[..i],
            _ => last,
        };
        parts.push(stem);
    }
    segments.extend(parts);
    if segments.len() > 1 && matches!(segments.last(), Some(&"index") | Some(&"__init__")) {
        segments.pop();
    }
    segments.join(".")
}

/// The file-relative name (e.g. `UserService.list`) of a qualified name, or
/// `None` when it does not belong to `rel_path`.
pub fn local_name<'q>(qualified_name: &'q str, project: &str, rel_path: &str) -> Option<&'q str> {
    let prefix = module_prefix(project, rel_path);
    qualified_name
        .strip_prefix(prefix.as_str())?
        .strip_prefix('.')
        .filter(|rest| !rest.is_empty())
}

/// Parse `codebase-memory-mcp X.Y.Z` (or a bare `X.Y.Z`).
pub fn parse_version(output: &str) -> Option<(u32, u32, u32)> {
    let core = output
        .split_whitespace()
        .map(|t| t.trim_start_matches('v'))
        .find(|t| t.chars().next().is_some_and(|c| c.is_ascii_digit()))?;
    let core = core.split(['-', '+']).next()?;
    let mut it = core.split('.').map(|p| p.parse::<u32>().ok());
    Some((it.next()??, it.next()??, it.next().flatten().unwrap_or(0)))
}
