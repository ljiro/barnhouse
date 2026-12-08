//! Test-to-source links (`context.test_links`): a test file the task matches
//! points at the source file it is named after (`body.test.ts` → `body.ts`,
//! `tree_test.go` → `tree.go`, `test_core.py` → `core.py`). Name
//! conventions only; no coverage data.

use std::collections::{BTreeMap, BTreeSet};

use barnhouse_domain::RepositoryId;
use barnhouse_domain::context::ItemKind;
use barnhouse_domain::knowledge::{
    BackendError, Capability, FileQuery, KnowledgeBackend, QueryScope,
};
use barnhouse_shared::CancelToken;

use super::{CodeHit, add_hit, is_test_path};
use crate::backends::{attempt, first_answer};
use crate::error::AppResult;

/// Matched test files followed.
const LINK_SOURCES: usize = 5;
/// Path-search results looked through for each source name.
const LINK_SEARCH: u32 = 20;
/// Source files added per test file (names repeat across directories).
const LINKS_PER_TEST: usize = 2;
/// Share of the test file's score a linked source gets, and its proximity
/// (as an import neighbor).
const LINK_SCORE: f64 = 0.5;
const LINK_PROXIMITY: f64 = 0.5;

/// The file name of the source a test file is named after.
fn source_name(path: &str) -> Option<String> {
    let name = path.rsplit('/').next()?;
    let (stem, ext) = name.rsplit_once('.')?;
    let source = match ext {
        "ts" | "tsx" | "js" | "jsx" | "mts" | "cts" | "mjs" | "cjs" => {
            [".test", ".spec", ".test-d"]
                .iter()
                .find_map(|s| stem.strip_suffix(s))?
        }
        "go" => stem.strip_suffix("_test")?,
        "py" => stem
            .strip_prefix("test_")
            .or_else(|| stem.strip_suffix("_test"))?,
        _ => return None,
    };
    (!source.is_empty()).then(|| format!("{source}.{ext}"))
}

/// Directories shared by two paths, counted from the root.
fn shared_dirs(a: &str, b: &str) -> usize {
    let dirs = |p: &str| p.rsplit_once('/').map_or("", |(d, _)| d).to_owned();
    let (a, b) = (dirs(a), dirs(b));
    a.split('/')
        .zip(b.split('/'))
        .take_while(|(x, y)| x == y && !x.is_empty())
        .count()
}

/// Add the source files named by the strongest matched test files.
pub(super) fn add_test_links(
    backends: &[&dyn KnowledgeBackend],
    n_terms: f64,
    hits: &mut BTreeMap<String, CodeHit>,
    used_backends: &mut BTreeSet<String>,
    cancel: &CancelToken,
) -> AppResult<()> {
    let mut tests: Vec<(f64, RepositoryId, String)> = hits
        .values()
        .filter_map(|h| {
            // By name, not `is_test_path`: `test_x.py` may sit beside its source.
            let path = h.evidence.path.as_deref()?;
            source_name(path)?;
            let score = 0.6 * h.best_rank + 0.4 * h.terms.len() as f64 / n_terms;
            Some((score, h.evidence.repository_id.clone(), path.to_owned()))
        })
        .collect();
    tests.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    let mut seen = BTreeSet::new();
    for (score, repo, test) in tests {
        if seen.len() >= LINK_SOURCES {
            break;
        }
        let Some(name) = source_name(&test) else {
            continue;
        };
        if !seen.insert((repo.clone(), test.clone())) {
            continue;
        }
        let query = FileQuery {
            text: name.clone(),
            scope: QueryScope {
                repositories: vec![repo.clone()],
                limit: LINK_SEARCH,
                ..QueryScope::default()
            },
        };
        let (backend, page) = first_answer(backends, Capability::FileSearch, None, |b| {
            attempt(
                b.file_search()
                    .ok_or(BackendError::Unsupported(Capability::FileSearch))
                    .and_then(|f| f.search_files(&query, cancel)),
            )
        })?;
        let mut found: Vec<_> = page
            .items
            .into_iter()
            .filter(|e| {
                e.path
                    .as_deref()
                    .is_some_and(|p| p.rsplit('/').next() == Some(&name) && !is_test_path(p))
            })
            .collect();
        // The source nearest the test comes first.
        found.sort_by(|a, b| {
            let (a, b) = (a.path.as_deref(), b.path.as_deref());
            let near = |p: Option<&str>| p.map_or(0, |p| shared_dirs(p, &test));
            near(b).cmp(&near(a)).then_with(|| a.cmp(&b))
        });
        for evidence in found.into_iter().take(LINKS_PER_TEST) {
            let Some(path) = evidence.path.clone() else {
                continue;
            };
            used_backends.insert(backend.descriptor().id.to_string());
            add_hit(
                hits,
                format!("file:{repo}:{path}"),
                evidence,
                ItemKind::File,
                LINK_SCORE * score.min(1.0),
                LINK_PROXIMITY,
                None,
                format!("tested by {repo}:{test}"),
                false,
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_names_follow_each_language_convention() {
        for (test, source) in [
            ("src/utils/body.test.ts", Some("body.ts")),
            ("a/list.spec.tsx", Some("list.tsx")),
            ("test-d/ky.test-d.ts", Some("ky.ts")),
            ("tree_test.go", Some("tree.go")),
            ("tests/test_core.py", Some("core.py")),
            ("pkg/core_test.py", Some("core.py")),
            ("tests/conftest.py", None),
            ("test/headers.ts", None),
            ("README.md", None),
        ] {
            assert_eq!(source_name(test).as_deref(), source, "{test}");
        }
        assert_eq!(shared_dirs("a/b/c.ts", "a/b/__tests__/c.test.ts"), 2);
        assert_eq!(shared_dirs("c.go", "c_test.go"), 0);
    }
}
