//! Change intelligence (ADR 0023): what changed between a repository's
//! previous and current index, at file and symbol level, and what depends
//! on it. Definitions are compared by the hash of their source, so a moved
//! but unchanged function is not reported as changed.

use std::collections::{BTreeMap, BTreeSet};

use barnhouse_config as config;
use barnhouse_domain::index::SnapshotSummary;
use barnhouse_domain::ports::{GitInspector, IndexStore, OpenMode, StoreProvider};
use barnhouse_domain::{RepositoryId, SymbolKind};
use barnhouse_shared::CancelToken;
use barnhouse_workspace::WorkspaceLayout;
use serde::Serialize;

use crate::edit_context::{Dependent, LocalEditContextService};
use crate::error::{AppError, AppResult};

/// Changed symbols whose dependents are looked up, per repository.
pub const MAX_TRACED_SYMBOLS: usize = 50;
/// Changed files whose dependents are looked up, per repository.
pub const MAX_TRACED_FILES: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    Added,
    Removed,
    Modified,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileDelta {
    pub path: String,
    pub change: Change,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SymbolDelta {
    pub path: String,
    pub qualified_name: String,
    pub kind: SymbolKind,
    pub change: Change,
}

#[derive(Debug, Clone, Serialize)]
pub struct RepositoryChanges {
    pub repository_id: RepositoryId,
    /// The index compared from (previous complete snapshot).
    pub from: Option<SnapshotSummary>,
    /// The current index.
    pub to: Option<SnapshotSummary>,
    pub files: Vec<FileDelta>,
    pub symbols: Vec<SymbolDelta>,
    /// Code (in any repository) that imports a modified file or calls a
    /// modified symbol. Callers of removed code cannot be resolved against
    /// the current index; a warning says so.
    pub dependents: Vec<Dependent>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ChangesRequest {
    /// Empty means every registered repository.
    pub repositories: Vec<RepositoryId>,
    /// Look up dependents of what changed.
    pub dependents: bool,
}

pub trait ChangeService {
    /// Per repository: the previous and current index compared.
    fn changes(
        &self,
        layout: &WorkspaceLayout,
        request: &ChangesRequest,
        cancel: &CancelToken,
    ) -> AppResult<Vec<RepositoryChanges>>;
}

#[derive(Debug, Clone)]
pub struct LocalChangeService<P, G> {
    stores: P,
    edit: LocalEditContextService<P, G>,
}

impl<P, G> LocalChangeService<P, G>
where
    P: StoreProvider<Store: crate::stores::EditStores> + Clone,
    G: GitInspector + Clone,
{
    pub fn new(stores: P, git: G) -> Self {
        Self {
            edit: LocalEditContextService::new(stores.clone(), git),
            stores,
        }
    }
}

/// A definition as stored: its kind, the hash of its source, and its
/// declaration header.
struct Def {
    kind: SymbolKind,
    hash: String,
    signature: Option<String>,
}

/// Definitions of a stored file by qualified name (API endpoints are routes,
/// not definitions).
fn defs(f: &barnhouse_domain::index::StoredFile) -> BTreeMap<String, Def> {
    f.extraction
        .symbols
        .iter()
        .filter(|s| s.kind != SymbolKind::ApiEndpoint)
        .map(|s| {
            (
                s.qualified_name.clone(),
                Def {
                    kind: s.kind,
                    hash: s.content_hash.clone(),
                    signature: s.signature.clone(),
                },
            )
        })
        .collect()
}

/// Symbol changes within one file. A type's source hash covers its
/// members, so a type whose own declaration is unchanged and that has a
/// modified member is not reported itself: the member is.
fn symbol_deltas(
    path: &str,
    before: &BTreeMap<String, Def>,
    after: &BTreeMap<String, Def>,
) -> Vec<SymbolDelta> {
    let mut out = Vec::new();
    for (q, d) in after {
        let change = match before.get(q) {
            None => Some(Change::Added),
            Some(b) if b.hash != d.hash => Some(Change::Modified),
            Some(_) => None,
        };
        if let Some(change) = change {
            out.push(SymbolDelta {
                path: path.to_owned(),
                qualified_name: q.clone(),
                kind: d.kind,
                change,
            });
        }
    }
    for (q, d) in before.iter().filter(|(q, _)| !after.contains_key(*q)) {
        out.push(SymbolDelta {
            path: path.to_owned(),
            qualified_name: q.clone(),
            kind: d.kind,
            change: Change::Removed,
        });
    }
    // Every enclosing name of a member that changed in any way.
    let mut enclosing = BTreeSet::new();
    for s in &out {
        let mut q = s.qualified_name.as_str();
        while let Some((parent, _)) = q.rsplit_once('.') {
            enclosing.insert(parent.to_owned());
            q = parent;
        }
    }
    out.retain(|s| {
        s.change != Change::Modified
            || !enclosing.contains(&s.qualified_name)
            || before.get(&s.qualified_name).map(|d| &d.signature)
                != after.get(&s.qualified_name).map(|d| &d.signature)
    });
    out
}

fn store_error(what: &str, e: barnhouse_domain::ports::StoreError) -> AppError {
    AppError::store(what, e)
}

type Diff = (Vec<FileDelta>, Vec<SymbolDelta>);

/// Compare two snapshots of one repository. `None` when either snapshot
/// recorded files but its file list is gone (pruned), which would
/// otherwise look like every file was added or removed.
fn diff<S: IndexStore>(
    store: &S,
    from: &SnapshotSummary,
    to: &SnapshotSummary,
) -> AppResult<Option<Diff>> {
    let versions = |s: &SnapshotSummary, what: &str| -> AppResult<BTreeMap<String, String>> {
        Ok(store
            .snapshot_versions(&s.id)
            .map_err(|e| store_error(what, e))?
            .into_iter()
            .map(|f| (f.path, f.content_hash))
            .collect())
    };
    let old = versions(from, "cannot read the previous index")?;
    let new = versions(to, "cannot read the current index")?;
    if (old.is_empty() && from.file_count > 0) || (new.is_empty() && to.file_count > 0) {
        return Ok(None);
    }
    let mut files = Vec::new();
    for (path, hash) in &new {
        match old.get(path) {
            None => files.push(FileDelta {
                path: path.clone(),
                change: Change::Added,
            }),
            Some(h) if h != hash => files.push(FileDelta {
                path: path.clone(),
                change: Change::Modified,
            }),
            Some(_) => {}
        }
    }
    for path in old.keys().filter(|p| !new.contains_key(*p)) {
        files.push(FileDelta {
            path: path.clone(),
            change: Change::Removed,
        });
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));

    let mut symbols = Vec::new();
    for f in &files {
        let load = |snap: &SnapshotSummary| -> AppResult<BTreeMap<String, Def>> {
            Ok(store
                .snapshot_file(&snap.id, &f.path)
                .map_err(|e| store_error("cannot read a stored file", e))?
                .map(|x| defs(&x))
                .unwrap_or_default())
        };
        let before = if f.change == Change::Added {
            BTreeMap::new()
        } else {
            load(from)?
        };
        let after = if f.change == Change::Removed {
            BTreeMap::new()
        } else {
            load(to)?
        };
        symbols.extend(symbol_deltas(&f.path, &before, &after));
    }
    Ok(Some((files, symbols)))
}

impl<P, G> ChangeService for LocalChangeService<P, G>
where
    P: StoreProvider<Store: crate::stores::EditStores> + Clone,
    G: GitInspector + Clone,
{
    fn changes(
        &self,
        layout: &WorkspaceLayout,
        request: &ChangesRequest,
        cancel: &CancelToken,
    ) -> AppResult<Vec<RepositoryChanges>> {
        let cfg = config::load(&layout.config_path())?;
        for r in &request.repositories {
            if !cfg.repositories.iter().any(|e| e.id == r.as_str()) {
                return Err(AppError::InvalidInput(
                    barnhouse_shared::hints::unknown_repository(
                        r.as_str(),
                        "is not registered",
                        cfg.repositories.iter().map(|e| e.id.as_str()),
                    ),
                ));
            }
        }
        let store = self
            .stores
            .open(&layout.database_path(&cfg), OpenMode::ReadOnly)
            .map_err(|e| store_error("cannot open workspace database", e))?;
        let mut out = Vec::new();
        for entry in &cfg.repositories {
            let Ok(repo) = RepositoryId::new(entry.id.clone()) else {
                continue;
            };
            if !request.repositories.is_empty() && !request.repositories.contains(&repo) {
                continue;
            }
            let to = store
                .current_snapshot(&repo)
                .map_err(|e| store_error("snapshot lookup failed", e))?;
            let from = store
                .previous_snapshot(&repo)
                .map_err(|e| store_error("snapshot lookup failed", e))?;
            let mut changes = RepositoryChanges {
                repository_id: repo.clone(),
                from: from.clone(),
                to: to.clone(),
                files: vec![],
                symbols: vec![],
                dependents: vec![],
                warnings: vec![],
            };
            match (&from, &to) {
                _ if cancel.is_cancelled() => {
                    changes.warnings.push("cancelled before comparing".into())
                }
                (Some(f), Some(t)) => {
                    if f.parser_version != t.parser_version {
                        changes.warnings.push(format!(
                            "the parser changed between the two indexes ({} → {}); files are \
                             compared by content, symbols as each parser extracted them",
                            f.parser_version, t.parser_version
                        ));
                    }
                    match diff(&store, f, t) {
                        Ok(Some((files, symbols))) => {
                            changes.files = files;
                            changes.symbols = symbols;
                        }
                        Ok(None) => changes.warnings.push(
                            "the previous index no longer keeps its file list: re-index to compare"
                                .into(),
                        ),
                        Err(e) => changes.warnings.push(format!("not compared: {e}")),
                    }
                }
                (None, Some(_)) => changes
                    .warnings
                    .push("indexed once: there is no previous index to compare with".into()),
                _ => changes.warnings.push("not indexed".into()),
            }
            if request.dependents && !cancel.is_cancelled() {
                trace_dependents(&self.edit, layout, &repo, &mut changes, cancel);
            }
            out.push(changes);
        }
        Ok(out)
    }
}

/// Fill in `changes.dependents`: importers of each modified file and
/// callers of its modified symbols. Calls are resolved against the current
/// index, where removed definitions no longer exist, so neither removed
/// symbols nor removed files can be traced; that is reported as a warning.
fn trace_dependents<P, G>(
    edit: &LocalEditContextService<P, G>,
    layout: &WorkspaceLayout,
    repo: &RepositoryId,
    changes: &mut RepositoryChanges,
    cancel: &CancelToken,
) where
    P: StoreProvider<Store: crate::stores::EditStores> + Clone,
    G: GitInspector + Clone,
{
    let removed_symbols = changes
        .symbols
        .iter()
        .filter(|s| s.change == Change::Removed)
        .count();
    let removed_files = changes
        .files
        .iter()
        .filter(|f| f.change == Change::Removed)
        .count();
    if removed_symbols + removed_files > 0 {
        changes.warnings.push(format!(
            "dependents of removed code are not traced ({removed_symbols} symbol(s), \
             {removed_files} file(s)): search for their names before relying on this list"
        ));
    }
    let modified: Vec<String> = changes
        .files
        .iter()
        .filter(|f| f.change == Change::Modified)
        .map(|f| f.path.clone())
        .collect();
    if modified.len() > MAX_TRACED_FILES {
        changes.warnings.push(format!(
            "dependents were looked up for the first {MAX_TRACED_FILES} of {} modified files only",
            modified.len()
        ));
    }
    let mut seen = BTreeSet::new();
    for path in modified.iter().take(MAX_TRACED_FILES) {
        if cancel.is_cancelled() {
            changes
                .warnings
                .push("cancelled: the list of dependents is incomplete".into());
            return;
        }
        let all: Vec<&SymbolDelta> = changes
            .symbols
            .iter()
            .filter(|s| &s.path == path && s.change == Change::Modified)
            .collect();
        if all.len() > MAX_TRACED_SYMBOLS {
            changes.warnings.push(format!(
                "{path}: callers were looked up for the first {MAX_TRACED_SYMBOLS} of {} \
                 modified symbols only",
                all.len()
            ));
        }
        let symbols: Vec<String> = all
            .iter()
            .take(MAX_TRACED_SYMBOLS)
            .map(|s| s.qualified_name.clone())
            .collect();
        let mut warnings = Vec::new();
        let (deps, truncated) =
            edit.dependents_of(layout, repo, path, &symbols, &mut warnings, cancel);
        if truncated {
            warnings.push(format!(
                "{path}: dependents were cut at the limit; use barnhouse_trace (CLI: `barnhouse impact`) for all"
            ));
        }
        for w in warnings {
            if !changes.warnings.contains(&w) {
                changes.warnings.push(w);
            }
        }
        for d in deps {
            if seen.insert(d.clone()) {
                changes.dependents.push(d);
            }
        }
    }
}

#[cfg(test)]
#[path = "changes_tests.rs"]
mod tests;
