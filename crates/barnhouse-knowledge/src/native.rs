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

use crate::calls::{Binding, CallIndex, Strength, SymbolKey};
use crate::resolve::{
    GoTarget, PyTarget, SpecifierKind, classify, dir_of, is_go, is_python, resolve_go,
    resolve_python, resolve_relative,
};

/// Backend identifier of the native index.
pub const NATIVE_BACKEND_ID: &str = "native";
/// Relationship name produced by import tracing.
pub const IMPORTS: &str = "IMPORTS";
/// Relationship name produced by call tracing.
pub const CALLS: &str = "CALLS";

/// Largest file the backend will read for a snippet.
pub const MAX_SNIPPET_FILE_BYTES: u64 = 2_000_000;
/// Upper bound on lines in one snippet.
pub const MAX_SNIPPET_LINES: u32 = 200;

const TRACE_NOTE: &str = "files: imports within one repository (TS/JS relative imports; Python \
     relative and absolute imports; Go packages by go.mod module path), packages as external \
     nodes, path aliases not resolved; symbols: calls resolved through same-file or same-package \
     definitions, imports and self/this (derived), or a Go receiver's type or a unique name in \
     the repository (inferred)";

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
    call_cache: RefCell<HashMap<RepositoryId, std::rc::Rc<CallIndex>>>,
    /// Repositories whose index was just checked against the working tree.
    verified: std::collections::HashSet<RepositoryId>,
}

impl<S, G> std::fmt::Debug for NativeBackend<'_, S, G> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeBackend")
            .field("repositories", &self.repositories)
            .field("parser_version", &self.parser_version)
            .finish_non_exhaustive()
    }
}

/// Languages with a native structural parser.
fn ecma() -> CapabilityInfo {
    CapabilityInfo::languages([Language::TypeScript, Language::JavaScript, Language::Python])
}

impl<'a, S: IndexStore + SearchStore, G: GitInspector> NativeBackend<'a, S, G> {
    /// Mark repositories whose index was verified against the working tree
    /// just before this query: uncommitted changes then count as fresh.
    pub fn with_verified(mut self, repositories: impl IntoIterator<Item = RepositoryId>) -> Self {
        self.verified = repositories.into_iter().collect();
        self
    }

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
                    "BM25 over path segments, symbol names, identifier parts and comment words (TS/JS, Python incl. docstrings; paths only for other files); other string literals are not indexed".to_owned(),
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
            call_cache: RefCell::new(HashMap::new()),
            verified: std::collections::HashSet::new(),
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
        // A signature that only repeats the kind and name (`type User`) adds
        // nothing.
        if let Some(sig) = hit.signature.as_deref().filter(|s| *s != summary) {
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
        let mut rows = self.store.current_imports(repository).map_err(store_err)?;
        // Python `from pkg import name`: a name that is a submodule
        // (`pkg/name.py`) gets its own import of that module.
        let mut split = Vec::new();
        for row in &mut rows {
            if !is_python(&row.path) || row.specifier.chars().all(|c| c == '.') {
                continue;
            }
            let template = ImportRow {
                bindings: Vec::new(),
                ..row.clone()
            };
            row.bindings.retain(|b| {
                if b.imported == "*" {
                    return true;
                }
                let sub = format!("{}.{}", template.specifier, b.imported);
                match resolve_python(&template.path, &sub, &paths) {
                    Some(PyTarget::File(f))
                        if crate::resolve::python_module(&f)
                            .is_some_and(|m| m.ends_with(&b.imported)) =>
                    {
                        split.push(ImportRow {
                            specifier: sub,
                            bindings: vec![b.clone()],
                            ..template.clone()
                        });
                        false
                    }
                    _ => true,
                }
            });
        }
        // Rows whose names were all submodules are replaced by them.
        rows.retain(|r| {
            !(is_python(&r.path)
                && r.bindings.is_empty()
                && split.iter().any(|s| s.path == r.path && s.line == r.line))
        });
        rows.extend(split);
        // Go: module paths from `go.mod` and the files of each package.
        let mut go_packages: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut go_modules: Vec<(String, String)> = Vec::new();
        if paths.iter().any(|p| is_go(p)) {
            for p in paths
                .iter()
                .filter(|p| is_go(p) && !p.ends_with("_test.go"))
            {
                go_packages
                    .entry(dir_of(p).to_owned())
                    .or_default()
                    .push(p.clone());
            }
            for s in self.store.current_symbols(repository).map_err(store_err)? {
                if s.kind == barnhouse_domain::SymbolKind::Module
                    && (s.path == "go.mod" || s.path.ends_with("/go.mod"))
                {
                    go_modules.push((dir_of(&s.path).to_owned(), s.qualified_name));
                }
            }
        }
        for row in rows {
            if is_go(&row.path) {
                let targets = match resolve_go(&row.specifier, &go_modules, &go_packages) {
                    GoTarget::Files(files) => files.into_iter().map(Target::File).collect(),
                    GoTarget::External => vec![Target::Package(row.specifier.clone())],
                };
                for target in targets {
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
                        .push((target, row.clone()));
                }
                continue;
            }
            let target = if is_python(&row.path) {
                match resolve_python(&row.path, &row.specifier, &paths) {
                    Some(PyTarget::File(path)) => Target::File(path),
                    Some(PyTarget::Package(name)) => Target::Package(name),
                    None => continue,
                }
            } else {
                match classify(&row.specifier) {
                    SpecifierKind::Relative => {
                        match resolve_relative(&row.path, &row.specifier, &paths) {
                            Some(path) => Target::File(path),
                            None => continue,
                        }
                    }
                    SpecifierKind::Package(name) => Target::Package(name),
                    SpecifierKind::Builtin(_) | SpecifierKind::Other => continue,
                }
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

    /// Call sites and definitions of a repository, with import bindings.
    fn call_index(&self, repository: &RepositoryId) -> BackendResult<std::rc::Rc<CallIndex>> {
        if let Some(i) = self.call_cache.borrow().get(repository) {
            return Ok(std::rc::Rc::clone(i));
        }
        let graph = self.graph(repository)?;
        let mut bindings: BTreeMap<String, BTreeMap<String, Binding>> = BTreeMap::new();
        let mut stars: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (from, targets) in &graph.outgoing {
            let py = is_python(from);
            if is_go(from) {
                let local = bindings.entry(from.clone()).or_default();
                for (target, row) in targets {
                    for b in &row.bindings {
                        match target {
                            Target::File(file) if b.imported == "*" => {
                                stars.entry(from.clone()).or_default().push(file.clone());
                            }
                            Target::File(file) => {
                                match local
                                    .entry(b.local.clone())
                                    .or_insert_with(|| Binding::Package { files: vec![] })
                                {
                                    Binding::Package { files } => files.push(file.clone()),
                                    other => {
                                        *other = Binding::Package {
                                            files: vec![file.clone()],
                                        }
                                    }
                                }
                            }
                            Target::Package(_) if b.imported != "*" => {
                                local.insert(b.local.clone(), Binding::External);
                            }
                            Target::Package(_) => {}
                        }
                    }
                }
                continue;
            }
            for (target, row) in targets {
                let Target::File(file) = target else { continue };
                for b in &row.bindings {
                    if b.imported == "*" {
                        if py || b.local == "*" {
                            stars.entry(from.clone()).or_default().push(file.clone());
                        } else {
                            // `import * as m from './x'`
                            bindings
                                .entry(from.clone())
                                .or_default()
                                .insert(b.local.clone(), Binding::Module { file: file.clone() });
                        }
                        continue;
                    }
                    // Python: `import a.b as m` and `from . import m` bind modules.
                    let module = py
                        && (row.specifier == b.imported
                            || row.specifier.ends_with(&format!(".{}", b.imported)));
                    let binding = if module {
                        Binding::Module { file: file.clone() }
                    } else {
                        Binding::Symbol {
                            file: file.clone(),
                            // A default import is assumed to keep its name.
                            name: if b.imported == "default" {
                                b.local.clone()
                            } else {
                                b.imported.clone()
                            },
                        }
                    };
                    bindings
                        .entry(from.clone())
                        .or_default()
                        .insert(b.local.clone(), binding);
                }
            }
        }
        // Go: every file of a package sees the others' top-level names.
        let go_files: Vec<&String> = graph
            .outgoing
            .keys()
            .chain(graph.incoming.keys())
            .filter(|p| is_go(p))
            .collect();
        let symbols = self.store.current_symbols(repository).map_err(store_err)?;
        let mut go_dirs: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
        for p in go_files
            .into_iter()
            .chain(symbols.iter().map(|s| &s.path).filter(|p| is_go(p)))
        {
            go_dirs.entry(dir_of(p)).or_default().insert(p.clone());
        }
        for files in go_dirs.values() {
            for f in files {
                let siblings = stars.entry(f.clone()).or_default();
                siblings.extend(files.iter().filter(|s| *s != f).cloned());
            }
        }
        let calls = self.store.current_calls(repository).map_err(store_err)?;
        let index = std::rc::Rc::new(CallIndex::new(&symbols, calls, bindings, stars));
        self.call_cache
            .borrow_mut()
            .insert(repository.clone(), std::rc::Rc::clone(&index));
        Ok(index)
    }

    /// A symbol start node as a call-graph key.
    fn symbol_key(&self, node: &NodeRef) -> BackendResult<(RepositoryId, SymbolKey)> {
        let NodeRef::Symbol { qualified_name, .. } = node else {
            return Err(BackendError::InvalidRequest("expected a symbol".into()));
        };
        let (repo, path) = self.node_file(node)?;
        let index = self.call_index(&repo)?;
        if !index.defines(&path, qualified_name) {
            return Err(BackendError::InvalidRequest(format!(
                "symbol `{qualified_name}` is not defined in {repo}:{path}"
            )));
        }
        Ok((
            repo,
            SymbolKey {
                path,
                qualified: qualified_name.clone(),
            },
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn call_step(
        &self,
        snapshot: &SnapshotRef,
        repository: &RepositoryId,
        call: &barnhouse_domain::search::CallRow,
        from: Option<&SymbolKey>,
        to: &SymbolKey,
        strength: Strength,
        depth: u8,
    ) -> TraceStep {
        let node = |k: &SymbolKey| NodeRef::Symbol {
            repository_id: repository.clone(),
            qualified_name: k.qualified.clone(),
            path: Some(k.path.clone()),
        };
        let callee = match &call.receiver {
            Some(r) => format!("{r}.{}", call.callee),
            None => call.callee.clone(),
        };
        let caller = call.caller.as_deref().unwrap_or("module level");
        let evidence = EvidenceItem {
            native_ref: Some(symbol_ref(repository, &to.path, &to.qualified)),
            path: Some(call.path.clone()),
            lines: Some((call.line, call.line)),
            evidence: match strength {
                Strength::Derived => EvidenceClass::Derived,
                Strength::Inferred => EvidenceClass::Inferred,
            },
            method: match strength {
                Strength::Derived => "call-resolution",
                Strength::Inferred => "call-name-match",
            }
            .to_owned(),
            confidence: Some(match strength {
                Strength::Derived => 0.9,
                Strength::Inferred => 0.5,
            }),
            summary: truncate(format!("{caller} calls `{callee}` → {}", to.qualified)),
            ..self.base_evidence(snapshot)
        };
        TraceStep {
            from: from.map_or_else(
                || NodeRef::File {
                    repository_id: repository.clone(),
                    path: call.path.clone(),
                },
                node,
            ),
            to: node(to),
            relationship: CALLS.to_owned(),
            depth,
            evidence,
            path_evidence: None,
        }
    }

    /// Breadth-first call traversal from symbols.
    fn call_trace(
        &self,
        repository: &RepositoryId,
        starts: &[SymbolKey],
        direction: Direction,
        max_depth: u8,
        limit: u32,
        cancel: &CancelToken,
    ) -> BackendResult<Page<TraceStep>> {
        let index = self.call_index(repository)?;
        let graph = self.graph(repository)?;
        let Some(snapshot) = graph.snapshot.clone() else {
            return Ok(Page::empty());
        };
        let mut steps = Vec::new();
        let mut seen_calls: HashSet<(usize, String)> = HashSet::new();
        let mut visited: HashSet<SymbolKey> = starts.iter().cloned().collect();
        let mut queue: VecDeque<(SymbolKey, u8)> = starts.iter().map(|s| (s.clone(), 0)).collect();
        let mut truncated = false;
        'bfs: while let Some((node, depth)) = queue.pop_front() {
            check(cancel)?;
            if depth >= max_depth {
                continue;
            }
            let mut next: Vec<(usize, Option<SymbolKey>, SymbolKey, Strength)> = Vec::new();
            if matches!(direction, Direction::Outgoing | Direction::Both) {
                for (i, target, s) in index.outgoing(&node) {
                    next.push((i, Some(node.clone()), target, s));
                }
            }
            if matches!(direction, Direction::Incoming | Direction::Both) {
                for (i, s) in index.incoming(&node) {
                    next.push((i, index.caller(&index.calls[i]), node.clone(), s));
                }
            }
            for (i, from, to, strength) in next {
                if !seen_calls.insert((i, to.qualified.clone())) {
                    continue;
                }
                if steps.len() >= limit as usize {
                    truncated = true;
                    break 'bfs;
                }
                steps.push(self.call_step(
                    &snapshot,
                    repository,
                    &index.calls[i],
                    from.as_ref(),
                    &to,
                    strength,
                    depth + 1,
                ));
                let frontier = if to == node { from } else { Some(to) };
                if let Some(f) = frontier
                    && visited.insert(f.clone())
                {
                    queue.push_back((f, depth + 1));
                }
            }
        }
        let total = (!truncated).then_some(steps.len() as u64);
        Ok(Page {
            items: steps,
            next_cursor: None,
            total,
        })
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
            path_evidence: None,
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
        let (mut state, mut detail) =
            classify_index_freshness(current.as_ref(), live.as_ref(), &self.parser_version);
        if state == IndexFreshness::Dirty && self.verified.contains(&repository.id) {
            state = IndexFreshness::Fresh;
            detail = "indexed with uncommitted changes; matches the working tree";
        }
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
        let wants = |r: &str| request.relationships.iter().any(|x| x == r);
        // Callable symbols trace calls by default; types, constants and
        // files trace imports.
        if matches!(request.start, NodeRef::Symbol { .. })
            && (request.relationships.is_empty() || wants(CALLS))
        {
            let (repo, key) = self.symbol_key(&request.start)?;
            if request.relationships.is_empty()
                && !self
                    .call_index(&repo)?
                    .is_callable(&key.path, &key.qualified)
            {
                return self.traverse(
                    &repo,
                    &[key.path],
                    request.direction,
                    request.depth,
                    request.limit,
                    cancel,
                );
            }
            return self.call_trace(
                &repo,
                &[key],
                request.direction,
                request.depth,
                request.limit,
                cancel,
            );
        }
        if !request.relationships.is_empty() && !wants(IMPORTS) {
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
        // Symbols: their callers, and the importers of their file (types and
        // constants are depended on through imports); files: their importers.
        let mut by_repo: BTreeMap<RepositoryId, Vec<String>> = BTreeMap::new();
        let mut symbols: BTreeMap<RepositoryId, Vec<SymbolKey>> = BTreeMap::new();
        for t in &request.targets {
            if matches!(t, NodeRef::Symbol { .. }) {
                let (repo, key) = self.symbol_key(t)?;
                let files = by_repo.entry(repo.clone()).or_default();
                if !files.contains(&key.path) {
                    files.push(key.path.clone());
                }
                symbols.entry(repo).or_default().push(key);
            } else {
                let (repo, path) = self.node_file(t)?;
                by_repo.entry(repo).or_default().push(path);
            }
        }
        let mut items = Vec::new();
        for (repo, keys) in symbols {
            let remaining = request.limit.saturating_sub(items.len() as u32);
            if remaining == 0 {
                break;
            }
            let page = self.call_trace(
                &repo,
                &keys,
                Direction::Incoming,
                request.depth,
                remaining,
                cancel,
            )?;
            items.extend(page.items);
        }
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
