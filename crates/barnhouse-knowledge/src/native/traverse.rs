//! Narrow reads, and the call and import traversals behind traces and impact.

use std::collections::{BTreeSet, HashSet, VecDeque};

use barnhouse_domain::RepositoryId;
use barnhouse_domain::knowledge::{
    BackendError, BackendResult, Direction, EvidenceClass, EvidenceItem, NodeRef, Page, TraceStep,
    symbol_ref,
};
use barnhouse_domain::ports::{GitInspector, IndexStore, SearchStore};
use barnhouse_domain::search::{ImportRow, SnapshotRef};
use barnhouse_shared::CancelToken;

use crate::calls::{CallIndex, Strength, SymbolKey};
use crate::resolve::{is_go, is_python, relative_candidates};

use super::graph::{ImportGraph, Target, import_needles};
use super::{CALLS, IMPORTS, NARROW_CALLER_FILES, NativeBackend, check, store_err, truncate};

/// The files whose depth-1 import traces a narrow graph answers, and it.
pub(super) type NarrowTraceGraph = (BTreeSet<String>, std::rc::Rc<ImportGraph>);

impl<'a, S: IndexStore + SearchStore, G: GitInspector> NativeBackend<'a, S, G> {
    /// The import graph and call index holding what a depth-1 impact on the
    /// files `paths` and the symbols `keys` of them can use, read without
    /// loading the repository. `None` when that cannot be told from the rows
    /// alone (Python and Go resolve against the whole file set).
    pub(super) fn narrow(
        &self,
        repository: &RepositoryId,
        paths: &[String],
        keys: &[SymbolKey],
    ) -> BackendResult<Option<(std::rc::Rc<ImportGraph>, std::rc::Rc<CallIndex>)>> {
        let whole_set = |p: &str| is_python(p) || is_go(p);
        let Some(needles) = import_needles(paths) else {
            return Ok(None);
        };
        let names: BTreeSet<String> = keys
            .iter()
            .map(|k| {
                k.qualified
                    .rsplit('.')
                    .next()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect();
        let names: Vec<String> = names.into_iter().collect();
        let calls = self
            .store
            .current_calls_named(repository, &names)
            .map_err(store_err)?;
        let callers: BTreeSet<&str> = calls.iter().map(|c| c.path.as_str()).collect();
        if callers.len() > NARROW_CALLER_FILES || callers.iter().any(|p| whole_set(p)) {
            return Ok(None);
        }
        let Some(snapshot) = self.store.current_snapshot(repository).map_err(store_err)? else {
            return Ok(None);
        };
        let importers: Vec<String> = callers.iter().map(|p| (*p).to_owned()).collect();
        let mut rows = self
            .store
            .current_imports_matching(repository, &importers, &needles)
            .map_err(store_err)?;
        // A Python or Go import cannot mean one of `paths`.
        rows.retain(|r| !whole_set(&r.path));
        // Names a called name may stand for (`import { a as b }`).
        let mut wanted: BTreeSet<String> = names.iter().cloned().collect();
        for binding in rows.iter().flat_map(|r| &r.bindings) {
            if names.binary_search(&binding.local).is_ok() {
                wanted.insert(binding.imported.clone());
            }
        }
        let symbols = self
            .store
            .current_symbols_named(repository, &wanted.into_iter().collect::<Vec<_>>())
            .map_err(store_err)?;
        let graph = self.narrow_graph(repository, snapshot, rows)?;
        let index = Self::build_calls(&graph, &symbols, calls);
        // A symbol not found by its last name segment needs the full index.
        if !keys.iter().all(|k| index.defines(&k.path, &k.qualified)) {
            return Ok(None);
        }
        Ok(Some((std::rc::Rc::new(graph), std::rc::Rc::new(index))))
    }

    /// The whole import graph and a call index holding only what a depth-1
    /// call trace of `keys` can read: the calls named like the keys and the
    /// symbols those calls can resolve to. Answers like the full index for
    /// those keys (`CallIndex::incoming` reads only calls with the key's last
    /// name, and `resolve` only definitions with that name or an imported
    /// alias of it). `None` (use the full index) when a key or a candidate
    /// call is in Go, or a key is not defined. Never cached: it is partial.
    pub(super) fn half_narrow(
        &self,
        repository: &RepositoryId,
        keys: &[SymbolKey],
    ) -> BackendResult<Option<(std::rc::Rc<ImportGraph>, std::rc::Rc<CallIndex>)>> {
        // Only Python is known to name symbols by the last segment of their
        // qualified name (TS `namespace A.B` does not), and Go is out of scope.
        if keys.is_empty() || keys.iter().any(|k| !is_python(&k.path)) {
            return Ok(None);
        }
        let names: BTreeSet<String> = keys
            .iter()
            .map(|k| {
                k.qualified
                    .rsplit('.')
                    .next()
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect();
        let names: Vec<String> = names.into_iter().collect();
        let calls = self
            .store
            .current_calls_named(repository, &names)
            .map_err(store_err)?;
        if calls.iter().any(|c| !is_python(&c.path)) {
            return Ok(None);
        }
        let callers: BTreeSet<String> = calls.iter().map(|c| c.path.clone()).collect();
        let graph = self.graph(repository)?;
        // Names a called name may stand for (`from x import a as b`).
        let mut wanted: BTreeSet<String> = names.iter().cloned().collect();
        for path in &callers {
            for (_, row) in graph.outgoing.get(path).into_iter().flatten() {
                for b in &row.bindings {
                    if b.imported != "*" && names.binary_search(&b.local).is_ok() {
                        wanted.insert(b.imported.clone());
                    }
                }
            }
        }
        let symbols = self
            .store
            .current_symbols_named(repository, &wanted.into_iter().collect::<Vec<_>>())
            .map_err(store_err)?;
        let index = Self::build_calls_for(&graph, &symbols, calls, Some(&callers));
        if !keys.iter().all(|k| index.defines(&k.path, &k.qualified)) {
            return Ok(None);
        }
        Ok(Some((graph, std::rc::Rc::new(index))))
    }

    /// The import graph of `rows` alone, resolved against the files they can
    /// name (whole-repository resolution is not needed for relative imports).
    pub(super) fn narrow_graph(
        &self,
        repository: &RepositoryId,
        snapshot: barnhouse_domain::SnapshotSummary,
        rows: Vec<ImportRow>,
    ) -> BackendResult<ImportGraph> {
        let candidates: BTreeSet<String> = rows
            .iter()
            .flat_map(|r| relative_candidates(&r.path, &r.specifier))
            .collect();
        let existing: BTreeSet<String> = self
            .store
            .current_paths_among(repository, &candidates.into_iter().collect::<Vec<_>>())
            .map_err(store_err)?
            .into_iter()
            .collect();
        let snapshot = SnapshotRef {
            repository_id: repository.clone(),
            snapshot_id: snapshot.id,
            commit_sha: snapshot.commit_sha,
        };
        // Never Go (see `narrow`), so no symbols are read.
        self.build_graph(repository, Some(snapshot), &existing, rows, &mut None)
    }

    /// Read the import rows a depth-1 trace of `paths` can use, in both
    /// directions, instead of the whole repository. `None` when that cannot
    /// be told from the rows alone.
    pub(super) fn narrow_trace_graph(
        &self,
        repository: &RepositoryId,
        paths: &[String],
    ) -> BackendResult<Option<ImportGraph>> {
        let Some(needles) = import_needles(paths) else {
            return Ok(None);
        };
        let Some(snapshot) = self.store.current_snapshot(repository).map_err(store_err)? else {
            return Ok(None);
        };
        let mut rows = self
            .store
            .current_imports_matching(repository, paths, &needles)
            .map_err(store_err)?;
        // A Python or Go import cannot mean one of `paths`.
        rows.retain(|r| !is_python(&r.path) && !is_go(&r.path));
        self.narrow_graph(repository, snapshot, rows).map(Some)
    }

    /// A symbol start node as a call-graph key (not checked to exist).
    pub(super) fn symbol_key(&self, node: &NodeRef) -> BackendResult<(RepositoryId, SymbolKey)> {
        let NodeRef::Symbol { qualified_name, .. } = node else {
            return Err(BackendError::InvalidRequest("expected a symbol".into()));
        };
        let (repo, path) = self.node_file(node)?;
        Ok((
            repo,
            SymbolKey {
                path,
                qualified: qualified_name.clone(),
            },
        ))
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "takes more arguments than clippy allows; kept from the original allow"
    )]
    pub(super) fn call_step(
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
    #[expect(
        clippy::too_many_arguments,
        reason = "takes more arguments than clippy allows; kept from the original allow"
    )]
    pub(super) fn call_trace(
        &self,
        (graph, index): (&ImportGraph, &CallIndex),
        repository: &RepositoryId,
        starts: &[SymbolKey],
        direction: Direction,
        max_depth: u8,
        limit: u32,
        cancel: &CancelToken,
    ) -> BackendResult<Page<TraceStep>> {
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
    pub(super) fn node_file(&self, node: &NodeRef) -> BackendResult<(RepositoryId, String)> {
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

    pub(super) fn import_step(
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
    #[expect(
        clippy::too_many_arguments,
        reason = "takes more arguments than clippy allows; kept from the original allow"
    )]
    pub(super) fn traverse(
        &self,
        graph: &ImportGraph,
        repository: &RepositoryId,
        starts: &[String],
        direction: Direction,
        max_depth: u8,
        limit: u32,
        cancel: &CancelToken,
    ) -> BackendResult<Page<TraceStep>> {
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
                    self.import_step(graph, repository, &from, &target, row, depth + 1)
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
