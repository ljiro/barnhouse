//! The native Barnhouse index as a [`KnowledgeBackend`].
//!
//! Scope (frozen; see TARGET_ARCHITECTURE.md): TypeScript/JavaScript
//! symbols, file paths, exact symbol lookup, file-level import tracing and
//! reverse-import impact **within a repository**, and index coverage.
//! Package, path-alias and cross-repository relationships are left to
//! external backends.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use barnhouse_domain::knowledge::{
    BackendBinding, BackendDescriptor, BackendError, BackendFreshness, BackendHealth, BackendId,
    BackendResult, Capability, CapabilityInfo, CoverageGap, DependencyTrace, Direction,
    EvidenceClass, EvidenceFreshness, EvidenceItem, FileQuery, FileSearch, ImpactAnalysis,
    ImpactRequest, IndexCoverage, KnowledgeBackend, Limits, MAX_PAGE_SIZE, MAX_SUMMARY_CHARS,
    MAX_TRACE_DEPTH, NodeRef, Page, QueryScope, RepositoryRef, SnippetSource, SourceState,
    SymbolLookup, SymbolQuery, SymbolSearch, TextQuery, TextSearch, TraceRequest, TraceStep,
    file_ref, symbol_ref,
};
use barnhouse_domain::ports::{GitInspector, IndexStore, SearchStore, StoreError};
use barnhouse_domain::search::{
    ContentQuery, FileHit, ImportRow, SnapshotRef, StoreSearch, SymbolHit, search_tokens,
};
use barnhouse_domain::{
    ExtractionMethod, FileStatus, IndexFreshness, Language, RepositoryId, classify_index_freshness,
};
use barnhouse_shared::CancelToken;

use crate::resolve::{SpecifierKind, classify, resolve_relative};

/// Backend identifier of the native index.
pub const NATIVE_BACKEND_ID: &str = "native";
/// Relationship name produced by import tracing.
pub const IMPORTS: &str = "IMPORTS";

/// Largest file the backend will read for a snippet.
pub const MAX_SNIPPET_FILE_BYTES: u64 = 2_000_000;
/// Upper bound on lines in one snippet.
pub const MAX_SNIPPET_LINES: u32 = 200;

const TRACE_NOTE: &str = "file-level relative imports within one repository; package imports \
     appear as external nodes and are not followed; path aliases are not resolved";

fn store_err(e: StoreError) -> BackendError {
    BackendError::Backend(e.to_string())
}

pub(crate) fn truncate(text: String) -> String {
    if text.chars().count() <= MAX_SUMMARY_CHARS {
        text
    } else {
        let mut t: String = text.chars().take(MAX_SUMMARY_CHARS - 1).collect();
        t.push('…');
        t
    }
}

fn parse_cursor(cursor: Option<&str>) -> BackendResult<u32> {
    match cursor {
        None => Ok(0),
        Some(c) => c
            .parse::<u32>()
            .map_err(|_| BackendError::InvalidRequest(format!("invalid cursor `{c}`"))),
    }
}

pub(crate) fn check(cancel: &CancelToken) -> BackendResult<()> {
    if cancel.is_cancelled() {
        Err(BackendError::Cancelled)
    } else {
        Ok(())
    }
}

/// Directed import graph of one repository's current snapshot.
struct ImportGraph {
    snapshot: Option<SnapshotRef>,
    /// importer path → (target, import row)
    outgoing: BTreeMap<String, Vec<(Target, ImportRow)>>,
    /// target path → (importer path, import row)
    incoming: BTreeMap<String, Vec<(String, ImportRow)>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Target {
    File(String),
    Package(String),
}

/// Native backend over a store (read-only use) and a Git inspector.
pub struct NativeBackend<'a, S, G> {
    store: &'a S,
    git: &'a G,
    repositories: Vec<RepositoryRef>,
    parser_version: String,
    descriptor: BackendDescriptor,
    freshness_cache: RefCell<HashMap<RepositoryId, BackendFreshness>>,
    graph_cache: RefCell<HashMap<RepositoryId, std::rc::Rc<ImportGraph>>>,
}

impl<S, G> std::fmt::Debug for NativeBackend<'_, S, G> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeBackend")
            .field("repositories", &self.repositories)
            .field("parser_version", &self.parser_version)
            .finish_non_exhaustive()
    }
}

fn ecma() -> CapabilityInfo {
    CapabilityInfo::languages([Language::TypeScript, Language::JavaScript])
}

impl<'a, S: IndexStore + SearchStore, G: GitInspector> NativeBackend<'a, S, G> {
    /// `repositories` are the workspace's registered repositories;
    /// `parser_version` is the running parser's version (for freshness).
    pub fn new(
        store: &'a S,
        git: &'a G,
        repositories: Vec<RepositoryRef>,
        parser_version: impl Into<String>,
    ) -> Self {
        let parser_version = parser_version.into();
        let mut capabilities = BTreeMap::new();
        capabilities.insert(Capability::SymbolSearch, ecma());
        capabilities.insert(Capability::SymbolLookup, ecma());
        capabilities.insert(Capability::FileSearch, CapabilityInfo::all_languages());
        capabilities.insert(
            Capability::TextSearch,
            CapabilityInfo {
                notes: vec![
                    "BM25 over path segments, symbol names, identifier parts and comment words (TS/JS; paths only for other files); string literals are not indexed".to_owned(),
                ],
                ..CapabilityInfo::all_languages()
            },
        );
        capabilities.insert(Capability::IndexCoverage, CapabilityInfo::all_languages());
        capabilities.insert(
            Capability::Snippet,
            CapabilityInfo {
                limits: Limits {
                    max_page_size: Some(MAX_SNIPPET_LINES),
                    max_depth: None,
                },
                notes: vec![
                    "read live from the working tree inside the repository root; marked dirty when the file differs from the index".to_owned(),
                ],
                ..CapabilityInfo::all_languages()
            },
        );
        let trace = CapabilityInfo {
            limits: Limits {
                max_page_size: Some(MAX_PAGE_SIZE),
                max_depth: Some(MAX_TRACE_DEPTH),
            },
            notes: vec![TRACE_NOTE.to_owned()],
            ..ecma()
        };
        capabilities.insert(Capability::DependencyTrace, trace.clone());
        capabilities.insert(Capability::ImpactAnalysis, trace);
        let descriptor = BackendDescriptor {
            id: BackendId::new(NATIVE_BACKEND_ID).unwrap_or_else(|_| unreachable!()),
            display_name: "Barnhouse native index".to_owned(),
            version: format!("{} ({parser_version})", env!("CARGO_PKG_VERSION")),
            capabilities,
        };
        Self {
            store,
            git,
            repositories,
            parser_version,
            descriptor,
            freshness_cache: RefCell::new(HashMap::new()),
            graph_cache: RefCell::new(HashMap::new()),
        }
    }

    fn repository(&self, id: &RepositoryId) -> BackendResult<&RepositoryRef> {
        self.repositories
            .iter()
            .find(|r| &r.id == id)
            .ok_or_else(|| BackendError::InvalidRequest(format!("unknown repository `{id}`")))
    }

    fn validate_scope(&self, scope: &QueryScope) -> BackendResult<()> {
        let problems = scope.problems();
        if !problems.is_empty() {
            return Err(BackendError::InvalidRequest(problems.join("; ")));
        }
        for id in &scope.repositories {
            self.repository(id)?;
        }
        Ok(())
    }

    fn store_search(
        &self,
        text: &str,
        scope: &QueryScope,
        offset: u32,
    ) -> BackendResult<StoreSearch> {
        let terms: Vec<String> = text.split_whitespace().map(str::to_owned).collect();
        if terms.is_empty() {
            return Err(BackendError::InvalidRequest(
                "query text must not be empty".into(),
            ));
        }
        Ok(StoreSearch {
            terms,
            exact: text.trim().to_owned(),
            repositories: scope.repositories.clone(),
            kinds: Vec::new(),
            languages: scope.languages.clone(),
            path_prefix: scope.path_prefix.clone(),
            // One extra row tells us whether another page exists.
            limit: scope.limit + 1,
            offset,
        })
    }

    fn evidence_freshness(&self, id: &RepositoryId) -> EvidenceFreshness {
        self.repository(id)
            .ok()
            .and_then(|r| self.freshness(r).ok())
            .map_or(EvidenceFreshness::Unknown, |f| f.freshness)
    }

    fn base_evidence(&self, snapshot: &SnapshotRef) -> EvidenceItem {
        EvidenceItem {
            backend: self.descriptor.id.clone(),
            backend_version: self.descriptor.version.clone(),
            native_ref: None,
            repository_id: snapshot.repository_id.clone(),
            path: None,
            lines: None,
            source_state: SourceState::Snapshot {
                snapshot_id: snapshot.snapshot_id,
                commit_sha: snapshot.commit_sha.clone(),
            },
            evidence: EvidenceClass::Observed,
            method: "syntactic".to_owned(),
            confidence: None,
            freshness: self.evidence_freshness(&snapshot.repository_id),
            summary: String::new(),
        }
    }

    fn symbol_evidence(&self, hit: &SymbolHit) -> EvidenceItem {
        let mut summary = format!("{} {}", hit.kind, hit.qualified_name);
        if let Some(sig) = &hit.signature {
            summary.push_str(" — ");
            summary.push_str(sig);
        }
        EvidenceItem {
            native_ref: Some(symbol_ref(
                &hit.snapshot.repository_id,
                &hit.path,
                &hit.qualified_name,
            )),
            path: Some(hit.path.clone()),
            lines: Some((hit.start_line, hit.end_line.max(hit.start_line))),
            evidence: match hit.method {
                ExtractionMethod::Syntactic => EvidenceClass::Observed,
                ExtractionMethod::Heuristic => EvidenceClass::Inferred,
            },
            method: hit.method.as_str().to_owned(),
            confidence: Some(hit.confidence),
            summary: truncate(summary),
            ..self.base_evidence(&hit.snapshot)
        }
    }

    fn file_evidence(&self, hit: &FileHit) -> EvidenceItem {
        EvidenceItem {
            native_ref: Some(file_ref(&hit.snapshot.repository_id, &hit.path)),
            path: Some(hit.path.clone()),
            method: "discovery".to_owned(),
            summary: truncate(format!("{} file ({})", hit.language, hit.status)),
            ..self.base_evidence(&hit.snapshot)
        }
    }

    fn page<T>(mut items: Vec<T>, limit: u32, offset: u32) -> Page<T> {
        let more = items.len() > limit as usize;
        items.truncate(limit as usize);
        Page {
            next_cursor: more.then(|| (offset + limit).to_string()),
            total: None,
            items,
        }
    }

    fn graph(&self, repository: &RepositoryId) -> BackendResult<std::rc::Rc<ImportGraph>> {
        if let Some(g) = self.graph_cache.borrow().get(repository) {
            return Ok(std::rc::Rc::clone(g));
        }
        let files = self.store.current_files(repository).map_err(store_err)?;
        let snapshot = files.first().map(|f| f.snapshot.clone());
        let paths: BTreeSet<String> = files.into_iter().map(|f| f.path).collect();
        let mut graph = ImportGraph {
            snapshot,
            outgoing: BTreeMap::new(),
            incoming: BTreeMap::new(),
        };
        for row in self.store.current_imports(repository).map_err(store_err)? {
            let target = match classify(&row.specifier) {
                SpecifierKind::Relative => {
                    match resolve_relative(&row.path, &row.specifier, &paths) {
                        Some(path) => Target::File(path),
                        None => continue,
                    }
                }
                SpecifierKind::Package(name) => Target::Package(name),
                SpecifierKind::Builtin(_) | SpecifierKind::Other => continue,
            };
            if let Target::File(path) = &target {
                graph
                    .incoming
                    .entry(path.clone())
                    .or_default()
                    .push((row.path.clone(), row.clone()));
            }
            graph
                .outgoing
                .entry(row.path.clone())
                .or_default()
                .push((target, row));
        }
        let graph = std::rc::Rc::new(graph);
        self.graph_cache
            .borrow_mut()
            .insert(repository.clone(), std::rc::Rc::clone(&graph));
        Ok(graph)
    }

    /// Resolve a start node to (repository, file path).
    fn node_file(&self, node: &NodeRef) -> BackendResult<(RepositoryId, String)> {
        match node {
            NodeRef::File {
                repository_id,
                path,
            } => {
                self.repository(repository_id)?;
                Ok((repository_id.clone(), path.clone()))
            }
            NodeRef::Symbol {
                repository_id,
                qualified_name,
                path,
            } => {
                self.repository(repository_id)?;
                if let Some(p) = path {
                    return Ok((repository_id.clone(), p.clone()));
                }
                let hits = self
                    .store
                    .lookup_symbol(qualified_name, Some(repository_id))
                    .map_err(store_err)?;
                let files: BTreeSet<&str> = hits.iter().map(|h| h.path.as_str()).collect();
                match files.len() {
                    0 => Err(BackendError::InvalidRequest(format!(
                        "symbol `{qualified_name}` not found in `{repository_id}`"
                    ))),
                    1 => Ok((repository_id.clone(), hits[0].path.clone())),
                    _ => Err(BackendError::InvalidRequest(format!(
                        "symbol `{qualified_name}` is defined in several files ({}); pass a path",
                        files.into_iter().collect::<Vec<_>>().join(", ")
                    ))),
                }
            }
            NodeRef::External { .. } => Err(BackendError::InvalidRequest(
                "the native backend cannot trace external nodes".into(),
            )),
        }
    }

    fn import_step(
        &self,
        graph: &ImportGraph,
        repository: &RepositoryId,
        from: &str,
        target: &Target,
        row: &ImportRow,
        depth: u8,
    ) -> Option<TraceStep> {
        let snapshot = graph.snapshot.as_ref()?;
        let to = match target {
            Target::File(path) => NodeRef::File {
                repository_id: repository.clone(),
                path: path.clone(),
            },
            Target::Package(name) => NodeRef::External {
                backend: self.descriptor.id.clone(),
                native_ref: format!("package:{name}"),
            },
        };
        let type_only = if row.type_only { " (type-only)" } else { "" };
        let evidence = EvidenceItem {
            path: Some(from.to_owned()),
            lines: Some((row.line, row.line)),
            // The import text is observed; which file it means is derived.
            evidence: match target {
                Target::File(_) => EvidenceClass::Derived,
                Target::Package(_) => EvidenceClass::Observed,
            },
            method: match target {
                Target::File(_) => "relative-import-resolution",
                Target::Package(_) => "syntactic",
            }
            .to_owned(),
            summary: truncate(format!(
                "{from} imports `{}` ({}){type_only}",
                row.specifier, row.kind
            )),
            ..self.base_evidence(snapshot)
        };
        Some(TraceStep {
            from: NodeRef::File {
                repository_id: repository.clone(),
                path: from.to_owned(),
            },
            to,
            relationship: IMPORTS.to_owned(),
            depth,
            evidence,
        })
    }

    /// Breadth-first traversal from `starts`, bounded by depth and limit.
    fn traverse(
        &self,
        repository: &RepositoryId,
        starts: &[String],
        direction: Direction,
        max_depth: u8,
        limit: u32,
        cancel: &CancelToken,
    ) -> BackendResult<Page<TraceStep>> {
        let graph = self.graph(repository)?;
        let mut steps = Vec::new();
        let mut seen_edges = HashSet::new();
        let mut visited: HashSet<String> = starts.iter().cloned().collect();
        let mut queue: VecDeque<(String, u8)> = starts.iter().map(|s| (s.clone(), 0)).collect();
        let mut truncated = false;

        while let Some((path, depth)) = queue.pop_front() {
            check(cancel)?;
            if depth >= max_depth {
                continue;
            }
            let mut next: Vec<(String, Target, &ImportRow)> = Vec::new();
            if matches!(direction, Direction::Outgoing | Direction::Both) {
                for (target, row) in graph.outgoing.get(&path).into_iter().flatten() {
                    next.push((path.clone(), target.clone(), row));
                }
            }
            if matches!(direction, Direction::Incoming | Direction::Both) {
                for (importer, row) in graph.incoming.get(&path).into_iter().flatten() {
                    next.push((importer.clone(), Target::File(path.clone()), row));
                }
            }
            for (from, target, row) in next {
                let key = (from.clone(), format!("{target:?}"), row.line);
                if !seen_edges.insert(key) {
                    continue;
                }
                if steps.len() >= limit as usize {
                    truncated = true;
                    break;
                }
                if let Some(step) =
                    self.import_step(&graph, repository, &from, &target, row, depth + 1)
                {
                    steps.push(step);
                }
                // Continue through files only (packages are leaves).
                let frontier = match (&target, direction) {
                    (Target::File(t), Direction::Outgoing) => Some(t.clone()),
                    (_, Direction::Incoming) => Some(from.clone()),
                    (Target::File(t), Direction::Both) => {
                        if *t == path {
                            Some(from.clone())
                        } else {
                            Some(t.clone())
                        }
                    }
                    _ => None,
                };
                if let Some(f) = frontier
                    && visited.insert(f.clone())
                {
                    queue.push_back((f, depth + 1));
                }
            }
            if truncated {
                break;
            }
        }
        // Traces are bounded by depth and limit rather than paged; a full
        // result reports its exact size.
        let total = (!truncated).then_some(steps.len() as u64);
        Ok(Page {
            items: steps,
            next_cursor: None,
            total,
        })
    }
}

impl<S: IndexStore + SearchStore, G: GitInspector> KnowledgeBackend for NativeBackend<'_, S, G> {
    fn descriptor(&self) -> &BackendDescriptor {
        &self.descriptor
    }

    fn health(&self) -> BackendHealth {
        let mut indexed = 0;
        for r in &self.repositories {
            match self.store.current_snapshot(&r.id) {
                Ok(Some(_)) => indexed += 1,
                Ok(None) => {}
                Err(e) => return BackendHealth::Unavailable(e.to_string()),
            }
        }
        if indexed == 0 {
            BackendHealth::Degraded("no repository has been indexed; run `barnhouse index`".into())
        } else {
            BackendHealth::Available
        }
    }

    fn binding(&self, repository: &RepositoryRef) -> BackendResult<Option<BackendBinding>> {
        let indexed = self
            .store
            .current_snapshot(&repository.id)
            .map_err(store_err)?;
        Ok(indexed.map(|s| BackendBinding {
            backend: self.descriptor.id.clone(),
            repository_id: repository.id.clone(),
            external_ref: repository.id.to_string(),
            verified_at: s.completed_at,
        }))
    }

    fn freshness(&self, repository: &RepositoryRef) -> BackendResult<BackendFreshness> {
        if let Some(f) = self.freshness_cache.borrow().get(&repository.id) {
            return Ok(f.clone());
        }
        let current = self
            .store
            .current_snapshot(&repository.id)
            .map_err(store_err)?;
        let live = self.git.inspect(&repository.root).ok();
        let (state, detail) =
            classify_index_freshness(current.as_ref(), live.as_ref(), &self.parser_version);
        let freshness = match state {
            IndexFreshness::Fresh => EvidenceFreshness::Fresh,
            IndexFreshness::Stale => EvidenceFreshness::Stale,
            IndexFreshness::Dirty => EvidenceFreshness::Dirty,
            IndexFreshness::NeverIndexed | IndexFreshness::Unavailable => {
                EvidenceFreshness::Unknown
            }
        };
        let source_state = current.map_or(SourceState::Unknown, |s| SourceState::Snapshot {
            snapshot_id: s.id,
            commit_sha: s.commit_sha,
        });
        let result = BackendFreshness {
            freshness,
            source_state,
            detail: format!("{state}: {detail}"),
        };
        self.freshness_cache
            .borrow_mut()
            .insert(repository.id.clone(), result.clone());
        Ok(result)
    }

    fn symbol_search(&self) -> Option<&dyn SymbolSearch> {
        Some(self)
    }
    fn file_search(&self) -> Option<&dyn FileSearch> {
        Some(self)
    }
    fn text_search(&self) -> Option<&dyn TextSearch> {
        Some(self)
    }
    fn symbol_lookup(&self) -> Option<&dyn SymbolLookup> {
        Some(self)
    }
    fn dependency_trace(&self) -> Option<&dyn DependencyTrace> {
        Some(self)
    }
    fn impact_analysis(&self) -> Option<&dyn ImpactAnalysis> {
        Some(self)
    }
    fn index_coverage(&self) -> Option<&dyn IndexCoverage> {
        Some(self)
    }
    fn snippets(&self) -> Option<&dyn SnippetSource> {
        Some(self)
    }
}

impl<S: IndexStore + SearchStore, G: GitInspector> SnippetSource for NativeBackend<'_, S, G> {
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
        // Locate the file and line range.
        let (evidence, path, range) = match node {
            NodeRef::Symbol {
                repository_id,
                qualified_name,
                path,
            } => {
                self.repository(repository_id)?;
                let hits = self
                    .store
                    .lookup_symbol(qualified_name, Some(repository_id))
                    .map_err(store_err)?;
                let hit = hits
                    .iter()
                    .find(|h| path.as_ref().is_none_or(|p| &h.path == p));
                let Some(hit) = hit else { return Ok(None) };
                (
                    self.symbol_evidence(hit),
                    hit.path.clone(),
                    Some((hit.start_line, hit.end_line)),
                )
            }
            NodeRef::File {
                repository_id,
                path,
            } => {
                self.repository(repository_id)?;
                let files = self.store.current_files(repository_id).map_err(store_err)?;
                let Some(hit) = files.iter().find(|f| &f.path == path) else {
                    return Ok(None);
                };
                (self.file_evidence(hit), hit.path.clone(), None)
            }
            NodeRef::External { .. } => return Ok(None),
        };
        let repo = self.repository(&evidence.repository_id)?;
        let Some(excerpt) = crate::excerpt::read(&repo.root, &path, range, max_lines)? else {
            return Ok(None);
        };
        check(cancel)?;
        let indexed_hash = self
            .store
            .current_files(&evidence.repository_id)
            .map_err(store_err)?
            .into_iter()
            .find(|f| f.path == path)
            .map(|f| f.content_hash);
        let matches_index =
            indexed_hash.as_deref() == Some(blake3::hash(&excerpt.bytes).to_hex().as_str());
        let mut evidence = evidence;
        evidence.lines = Some(excerpt.lines);
        if !matches_index {
            evidence.freshness = EvidenceFreshness::Dirty;
            evidence.summary = truncate(format!(
                "{} (working tree differs from the index)",
                evidence.summary
            ));
        }
        Ok(Some((evidence, excerpt.text)))
    }
}

impl<S: IndexStore + SearchStore, G: GitInspector> SymbolSearch for NativeBackend<'_, S, G> {
    fn search_symbols(
        &self,
        query: &SymbolQuery,
        cancel: &CancelToken,
    ) -> BackendResult<Page<EvidenceItem>> {
        check(cancel)?;
        self.validate_scope(&query.scope)?;
        let offset = parse_cursor(query.scope.cursor.as_deref())?;
        let mut q = self.store_search(&query.text, &query.scope, offset)?;
        q.kinds = query.kinds.clone();
        let hits = self.store.search_symbols(&q).map_err(store_err)?;
        check(cancel)?;
        let items = hits.iter().map(|h| self.symbol_evidence(h)).collect();
        Ok(Self::page(items, query.scope.limit, offset))
    }
}

impl<S: IndexStore + SearchStore, G: GitInspector> FileSearch for NativeBackend<'_, S, G> {
    fn search_files(
        &self,
        query: &FileQuery,
        cancel: &CancelToken,
    ) -> BackendResult<Page<EvidenceItem>> {
        check(cancel)?;
        self.validate_scope(&query.scope)?;
        let offset = parse_cursor(query.scope.cursor.as_deref())?;
        let q = self.store_search(&query.text, &query.scope, offset)?;
        let hits = self.store.search_files(&q).map_err(store_err)?;
        let items = hits.iter().map(|h| self.file_evidence(h)).collect();
        Ok(Self::page(items, query.scope.limit, offset))
    }
}

impl<S: IndexStore + SearchStore, G: GitInspector> TextSearch for NativeBackend<'_, S, G> {
    /// Files ranked by how well their indexed terms match the query (any
    /// term may match; rare terms count more).
    fn search_text(
        &self,
        query: &TextQuery,
        cancel: &CancelToken,
    ) -> BackendResult<Page<EvidenceItem>> {
        check(cancel)?;
        self.validate_scope(&query.scope)?;
        let offset = parse_cursor(query.scope.cursor.as_deref())?;
        let mut terms = search_tokens(&query.text);
        terms.sort();
        terms.dedup();
        if terms.is_empty() {
            return Err(BackendError::InvalidRequest(
                "the query has no searchable words".into(),
            ));
        }
        let hits = self
            .store
            .search_content(&ContentQuery {
                terms,
                repositories: query.scope.repositories.clone(),
                limit: query.scope.limit + offset + 1,
            })
            .map_err(store_err)?;
        check(cancel)?;
        let items = hits
            .iter()
            .skip(offset as usize)
            .map(|h| EvidenceItem {
                method: "content_terms".to_owned(),
                summary: truncate(format!("{} file, content match", h.file.language)),
                ..self.file_evidence(&h.file)
            })
            .collect();
        Ok(Self::page(items, query.scope.limit, offset))
    }
}

impl<S: IndexStore + SearchStore, G: GitInspector> SymbolLookup for NativeBackend<'_, S, G> {
    fn lookup_symbol(
        &self,
        qualified_name: &str,
        repository: Option<&RepositoryId>,
        cancel: &CancelToken,
    ) -> BackendResult<Vec<EvidenceItem>> {
        check(cancel)?;
        if qualified_name.trim().is_empty() {
            return Err(BackendError::InvalidRequest(
                "qualified name must not be empty".into(),
            ));
        }
        if let Some(r) = repository {
            self.repository(r)?;
        }
        let hits = self
            .store
            .lookup_symbol(qualified_name.trim(), repository)
            .map_err(store_err)?;
        Ok(hits.iter().map(|h| self.symbol_evidence(h)).collect())
    }
}

impl<S: IndexStore + SearchStore, G: GitInspector> DependencyTrace for NativeBackend<'_, S, G> {
    fn trace(
        &self,
        request: &TraceRequest,
        cancel: &CancelToken,
    ) -> BackendResult<Page<TraceStep>> {
        let problems = request.problems();
        if !problems.is_empty() {
            return Err(BackendError::InvalidRequest(problems.join("; ")));
        }
        if !request.relationships.is_empty() && !request.relationships.iter().any(|r| r == IMPORTS)
        {
            return Ok(Page::empty());
        }
        let (repo, path) = self.node_file(&request.start)?;
        self.traverse(
            &repo,
            &[path],
            request.direction,
            request.depth,
            request.limit,
            cancel,
        )
    }
}

impl<S: IndexStore + SearchStore, G: GitInspector> ImpactAnalysis for NativeBackend<'_, S, G> {
    fn impact(
        &self,
        request: &ImpactRequest,
        cancel: &CancelToken,
    ) -> BackendResult<Page<TraceStep>> {
        if request.targets.is_empty() {
            return Err(BackendError::InvalidRequest(
                "at least one target is required".into(),
            ));
        }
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
        let mut by_repo: BTreeMap<RepositoryId, Vec<String>> = BTreeMap::new();
        for t in &request.targets {
            let (repo, path) = self.node_file(t)?;
            by_repo.entry(repo).or_default().push(path);
        }
        let mut items = Vec::new();
        for (repo, paths) in by_repo {
            let remaining = request.limit.saturating_sub(items.len() as u32);
            if remaining == 0 {
                break;
            }
            let page = self.traverse(
                &repo,
                &paths,
                Direction::Incoming,
                request.depth,
                remaining,
                cancel,
            )?;
            items.extend(page.items);
        }
        Ok(Page {
            items,
            next_cursor: None,
            total: None,
        })
    }
}

impl<S: IndexStore + SearchStore, G: GitInspector> IndexCoverage for NativeBackend<'_, S, G> {
    fn coverage_gaps(
        &self,
        repository: &RepositoryRef,
        paths: &[String],
        cancel: &CancelToken,
    ) -> BackendResult<Vec<CoverageGap>> {
        check(cancel)?;
        self.repository(&repository.id)?;
        let files = self
            .store
            .current_files(&repository.id)
            .map_err(store_err)?;
        let status: HashMap<&str, (&FileStatus, Option<&String>)> = files
            .iter()
            .map(|f| (f.path.as_str(), (&f.status, f.error.as_ref())))
            .collect();
        let gap = |path: &str, reason: String| CoverageGap {
            repository_id: repository.id.clone(),
            path: path.to_owned(),
            reason,
        };
        let describe = |s: &FileStatus, e: Option<&String>| -> Option<String> {
            match s {
                FileStatus::Parsed => None,
                FileStatus::ParsedWithErrors => {
                    Some("parsed with syntax errors; extraction may be incomplete".into())
                }
                FileStatus::Unsupported => {
                    Some("no parser for this language (metadata only)".into())
                }
                FileStatus::SkippedLarge => {
                    Some("larger than indexing.max_file_size_bytes (not parsed)".into())
                }
                FileStatus::SkippedBinary => Some("binary file (not parsed)".into()),
                FileStatus::Failed => Some(format!(
                    "could not be read or parsed{}",
                    e.map(|e| format!(": {e}")).unwrap_or_default()
                )),
            }
        };
        if paths.is_empty() {
            return Ok(files
                .iter()
                .filter_map(|f| describe(&f.status, f.error.as_ref()).map(|r| gap(&f.path, r)))
                .take(MAX_PAGE_SIZE as usize)
                .collect());
        }
        let mut out = Vec::new();
        for p in paths.iter().take(MAX_PAGE_SIZE as usize) {
            if p.starts_with('/') || p.split('/').any(|s| s == "..") {
                return Err(BackendError::InvalidRequest(format!(
                    "`{p}` must be repository-relative without `..`"
                )));
            }
            match status.get(p.as_str()) {
                None => out.push(gap(
                    p,
                    "not in the current snapshot (ignored, excluded, secret-like, new, or not indexed)".into(),
                )),
                Some((s, e)) => {
                    if let Some(reason) = describe(s, *e) {
                        out.push(gap(p, reason));
                    }
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
#[path = "native_tests.rs"]
mod tests;
