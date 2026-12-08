//! Code that may still use a removed or renamed definition. The current
//! index cannot resolve a name that no longer exists, so stored imports and
//! call sites are matched by name, and every match is marked inferred.

use std::collections::{BTreeSet, HashMap};

use barnhouse_domain::ports::{IndexStore, SearchStore};
use barnhouse_domain::search::{CallRow, ImportRow};
use barnhouse_domain::{ExportKind, FileStatus, RepositoryId, StoredFile};

use crate::edit_context::{Dependent, definitions};
use crate::error::{AppError, AppResult};

/// Removed names matched per file.
const MAX_NAMES: usize = 8;
/// Places reported.
const MAX_PLACES: usize = 20;
/// Shorter names match too much by chance.
const MIN_NAME_CHARS: usize = 3;

fn last(qualified: &str) -> &str {
    qualified.rsplit('.').next().unwrap_or(qualified)
}

/// Qualified names defined in the previous index of the file and neither
/// defined nor passed on (re-exported, imported) by the current one. Nothing
/// while either version does not parse cleanly: a half-typed edit is not a
/// removal.
pub(crate) fn removed_definitions<S: IndexStore>(
    store: &S,
    repo: &RepositoryId,
    now: &StoredFile,
) -> AppResult<Vec<String>> {
    let err = |e| AppError::store("snapshot lookup failed", e);
    if now.status != FileStatus::Parsed {
        return Ok(Vec::new());
    }
    let Some(prev) = store.previous_snapshot(repo).map_err(err)? else {
        return Ok(Vec::new());
    };
    let Some(old) = store.snapshot_file(&prev.id, &now.path).map_err(err)? else {
        return Ok(Vec::new());
    };
    if old.status != FileStatus::Parsed {
        return Ok(Vec::new());
    }
    let current = definitions(&now.extraction);
    let x = &now.extraction;
    let kept: BTreeSet<&str> = current
        .keys()
        .map(|q| last(q))
        .chain(x.exports.iter().map(|e| e.name.as_str()))
        .chain(
            x.imports
                .iter()
                .flat_map(|i| i.bindings.iter().map(|b| b.local.as_str())),
        )
        .collect();
    let mut removed: Vec<String> = definitions(&old.extraction)
        .into_keys()
        .filter(|q| !kept.contains(last(q)) && last(q).chars().count() >= MIN_NAME_CHARS)
        .collect();
    // Top-level names first: only those can be imported.
    removed.sort_by(|a, b| (a.contains('.'), a).cmp(&(b.contains('.'), b)));
    Ok(removed)
}

/// Source files whose names can refer to each other.
fn family(path: &str) -> u8 {
    match path.rsplit_once('.').map(|x| x.1) {
        Some("py" | "pyi") => 1,
        Some("go") => 2,
        _ => 0,
    }
}

fn directory(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |x| x.0)
}

/// What the repository still says about the edited file.
struct Edited<'a> {
    file: &'a StoredFile,
    /// Files known to import it.
    importers: &'a BTreeSet<String>,
    /// Names still defined anywhere in the repository.
    defined: BTreeSet<String>,
}

impl Edited<'_> {
    /// Whether `from` sees the file's names: it imports the file, or is in
    /// the same Go package.
    fn reaches(&self, from: &str) -> bool {
        self.importers.contains(from)
            || family(&self.file.path) == 2 && directory(from) == directory(&self.file.path)
    }

    fn comparable(&self, from: &str) -> bool {
        from != self.file.path && family(from) == family(&self.file.path)
    }

    /// An importer may name it even when another file now defines it. Other
    /// files only when nothing does, and for JavaScript only through a
    /// relative path (a package of that name is someone else's).
    fn import_of(&self, row: &ImportRow, name: &str) -> bool {
        if !row.bindings.iter().any(|b| b.imported == name) {
            return false;
        }
        let star = self
            .file
            .extraction
            .exports
            .iter()
            .any(|e| e.kind == ExportKind::All);
        if self.importers.contains(&row.path) {
            return !(star && self.defined.contains(name));
        }
        !self.defined.contains(name) && (family(&row.path) != 0 || row.specifier.starts_with('.'))
    }

    /// Only names nothing else defines. A method (`list.find()`), or a call
    /// on some object, must also come from a file that sees this one.
    fn call_of(&self, call: &CallRow, name: &str) -> bool {
        let short = last(name);
        call.callee == short
            && !self.defined.contains(short)
            && (self.reaches(&call.path) || !name.contains('.') && call.receiver.is_none())
    }
}

/// Imports and calls elsewhere in the repository that name one of `removed`,
/// and whether more were found than returned. `importers` are the files
/// known to import the edited file.
pub(crate) fn users_of_removed<S: SearchStore>(
    store: &S,
    repo: &RepositoryId,
    file: &StoredFile,
    removed: &[String],
    importers: &BTreeSet<String>,
) -> AppResult<(Vec<Dependent>, bool)> {
    let err = |e| AppError::store("index lookup failed", e);
    let removed = &removed[..removed.len().min(MAX_NAMES)];
    // Only rows naming one of these are read: no repository-wide loads.
    let short: Vec<String> = removed.iter().map(|q| last(q).to_owned()).collect();
    let edited = Edited {
        file,
        importers,
        defined: store
            .current_symbols_named(repo, &short)
            .map_err(err)?
            .into_iter()
            .map(|s| s.name)
            .collect(),
    };
    let dependent =
        |from: &str, line: u32, caller: Option<&String>, kind: &str, name: &str| Dependent {
            repository_id: repo.to_string(),
            path: from.to_owned(),
            line: Some(line),
            caller: caller.cloned(),
            relationship: kind.to_owned(),
            target: name.to_owned(),
            inferred: true,
        };
    let mut out = BTreeSet::new();
    // (file, local name) bound to something else, e.g. a default import or
    // a package's function of that name: its calls are not about these.
    let mut bound_elsewhere: HashMap<String, BTreeSet<String>> = HashMap::new();
    for row in store.current_imports_binding(repo, &short).map_err(err)? {
        if !edited.comparable(&row.path) {
            continue;
        }
        for b in &row.bindings {
            let elsewhere = b.imported != b.local
                || !edited.reaches(&row.path) && !edited.import_of(&row, &b.imported);
            if elsewhere {
                bound_elsewhere
                    .entry(row.path.clone())
                    .or_default()
                    .insert(b.local.clone());
            }
        }
        for name in removed.iter().filter(|q| !q.contains('.')) {
            if edited.import_of(&row, name) {
                out.insert(dependent(
                    &row.path,
                    row.line,
                    None,
                    "imports_removed",
                    name,
                ));
            }
        }
    }
    for call in store.current_calls_named(repo, &short).map_err(err)? {
        if !edited.comparable(&call.path) {
            continue;
        }
        for name in removed {
            let other = bound_elsewhere
                .get(&call.path)
                .is_some_and(|l| l.contains(last(name)));
            if !other && edited.call_of(&call, name) {
                out.insert(dependent(
                    &call.path,
                    call.line,
                    call.caller.as_ref(),
                    "calls_removed",
                    name,
                ));
            }
        }
    }
    let more = out.len() > MAX_PLACES;
    Ok((out.into_iter().take(MAX_PLACES).collect(), more))
}
