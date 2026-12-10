//! Tests affected by a diff (ADR 0039): changed files, their reverse import
//! closure, and the test paths in it. Anything the import graph cannot
//! answer for becomes "run everything" with the reason; an empty reason list
//! is the only case where the test list may be used to skip tests.
//!
//! Static imports are all that is followed: tests that reach code through
//! configuration, path aliases, the package's own name, reflection or data
//! files are not found.

use std::collections::{BTreeMap, BTreeSet};

use barnhouse_domain::knowledge::EvidenceFreshness;
use barnhouse_domain::ports::{ChangedPath, FileStatus as ChangeStatus};
use barnhouse_domain::{FileStatus, Language, RepositoryId};
use serde::Serialize;

use crate::paths::is_test_path;

/// Files followed before the closure counts as truncated.
const MAX_CLOSURE: usize = 5_000;
/// Test files listed before the answer becomes "run everything".
pub const MAX_TESTS: usize = 200;
/// Reasons listed per repository; the rest are counted.
const MAX_REASONS: usize = 5;

#[derive(Debug, Clone, Serialize)]
pub struct AffectedTests {
    pub repository_id: String,
    /// Commit the working tree was compared with.
    pub compared_to: Option<String>,
    pub changed_files: usize,
    /// Why every test must run. Empty: `tests` is the answer.
    pub run_everything: Vec<String>,
    pub tests: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AffectedReport {
    pub repositories: Vec<AffectedTests>,
}

/// `run everything, because …` or the test paths, one per line.
pub fn render(report: &AffectedReport) -> String {
    let mut out = String::new();
    for r in &report.repositories {
        let repo = &r.repository_id;
        if !r.run_everything.is_empty() {
            out.push_str(&format!(
                "{repo}: run everything, because {}\n",
                r.run_everything.join("; ")
            ));
        } else if r.tests.is_empty() {
            out.push_str(&format!(
                "{repo}: no tests import the {} changed file(s)\n",
                r.changed_files
            ));
        } else {
            out.push_str(&format!(
                "{repo}: {} affected test file(s)\n",
                r.tests.len()
            ));
            for t in &r.tests {
                out.push_str(&format!("  {}\n", crate::edit_context::one_line(t)));
            }
        }
        for n in &r.notes {
            out.push_str(&format!("note: {n}\n"));
        }
    }
    out
}

/// Manifests, lock files and build or test configuration: they can change
/// what any test does without being imported by it.
fn is_configuration(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let stem_ext = name.rsplit_once('.');
    matches!(
        name.as_str(),
        "package.json"
            | "package-lock.json"
            | "npm-shrinkwrap.json"
            | "pnpm-lock.yaml"
            | "pnpm-workspace.yaml"
            | "yarn.lock"
            | "bun.lock"
            | "bun.lockb"
            | "go.mod"
            | "go.sum"
            | "go.work"
            | "cargo.toml"
            | "cargo.lock"
            | "pyproject.toml"
            | "setup.py"
            | "setup.cfg"
            | "pipfile"
            | "pipfile.lock"
            | "poetry.lock"
            | "uv.lock"
            | "tox.ini"
            | "pytest.ini"
            | "conftest.py"
            | "makefile"
    ) || name.starts_with('.')
        || path.starts_with(".github/")
        || (name.starts_with("tsconfig") || name.starts_with("jsconfig")) && name.ends_with(".json")
        || name.starts_with("requirements") && name.ends_with(".txt")
        || stem_ext.is_some_and(|(stem, ext)| {
            matches!(ext, "js" | "ts" | "mjs" | "cjs" | "mts" | "cts")
                && (stem.ends_with(".config")
                    || stem.ends_with(".setup")
                    || stem.ends_with(".workspace"))
        })
}

/// Prose outside test directories and hidden directories (fixtures, test data
/// and tool configuration stay blockers).
fn is_documentation(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| matches!(ext, "md" | "mdx" | "rst"))
        && !path.split('/').any(|part| part.starts_with('.'))
        && !is_test_path(path)
}

fn is_test_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    is_test_path(path)
        || name.ends_with(".py") && (name.starts_with("test_") || name.ends_with("_test.py"))
}

/// Languages whose imports the native index resolves.
fn follows_imports(language: Language) -> bool {
    matches!(
        language,
        Language::TypeScript | Language::JavaScript | Language::Python | Language::Go
    )
}

fn dir_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(d, _)| d)
}

/// Why `change` cannot be answered from the import graph, if it cannot.
fn blocker(
    change: &ChangedPath,
    files: &BTreeMap<String, (Language, FileStatus)>,
) -> Option<String> {
    let path = crate::edit_context::one_line(&change.path);
    if change.status == ChangeStatus::Deleted {
        return Some(format!("{path} was deleted or renamed"));
    }
    if is_configuration(&change.path) {
        return Some(format!("{path} is a manifest or configuration file"));
    }
    match files.get(&change.path) {
        None => Some(format!("{path} is not indexed")),
        Some((language, status))
            if !follows_imports(*language) || *status != FileStatus::Parsed =>
        {
            Some(format!("{path} is not fully parsed"))
        }
        Some(_) => None,
    }
}

/// Files that are changed or import (transitively) a changed file. `None`
/// when more than [`MAX_CLOSURE`] files are reached.
fn closure(
    changed: impl Iterator<Item = String>,
    importers: &BTreeMap<String, BTreeSet<String>>,
    files: &BTreeMap<String, (Language, FileStatus)>,
) -> Option<BTreeSet<String>> {
    let mut seen = BTreeSet::new();
    let mut queue: Vec<String> = Vec::new();
    for path in changed {
        // Importing any module of a Python package runs its `__init__.py`.
        if path == "__init__.py" || path.ends_with("/__init__.py") {
            let dir = dir_of(&path);
            queue.extend(
                files
                    .keys()
                    .filter(|p| p.ends_with(".py"))
                    .filter(|p| dir.is_empty() || p.starts_with(&format!("{dir}/")))
                    .cloned(),
            );
        }
        queue.push(path);
    }
    while let Some(path) = queue.pop() {
        if !seen.insert(path.clone()) {
            continue;
        }
        if seen.len() > MAX_CLOSURE {
            return None;
        }
        queue.extend(importers.get(&path).into_iter().flatten().cloned());
        // A Go package's files, tests included, use each other without
        // imports; a test file is not used by its neighbours.
        if path.ends_with(".go") && !path.ends_with("_test.go") {
            let dir = dir_of(&path);
            queue.extend(
                files
                    .keys()
                    .filter(|p| p.ends_with(".go") && dir_of(p) == dir)
                    .cloned(),
            );
        }
    }
    Some(seen)
}

/// The answer for one repository from its diff and current index.
pub(crate) fn select(
    repository: &RepositoryId,
    compared_to: Option<String>,
    changes: &[ChangedPath],
    files: &BTreeMap<String, (Language, FileStatus)>,
    importers: &BTreeMap<String, BTreeSet<String>>,
    freshness: EvidenceFreshness,
) -> AffectedTests {
    let mut out = AffectedTests {
        repository_id: repository.to_string(),
        compared_to,
        changed_files: changes.len(),
        run_everything: Vec::new(),
        tests: Vec::new(),
        notes: Vec::new(),
    };
    if changes.is_empty() {
        return out;
    }
    if freshness != EvidenceFreshness::Fresh {
        out.run_everything
            .push("the index could not be brought up to date".into());
        return out;
    }
    // Prose is not imported; a test that reads one (a doctest, a snapshot of
    // a README) is not found, which the note says.
    // Prose beside a test file stays a blocker: tests read it (zod's
    // `api.test.ts` checks `api.mdx` in its own directory).
    let (docs, changes): (Vec<&ChangedPath>, Vec<&ChangedPath>) = changes.iter().partition(|c| {
        is_documentation(&c.path) && {
            let dir = dir_of(&c.path);
            !files.keys().any(|p| dir_of(p) == dir && is_test_file(p))
        }
    });
    if !docs.is_empty() {
        out.notes.push(format!(
            "{} documentation file(s) (.md, .mdx, .rst) were assumed not to affect tests",
            docs.len()
        ));
    }
    if changes.is_empty() {
        return out;
    }
    let mut reasons: Vec<String> = changes
        .iter()
        .filter_map(|c| {
            if is_documentation(&c.path) && c.status != ChangeStatus::Deleted {
                let path = crate::edit_context::one_line(&c.path);
                return Some(format!("{path} is documentation next to test files"));
            }
            blocker(c, files)
        })
        .collect();
    if !reasons.is_empty() {
        let rest = reasons.len().saturating_sub(MAX_REASONS);
        reasons.truncate(MAX_REASONS);
        if rest > 0 {
            reasons.push(format!("and {rest} more such file(s)"));
        }
        out.run_everything = reasons;
        return out;
    }
    let Some(reached) = closure(changes.iter().map(|c| c.path.clone()), importers, files) else {
        out.run_everything.push(format!(
            "more than {MAX_CLOSURE} files depend on the change (truncated)"
        ));
        return out;
    };
    let tests: Vec<String> = reached
        .into_iter()
        .filter(|p| is_test_file(p))
        .filter(|p| files.get(p).is_some_and(|(l, _)| follows_imports(*l)))
        .collect();
    if tests.len() > MAX_TESTS {
        out.run_everything.push(format!(
            "{} test files are affected, more than the {MAX_TESTS} listed (truncated)",
            tests.len()
        ));
        return out;
    }
    out.tests = tests;
    out.notes.push(
        "from static imports only: path aliases, self-imports by package name, dynamic loading \
         and data files are not followed"
            .into(),
    );
    out
}

#[cfg(test)]
#[path = "affected_tests.rs"]
mod tests;
