//! The import graph of a repository's current snapshot, and resolving import rows into it.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::rc::Rc;

use barnhouse_domain::RepositoryId;
use barnhouse_domain::knowledge::BackendResult;
use barnhouse_domain::ports::{GitInspector, IndexStore, SearchStore};
use barnhouse_domain::search::{ImportRow, SnapshotRef, SymbolHit};

use crate::resolve::{
    GoTarget, PyTarget, PythonSuffixes, SpecifierKind, classify, dir_of, is_go, is_python,
    resolve_go, resolve_python, resolve_relative,
};

use super::{NativeBackend, store_err};

/// Python rows whose names were all submodules are replaced by the `split`
/// rows of those submodules.
pub(super) fn drop_replaced_rows(rows: &mut Vec<ImportRow>, split: &[ImportRow]) {
    let split_at: HashSet<(&str, u32)> = split.iter().map(|s| (s.path.as_str(), s.line)).collect();
    rows.retain(|r| {
        !(is_python(&r.path)
            && r.bindings.is_empty()
            && split_at.contains(&(r.path.as_str(), r.line)))
    });
}

/// Directed import graph of one repository's current snapshot.
pub(super) struct ImportGraph {
    pub(super) snapshot: Option<SnapshotRef>,
    /// importer path → (target, import row). An import row is shared by every
    /// edge it fans out to (a Go import reaches each file of a package).
    pub(super) outgoing: BTreeMap<String, Vec<(Target, Rc<ImportRow>)>>,
    /// target path → (importer path, import row)
    pub(super) incoming: BTreeMap<String, Vec<(String, Rc<ImportRow>)>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Target {
    File(String),
    Package(String),
}

/// Names a relative import can use to mean one of `paths`: the file or its
/// directory (`index`), or ending in `.`/`..` (`..` can mean `a.ts` or
/// `a/index.ts`; checked in the query). `None` when that cannot be told
/// from the rows alone (Python and Go resolve against the whole file set).
pub(super) fn import_needles(paths: &[String]) -> Option<Vec<String>> {
    let mut needles = BTreeSet::new();
    for path in paths {
        let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
        let stem = name.split('.').next().unwrap_or_default();
        if is_python(path) || is_go(path) || stem.is_empty() {
            return None;
        }
        needles.insert(stem.to_owned());
        if stem == "index" {
            let parent = dir.rsplit('/').next().unwrap_or_default();
            if !parent.is_empty() {
                needles.insert(parent.to_owned());
            }
        }
    }
    Some(needles.into_iter().collect())
}

impl<'a, S: IndexStore + SearchStore, G: GitInspector> NativeBackend<'a, S, G> {
    pub(super) fn graph(
        &self,
        repository: &RepositoryId,
    ) -> BackendResult<std::rc::Rc<ImportGraph>> {
        self.graph_reading(repository, &mut None)
    }

    /// [`graph`](Self::graph) for a caller that already holds the repository's
    /// symbols in `symbols`: Go modules are then filtered from them. With
    /// `None`, only the `go.mod` module rows are queried.
    pub(super) fn graph_reading(
        &self,
        repository: &RepositoryId,
        symbols: &mut Option<Vec<SymbolHit>>,
    ) -> BackendResult<std::rc::Rc<ImportGraph>> {
        if let Some(g) = self.graph_cache.borrow().get(repository) {
            return Ok(std::rc::Rc::clone(g));
        }
        let files = self.store.current_files(repository).map_err(store_err)?;
        let snapshot = files.first().map(|f| f.snapshot.clone());
        let paths: BTreeSet<String> = files.into_iter().map(|f| f.path).collect();
        let rows = self.store.current_imports(repository).map_err(store_err)?;
        let graph =
            std::rc::Rc::new(self.build_graph(repository, snapshot, &paths, rows, symbols)?);
        self.graph_cache
            .borrow_mut()
            .insert(repository.clone(), std::rc::Rc::clone(&graph));
        Ok(graph)
    }

    /// Resolve import `rows` against the file set `paths`.
    pub(super) fn build_graph(
        &self,
        repository: &RepositoryId,
        snapshot: Option<SnapshotRef>,
        paths: &BTreeSet<String>,
        mut rows: Vec<ImportRow>,
        symbols: &mut Option<Vec<SymbolHit>>,
    ) -> BackendResult<ImportGraph> {
        let mut graph = ImportGraph {
            snapshot,
            outgoing: BTreeMap::new(),
            incoming: BTreeMap::new(),
        };
        // Python `from pkg import name`: a name that is a submodule
        // (`pkg/name.py`) gets its own import of that module.
        let suffixes = PythonSuffixes::new(paths);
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
                match resolve_python(&template.path, &sub, paths, &suffixes) {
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
        drop_replaced_rows(&mut rows, &split);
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
            match symbols {
                // Already read by the caller: filter, read nothing twice.
                Some(symbols) => {
                    for s in symbols.iter() {
                        if s.kind == barnhouse_domain::SymbolKind::Module
                            && (s.path == "go.mod" || s.path.ends_with("/go.mod"))
                        {
                            go_modules.push((dir_of(&s.path).to_owned(), s.qualified_name.clone()));
                        }
                    }
                }
                None => {
                    for (path, qualified) in self
                        .store
                        .current_go_modules(repository)
                        .map_err(store_err)?
                    {
                        go_modules.push((dir_of(&path).to_owned(), qualified));
                    }
                }
            }
        }
        for row in rows {
            let row = Rc::new(row);
            if is_go(&row.path) {
                let targets = match resolve_go(&row.specifier, &go_modules, &go_packages) {
                    GoTarget::Files(files) => files.into_iter().map(Target::File).collect(),
                    GoTarget::External => vec![Target::Package(row.specifier.clone())],
                };
                // A row with no target leaves no `outgoing` entry for its importer
                // (the entry used to be created once per target, so none was made).
                if targets.is_empty() {
                    continue;
                }
                let outgoing = graph.outgoing.entry(row.path.clone()).or_default();
                for target in targets {
                    if let Target::File(path) = &target {
                        // The key is allocated only when it is new.
                        let edge = (row.path.clone(), Rc::clone(&row));
                        match graph.incoming.get_mut(path) {
                            Some(edges) => edges.push(edge),
                            None => {
                                graph.incoming.insert(path.clone(), vec![edge]);
                            }
                        }
                    }
                    outgoing.push((target, Rc::clone(&row)));
                }
                continue;
            }
            let target = if is_python(&row.path) {
                match resolve_python(&row.path, &row.specifier, paths, &suffixes) {
                    Some(PyTarget::File(path)) => Target::File(path),
                    Some(PyTarget::Package(name)) => Target::Package(name),
                    None => continue,
                }
            } else {
                match classify(&row.specifier) {
                    SpecifierKind::Relative => {
                        match resolve_relative(&row.path, &row.specifier, paths) {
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
                    .push((row.path.clone(), Rc::clone(&row)));
            }
            graph
                .outgoing
                .entry(row.path.clone())
                .or_default()
                .push((target, row));
        }
        Ok(graph)
    }
}
