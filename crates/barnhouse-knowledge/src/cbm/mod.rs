//! Optional, read-only adapter for the user's own
//! [codebase-memory-mcp](https://github.com/DeusData/codebase-memory-mcp)
//! installation ("CBM").
//!
//! - **Never bundled, never installed.** The executable is the one the user
//!   configured (absolute path or `PATH`); Barnhouse only runs it.
//! - **Read-only.** Only the tools in [`transport::READ_ONLY_TOOLS`] are
//!   called. Barnhouse never indexes, deletes, writes ADRs, ingests traces,
//!   passes `persistence`, or touches agent configuration through CBM.
//! - **Bindings are discovered, not stored.** A Barnhouse repository is bound
//!   to the CBM project whose `root_path` is the same directory.
//! - **Honest provenance.** Search hits are observed definitions; call-graph
//!   steps carry CBM's own resolution class and confidence (LSP-resolved →
//!   derived, heuristic → inferred). Nothing is invented.
//!
//! Payload formats were verified against CBM source v0.12.1 (commit
//! `d5e39e5`); see `docs/integrations/codebase-memory.md`.

pub mod model;
pub mod transport;

use std::cell::{OnceCell, RefCell};
use std::collections::BTreeMap;
use std::path::Path;

use barnhouse_domain::knowledge::{
    BackendBinding, BackendDescriptor, BackendError, BackendFreshness, BackendHealth, BackendId,
    BackendResult, Capability, CapabilityInfo, DependencyTrace, Direction, EvidenceClass,
    EvidenceFreshness, EvidenceItem, ImpactAnalysis, ImpactRequest, KnowledgeBackend, Limits,
    MAX_PAGE_SIZE, MAX_TRACE_DEPTH, NodeRef, Page, RepositoryRef, SnippetSource, SourceState,
    SymbolLookup, SymbolQuery, SymbolSearch, TraceRequest, TraceStep, file_ref, symbol_ref,
};
use barnhouse_domain::repository::RepositoryId;
use barnhouse_shared::{CancelToken, Timestamp};
use serde_json::{Value, json};

use crate::native::{MAX_SNIPPET_LINES, check, truncate};
use transport::{CbmTransport, call_tool, is_not_indexed};

pub const CBM_BACKEND_ID: &str = "codebase-memory";
/// Oldest version whose payload formats were verified.
pub const MIN_VERSION: (u32, u32, u32) = (0, 12, 1);
/// The release series the payload formats were verified against.
pub const VERIFIED_SERIES: (u32, u32) = (0, 12);

const SEARCH_METHOD: &str = "codebase-memory index";
const LOOKUP_LIMIT: u32 = 50;
const PROJECT_PAGE: u64 = 500;
const MAX_PROJECT_PAGES: u64 = 20;

/// Where a symbol was seen: repository-relative path and line range.
type Location = (String, Option<(u32, u32)>);

/// Result of probing the executable once per process.
#[derive(Debug, Clone)]
struct Probe {
    version: String,
    health: BackendHealth,
}

/// The adapter. Generic over the transport so contract tests can replay
/// recorded payloads without a CBM installation.
pub struct CbmBackend<T: CbmTransport> {
    transport: T,
    repositories: Vec<RepositoryRef>,
    probe: OnceCell<Probe>,
    descriptor: OnceCell<BackendDescriptor>,
    bindings: OnceCell<Result<BTreeMap<RepositoryId, String>, String>>,
    freshness_cache: RefCell<BTreeMap<RepositoryId, BackendFreshness>>,
    /// Symbol reference → (path, lines) seen in this process, so snippets do
    /// not need another call.
    locations: RefCell<BTreeMap<String, Location>>,
}

impl<T: CbmTransport> std::fmt::Debug for CbmBackend<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CbmBackend")
            .field("repositories", &self.repositories)
            .field("probe", &self.probe.get())
            .finish_non_exhaustive()
    }
}

impl<T: CbmTransport> CbmBackend<T> {
    pub fn new(transport: T, repositories: Vec<RepositoryRef>) -> Self {
        Self {
            transport,
            repositories,
            probe: OnceCell::new(),
            descriptor: OnceCell::new(),
            bindings: OnceCell::new(),
            freshness_cache: RefCell::new(BTreeMap::new()),
            locations: RefCell::new(BTreeMap::new()),
        }
    }

    fn id() -> BackendId {
        BackendId::new(CBM_BACKEND_ID).unwrap_or_else(|_| unreachable!("valid slug"))
    }

    fn probe(&self) -> &Probe {
        self.probe.get_or_init(|| {
            let unusable = |reason: String| Probe {
                version: "unknown".into(),
                health: BackendHealth::Unavailable(reason),
            };
            let output = match self.transport.version(&CancelToken::new()) {
                Ok(o) => o,
                Err(BackendError::Unavailable(reason)) => return unusable(reason),
                Err(e) => return unusable(format!("codebase-memory-mcp is not usable: {e}")),
            };
            let Some(v) = model::parse_version(&output) else {
                return unusable(format!(
                    "unrecognized `--version` output: {}",
                    transport::bounded_message(&output)
                ));
            };
            let version = format!("{}.{}.{}", v.0, v.1, v.2);
            let (min, series) = (MIN_VERSION, VERIFIED_SERIES);
            let health = if v < min {
                BackendHealth::Unavailable(format!(
                    "codebase-memory-mcp {version} is older than the minimum supported {}.{}.{}",
                    min.0, min.1, min.2
                ))
            } else if (v.0, v.1) != series {
                BackendHealth::Degraded(format!(
                    "codebase-memory-mcp {version} is newer than the verified {}.{} series; \
                     responses are checked against the expected format",
                    series.0, series.1
                ))
            } else {
                BackendHealth::Available
            };
            Probe { version, health }
        })
    }

    fn bindings(&self) -> Result<&BTreeMap<RepositoryId, String>, BackendError> {
        self.bindings
            .get_or_init(|| self.discover_bindings().map_err(|e| e.to_string()))
            .as_ref()
            .map_err(|e| BackendError::Unavailable(format!("cannot list projects: {e}")))
    }

    fn discover_bindings(&self) -> BackendResult<BTreeMap<RepositoryId, String>> {
        if let BackendHealth::Unavailable(reason) = &self.probe().health {
            return Err(BackendError::Unavailable(reason.clone()));
        }
        let cancel = CancelToken::new();
        let mut projects = Vec::new();
        let mut offset = 0u64;
        for _ in 0..MAX_PROJECT_PAGES {
            let payload = call_tool(
                &self.transport,
                "list_projects",
                &json!({"format": "json", "limit": PROJECT_PAGE, "offset": offset}),
                &cancel,
            )?;
            let (page, next) = model::projects(&payload)?;
            projects.extend(page);
            match next {
                Some(n) if n > offset => offset = n,
                _ => break,
            }
        }
        let mut out = BTreeMap::new();
        for repo in &self.repositories {
            let root = canonical(&repo.root);
            let mut names: Vec<&str> = projects
                .iter()
                .filter(|p| canonical(Path::new(&p.root_path)) == root)
                .map(|p| p.name.as_str())
                .collect();
            names.sort_unstable();
            if let Some(name) = names.first() {
                out.insert(repo.id.clone(), (*name).to_owned());
            }
        }
        Ok(out)
    }

    fn repository(&self, id: &RepositoryId) -> BackendResult<&RepositoryRef> {
        self.repositories
            .iter()
            .find(|r| &r.id == id)
            .ok_or_else(|| BackendError::NotIndexed(id.clone()))
    }

    fn project(&self, id: &RepositoryId) -> BackendResult<String> {
        self.bindings()?
            .get(id)
            .cloned()
            .ok_or_else(|| BackendError::NotIndexed(id.clone()))
    }

    /// Repositories a request covers: the given ones (each must be bound),
    /// or every bound repository.
    fn targets(&self, requested: &[RepositoryId]) -> BackendResult<Vec<(RepositoryId, String)>> {
        if requested.is_empty() {
            return Ok(self
                .bindings()?
                .iter()
                .map(|(r, p)| (r.clone(), p.clone()))
                .collect());
        }
        requested
            .iter()
            .map(|r| Ok((r.clone(), self.project(r)?)))
            .collect()
    }

    fn call(
        &self,
        tool: &str,
        args: Value,
        repo: &RepositoryId,
        cancel: &CancelToken,
    ) -> BackendResult<Value> {
        check(cancel)?;
        call_tool(&self.transport, tool, &args, cancel).map_err(|e| {
            if is_not_indexed(&e) {
                BackendError::NotIndexed(repo.clone())
            } else {
                e
            }
        })
    }

    fn repo_freshness(&self, id: &RepositoryId) -> BackendFreshness {
        let repo = self.repository(id);
        repo.and_then(|r| self.freshness(r))
            .unwrap_or_else(|e| BackendFreshness {
                freshness: EvidenceFreshness::Unknown,
                source_state: SourceState::Unknown,
                detail: e.to_string(),
            })
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "takes more arguments than clippy allows; kept from the original allow"
    )]
    fn evidence(
        &self,
        repo: &RepositoryId,
        path: Option<String>,
        lines: Option<(u32, u32)>,
        native_ref: Option<String>,
        evidence: EvidenceClass,
        method: String,
        confidence: Option<f64>,
        summary: String,
    ) -> EvidenceItem {
        let f = self.repo_freshness(repo);
        EvidenceItem {
            backend: Self::id(),
            backend_version: self.probe().version.clone(),
            native_ref,
            repository_id: repo.clone(),
            path,
            lines,
            source_state: f.source_state,
            evidence,
            method,
            confidence,
            freshness: f.freshness,
            summary: truncate(summary),
        }
    }

    fn row_evidence(
        &self,
        repo: &RepositoryId,
        project: &str,
        row: &model::SearchRow,
    ) -> EvidenceItem {
        let local = model::local_name(&row.qualified_name, project, &row.file)
            .unwrap_or(&row.qualified_name);
        let reference = symbol_ref(repo, &row.file, local);
        self.locations
            .borrow_mut()
            .insert(reference.clone(), (row.file.clone(), row.lines));
        let kind = if row.label.is_empty() {
            "symbol".to_owned()
        } else {
            row.label.to_lowercase()
        };
        self.evidence(
            repo,
            Some(row.file.clone()),
            row.lines,
            Some(reference),
            EvidenceClass::Observed,
            SEARCH_METHOD.into(),
            None,
            format!("{kind} {local}"),
        )
    }

    /// Exact file-relative lookup within one repository.
    fn lookup_in(
        &self,
        repo: &RepositoryId,
        project: &str,
        qualified_name: &str,
        cancel: &CancelToken,
    ) -> BackendResult<Vec<EvidenceItem>> {
        let last = qualified_name.rsplit('.').next().unwrap_or(qualified_name);
        let payload = self.call(
            "search_graph",
            json!({
                "project": project,
                "name_pattern": format!("^{}$", regex_escape(last)),
                "limit": LOOKUP_LIMIT,
                "format": "json",
            }),
            repo,
            cancel,
        )?;
        let (rows, _, _) = model::search_rows(&payload)?;
        Ok(rows
            .iter()
            .filter(|r| {
                model::local_name(&r.qualified_name, project, &r.file) == Some(qualified_name)
            })
            .map(|r| self.row_evidence(repo, project, r))
            .collect())
    }

    /// One `trace_path` call from a symbol, as steps.
    fn trace_symbol(
        &self,
        start: &NodeRef,
        direction: Direction,
        depth: u8,
        relationships: &[String],
        limit: u32,
        cancel: &CancelToken,
    ) -> BackendResult<Page<TraceStep>> {
        let NodeRef::Symbol {
            repository_id,
            qualified_name,
            path,
        } = start
        else {
            // File and external targets are served by other backends.
            return Err(BackendError::Unsupported(Capability::DependencyTrace));
        };
        let project = self.project(repository_id)?;
        let function_name = match path {
            Some(p) => format!("{}.{qualified_name}", model::module_prefix(&project, p)),
            None => qualified_name.clone(),
        };
        let mut args = json!({
            "function_name": function_name,
            "project": project,
            "direction": match direction {
                Direction::Outgoing => "outbound",
                Direction::Incoming => "inbound",
                Direction::Both => "both",
            },
            "depth": depth,
            "limit": limit,
            "include_evidence": true,
            "format": "json",
        });
        if !relationships.is_empty() {
            args["edge_types"] = json!(relationships);
        }
        let payload = match self.call("trace_path", args, repository_id, cancel) {
            Err(BackendError::Backend(m)) if m.contains("function not found") => {
                return Err(BackendError::InvalidRequest(format!(
                    "`{qualified_name}` is not in the codebase-memory call graph"
                )));
            }
            other => other?,
        };
        let mut steps = Vec::new();
        let mut exact = true;
        for (leg, outgoing) in [("callees", true), ("callers", false)] {
            if payload
                .get(format!("{leg}_total_relation"))
                .and_then(Value::as_str)
                .is_some_and(|r| r != "eq")
            {
                exact = false;
            }
            for row in model::trace_leg(&payload, leg)? {
                let node = NodeRef::External {
                    backend: Self::id(),
                    native_ref: row.qualified_name.clone(),
                };
                let (class, method) = match row.strategy.as_deref() {
                    Some(s @ ("lsp" | "language_rule")) => {
                        (EvidenceClass::Derived, format!("call graph: {s}"))
                    }
                    Some(s) => (EvidenceClass::Inferred, format!("call graph: {s}")),
                    None => (EvidenceClass::Inferred, "call graph".to_owned()),
                };
                let relationship = if row.hop <= 1 {
                    "CALLS".to_owned()
                } else {
                    format!("CALLS*{}", row.hop)
                };
                let verb = if outgoing {
                    "reaches"
                } else {
                    "is reached from"
                };
                let evidence = self.evidence(
                    repository_id,
                    None,
                    None,
                    Some(row.qualified_name.clone()),
                    class,
                    method,
                    row.confidence,
                    format!(
                        "{qualified_name} {verb} {} (hop {})",
                        row.qualified_name, row.hop
                    ),
                );
                let (from, to) = if outgoing {
                    (start.clone(), node)
                } else {
                    (node, start.clone())
                };
                steps.push(TraceStep {
                    from,
                    to,
                    relationship,
                    depth: row.hop,
                    evidence,
                    path_evidence: None,
                });
            }
        }
        let truncated = payload
            .get("truncated")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || steps.len() > limit as usize;
        steps.truncate(limit as usize);
        Ok(Page {
            total: (exact && !truncated).then_some(steps.len() as u64),
            next_cursor: None,
            items: steps,
        })
    }
}

fn canonical(path: &Path) -> std::path::PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn regex_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if "\\.^$|?*+()[]{}".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn descriptor(version: String) -> BackendDescriptor {
    let info = |notes: &[&str], limits: Limits| CapabilityInfo {
        limits,
        notes: notes.iter().map(|n| (*n).to_owned()).collect(),
        ..CapabilityInfo::all_languages()
    };
    let page = Limits {
        max_page_size: Some(MAX_PAGE_SIZE),
        max_depth: None,
    };
    let depth = Limits {
        max_page_size: Some(MAX_PAGE_SIZE),
        max_depth: Some(MAX_TRACE_DEPTH),
    };
    let capabilities = BTreeMap::from([
        (
            Capability::SymbolSearch,
            info(
                &[
                    "BM25 ranking by codebase-memory-mcp; requests with kind or language \
                   filters go to the next backend",
                ],
                page.clone(),
            ),
        ),
        (
            Capability::SymbolLookup,
            info(&["exact file-relative qualified names"], page.clone()),
        ),
        (
            Capability::Snippet,
            info(
                &["located by codebase-memory-mcp; text read from the working tree"],
                Limits {
                    max_page_size: Some(MAX_SNIPPET_LINES),
                    max_depth: None,
                },
            ),
        ),
        (
            Capability::DependencyTrace,
            info(
                &[
                    "call graph; symbol targets only (file targets go to the next backend)",
                    "steps beyond hop 1 report reachability (CALLS*n), not the intermediate edge",
                    "resolution class and confidence as reported by codebase-memory-mcp",
                ],
                depth.clone(),
            ),
        ),
        (
            Capability::ImpactAnalysis,
            info(
                &["callers through the call graph; symbol targets only"],
                depth,
            ),
        ),
    ]);
    BackendDescriptor {
        id: CbmBackend::<transport::CliTransport>::id(),
        display_name: "codebase-memory-mcp (external, read-only)".into(),
        version,
        capabilities,
    }
}

impl<T: CbmTransport> KnowledgeBackend for CbmBackend<T> {
    fn descriptor(&self) -> &BackendDescriptor {
        self.descriptor
            .get_or_init(|| descriptor(self.probe().version.clone()))
    }

    fn health(&self) -> BackendHealth {
        let probe = self.probe();
        if let BackendHealth::Unavailable(_) = probe.health {
            return probe.health.clone();
        }
        match self.bindings() {
            Err(e) => BackendHealth::Unavailable(e.to_string()),
            Ok(b) if b.is_empty() => BackendHealth::Degraded(
                "no workspace repository is indexed by codebase-memory-mcp \
                 (index them with codebase-memory-mcp itself)"
                    .into(),
            ),
            Ok(_) => probe.health.clone(),
        }
    }

    fn binding(&self, repository: &RepositoryRef) -> BackendResult<Option<BackendBinding>> {
        Ok(self
            .bindings()?
            .get(&repository.id)
            .map(|project| BackendBinding {
                backend: Self::id(),
                repository_id: repository.id.clone(),
                external_ref: project.clone(),
                verified_at: Some(Timestamp::now()),
            }))
    }

    fn freshness(&self, repository: &RepositoryRef) -> BackendResult<BackendFreshness> {
        if let Some(f) = self.freshness_cache.borrow().get(&repository.id) {
            return Ok(f.clone());
        }
        let project = self.project(&repository.id)?;
        let payload = self.call(
            "index_status",
            json!({"project": project, "verbose": true, "format": "json"}),
            &repository.id,
            &CancelToken::new(),
        )?;
        let status = model::index_status(&payload)?;
        if status.status == "no_project" {
            return Err(BackendError::NotIndexed(repository.id.clone()));
        }
        let f = BackendFreshness {
            freshness: if status.status == "ready" {
                status.freshness
            } else {
                EvidenceFreshness::Unknown
            },
            source_state: status.source_state,
            detail: status.detail,
        };
        self.freshness_cache
            .borrow_mut()
            .insert(repository.id.clone(), f.clone());
        Ok(f)
    }

    fn symbol_search(&self) -> Option<&dyn SymbolSearch> {
        Some(self)
    }
    fn symbol_lookup(&self) -> Option<&dyn SymbolLookup> {
        Some(self)
    }
    fn snippets(&self) -> Option<&dyn SnippetSource> {
        Some(self)
    }
    fn dependency_trace(&self) -> Option<&dyn DependencyTrace> {
        Some(self)
    }
    fn impact_analysis(&self) -> Option<&dyn ImpactAnalysis> {
        Some(self)
    }
}

impl<T: CbmTransport> SymbolSearch for CbmBackend<T> {
    fn search_symbols(
        &self,
        query: &SymbolQuery,
        cancel: &CancelToken,
    ) -> BackendResult<Page<EvidenceItem>> {
        check(cancel)?;
        let scope = &query.scope;
        if let Some(p) = scope.problems().into_iter().next() {
            return Err(BackendError::InvalidRequest(p));
        }
        if !query.kinds.is_empty() || !scope.languages.is_empty() {
            return Err(BackendError::Unsupported(Capability::SymbolSearch));
        }
        let text = query.text.trim();
        if text.is_empty() {
            return Ok(Page::empty());
        }
        let targets = self.targets(&scope.repositories)?;
        let offset: u64 = match scope.cursor.as_deref() {
            None => 0,
            Some(_) if targets.len() != 1 => {
                return Err(BackendError::InvalidRequest(
                    "cursors are supported for a single repository only".into(),
                ));
            }
            Some(c) => c
                .parse()
                .map_err(|_| BackendError::InvalidRequest(format!("invalid cursor `{c}`")))?,
        };
        let mut per_repo: Vec<Vec<EvidenceItem>> = Vec::new();
        let mut single = (None, false);
        for (repo, project) in &targets {
            let payload = self.call(
                "search_graph",
                json!({
                    "project": project,
                    "query": text,
                    "limit": scope.limit,
                    "offset": offset,
                    "format": "json",
                }),
                repo,
                cancel,
            )?;
            let (rows, total, has_more) = model::search_rows(&payload)?;
            single = (total, has_more);
            per_repo.push(
                rows.iter()
                    .filter(|r| {
                        scope
                            .path_prefix
                            .as_deref()
                            .is_none_or(|p| r.file.starts_with(p))
                    })
                    .map(|r| self.row_evidence(repo, project, r))
                    .collect(),
            );
        }
        // Interleave repositories by rank so none dominates the page.
        let mut items = Vec::new();
        let longest = per_repo.iter().map(Vec::len).max().unwrap_or(0);
        for i in 0..longest {
            for list in &per_repo {
                if let Some(item) = list.get(i) {
                    items.push(item.clone());
                }
            }
        }
        items.truncate(scope.limit as usize);
        let one = targets.len() == 1 && scope.path_prefix.is_none();
        Ok(Page {
            items,
            next_cursor: (one && single.1).then(|| (offset + u64::from(scope.limit)).to_string()),
            total: if one { single.0 } else { None },
        })
    }
}

impl<T: CbmTransport> SymbolLookup for CbmBackend<T> {
    fn lookup_symbol(
        &self,
        qualified_name: &str,
        repository: Option<&RepositoryId>,
        cancel: &CancelToken,
    ) -> BackendResult<Vec<EvidenceItem>> {
        let requested: Vec<RepositoryId> = repository.into_iter().cloned().collect();
        let mut out = Vec::new();
        for (repo, project) in self.targets(&requested)? {
            out.extend(self.lookup_in(&repo, &project, qualified_name, cancel)?);
        }
        Ok(out)
    }
}

impl<T: CbmTransport> SnippetSource for CbmBackend<T> {
    fn snippet(
        &self,
        node: &NodeRef,
        max_lines: u32,
        cancel: &CancelToken,
    ) -> BackendResult<Option<(EvidenceItem, String)>> {
        check(cancel)?;
        if max_lines == 0 || max_lines > MAX_SNIPPET_LINES {
            return Err(BackendError::InvalidRequest(format!(
                "max_lines must be between 1 and {MAX_SNIPPET_LINES}"
            )));
        }
        let (repo, path, range, evidence) = match node {
            NodeRef::Symbol {
                repository_id,
                qualified_name,
                path,
            } => {
                let project = self.project(repository_id)?;
                let cached = path.as_ref().and_then(|p| {
                    self.locations
                        .borrow()
                        .get(&symbol_ref(repository_id, p, qualified_name))
                        .cloned()
                });
                let (file, lines) = match cached {
                    Some(found) => found,
                    None => {
                        let hits =
                            self.lookup_in(repository_id, &project, qualified_name, cancel)?;
                        let Some(hit) =
                            hits.into_iter().find(|h| path.is_none() || h.path == *path)
                        else {
                            return Ok(None);
                        };
                        let Some(file) = hit.path.clone() else {
                            return Ok(None);
                        };
                        (file, hit.lines)
                    }
                };
                let evidence = self.evidence(
                    repository_id,
                    Some(file.clone()),
                    lines,
                    Some(symbol_ref(repository_id, &file, qualified_name)),
                    EvidenceClass::Observed,
                    SEARCH_METHOD.into(),
                    None,
                    format!("{qualified_name} (source read from the working tree)"),
                );
                (repository_id, file, lines, evidence)
            }
            NodeRef::File {
                repository_id,
                path,
            } => {
                self.project(repository_id)?;
                let evidence = self.evidence(
                    repository_id,
                    Some(path.clone()),
                    None,
                    Some(file_ref(repository_id, path)),
                    EvidenceClass::Observed,
                    "working tree".into(),
                    None,
                    format!("file {path}"),
                );
                (repository_id, path.clone(), None, evidence)
            }
            NodeRef::External { .. } => return Ok(None),
        };
        let root = &self.repository(repo)?.root;
        let Some(excerpt) = crate::excerpt::read(root, &path, range, max_lines)? else {
            return Ok(None);
        };
        let mut evidence = evidence;
        evidence.lines = Some(excerpt.lines);
        Ok(Some((evidence, excerpt.text)))
    }
}

impl<T: CbmTransport> DependencyTrace for CbmBackend<T> {
    fn trace(
        &self,
        request: &TraceRequest,
        cancel: &CancelToken,
    ) -> BackendResult<Page<TraceStep>> {
        if let Some(p) = request.problems().into_iter().next() {
            return Err(BackendError::InvalidRequest(p));
        }
        self.trace_symbol(
            &request.start,
            request.direction,
            request.depth,
            &request.relationships,
            request.limit,
            cancel,
        )
    }
}

impl<T: CbmTransport> ImpactAnalysis for CbmBackend<T> {
    fn impact(
        &self,
        request: &ImpactRequest,
        cancel: &CancelToken,
    ) -> BackendResult<Page<TraceStep>> {
        if request.depth == 0 || request.depth > MAX_TRACE_DEPTH {
            return Err(BackendError::InvalidRequest(format!(
                "depth must be between 1 and {MAX_TRACE_DEPTH}"
            )));
        }
        if request.limit == 0 || request.limit > MAX_PAGE_SIZE {
            return Err(BackendError::InvalidRequest(format!(
                "limit must be between 1 and {MAX_PAGE_SIZE}"
            )));
        }
        if request
            .targets
            .iter()
            .any(|t| !matches!(t, NodeRef::Symbol { .. }))
        {
            return Err(BackendError::Unsupported(Capability::ImpactAnalysis));
        }
        let mut items: Vec<TraceStep> = Vec::new();
        let mut exact = true;
        for target in &request.targets {
            let page = self.trace_symbol(
                target,
                Direction::Incoming,
                request.depth,
                &[],
                request.limit,
                cancel,
            )?;
            exact &= page.total.is_some();
            for step in page.items {
                if !items.iter().any(|s| s.from == step.from && s.to == step.to) {
                    items.push(step);
                }
            }
        }
        let truncated = items.len() > request.limit as usize;
        items.truncate(request.limit as usize);
        Ok(Page {
            total: (exact && !truncated).then_some(items.len() as u64),
            next_cursor: None,
            items,
        })
    }
}

#[cfg(test)]
mod tests;
