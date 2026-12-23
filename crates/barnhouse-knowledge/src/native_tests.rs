use std::fs;
use std::path::{Path, PathBuf};

use barnhouse_database::SqliteStore;
use barnhouse_domain::knowledge::*;
use barnhouse_domain::ports::{GitError, GitInspector, OpenMode, RepositoryStore, WorkspaceStore};
use barnhouse_domain::search::ImportRow;
use barnhouse_domain::{
    Event, EventType, GitSnapshot, NewSnapshot, Repository, RepositoryId, RepositoryStatus,
    SymbolKind, WorkingTreeChanges, Workspace, WorkspaceId, WorkspaceName,
};
use barnhouse_indexer::{IndexOptions, PARSER_VERSION, index_repository};
use barnhouse_shared::{CancelToken, Timestamp, Uid};

use super::*;

struct FakeGit {
    head: &'static str,
    dirty: bool,
}

impl GitInspector for FakeGit {
    fn version(&self) -> Result<String, GitError> {
        Ok("fake".into())
    }
    fn discover_root(&self, path: &Path) -> Result<PathBuf, GitError> {
        Ok(path.to_owned())
    }
    fn inspect(&self, root: &Path) -> Result<GitSnapshot, GitError> {
        Ok(GitSnapshot {
            root: root.to_owned(),
            head_commit: Some(self.head.into()),
            branch: Some("main".into()),
            detached: false,
            upstream: None,
            ahead: None,
            behind: None,
            default_branch: None,
            remotes: vec![],
            changes: WorkingTreeChanges {
                unstaged: u32::from(self.dirty),
                ..WorkingTreeChanges::default()
            },
        })
    }
    fn tracked_paths(&self, _root: &Path, _flagged: bool) -> Result<Vec<String>, GitError> {
        Err(GitError::InvalidOutput(
            "tracked files not available".into(),
        ))
    }
    fn can_hide_changes(&self, _root: &Path, _reported: &[String]) -> Result<bool, GitError> {
        Ok(true)
    }
    fn untracked_paths(&self, _root: &Path, _limit: usize) -> Result<Vec<String>, GitError> {
        Ok(Vec::new())
    }
    fn changed_since(
        &self,
        _root: &Path,
        _base: Option<&str>,
    ) -> Result<barnhouse_domain::ports::ChangeSet, GitError> {
        Err(GitError::Failed {
            command: "diff".into(),
            message: "comparing revisions is not supported by this Git implementation".into(),
        })
    }
}

/// Counts the looks at the working tree; `inspect` is the expensive one.
struct CountingGit {
    inspects: std::cell::Cell<u32>,
    working_states: std::cell::Cell<u32>,
}

impl GitInspector for CountingGit {
    fn version(&self) -> Result<String, GitError> {
        CLEAN.version()
    }
    fn discover_root(&self, path: &Path) -> Result<PathBuf, GitError> {
        CLEAN.discover_root(path)
    }
    fn inspect(&self, root: &Path) -> Result<GitSnapshot, GitError> {
        self.inspects.set(self.inspects.get() + 1);
        CLEAN.inspect(root)
    }
    fn working_state(
        &self,
        root: &Path,
    ) -> Result<barnhouse_domain::ports::WorkingState, GitError> {
        self.working_states.set(self.working_states.get() + 1);
        CLEAN.working_state(root)
    }
    fn tracked_paths(&self, root: &Path, flagged: bool) -> Result<Vec<String>, GitError> {
        CLEAN.tracked_paths(root, flagged)
    }
    fn can_hide_changes(&self, root: &Path, reported: &[String]) -> Result<bool, GitError> {
        CLEAN.can_hide_changes(root, reported)
    }
    fn untracked_paths(&self, root: &Path, limit: usize) -> Result<Vec<String>, GitError> {
        CLEAN.untracked_paths(root, limit)
    }
    fn changed_since(
        &self,
        root: &Path,
        base: Option<&str>,
    ) -> Result<barnhouse_domain::ports::ChangeSet, GitError> {
        CLEAN.changed_since(root, base)
    }
}

#[test]
fn freshness_looks_at_the_working_tree_once_and_never_inspects() {
    let f = fixture(true);
    let git = CountingGit {
        inspects: std::cell::Cell::new(0),
        working_states: std::cell::Cell::new(0),
    };
    let r = RepositoryRef {
        id: repo_id(),
        root: f.root.clone(),
    };
    let b = NativeBackend::new(&f.store, &git, vec![r.clone()], PARSER_VERSION);
    for _ in 0..3 {
        assert_eq!(b.freshness(&r).unwrap().freshness, EvidenceFreshness::Fresh);
    }
    assert_eq!(git.inspects.get(), 0, "freshness must not call inspect");
    assert_eq!(git.working_states.get(), 1, "once per repository per query");
}

const FILES: &[(&str, &str)] = &[
    (
        "src/users/service.ts",
        "import { User } from './model';\nimport express from 'express';\nexport class UserService {\n  find(id: string): User { return { id }; }\n}\n",
    ),
    (
        "src/users/model.ts",
        "export interface User { id: string }\n",
    ),
    (
        "src/api/routes.ts",
        "import { UserService } from '../users/service';\nimport type { User } from '../users/model.js';\nimport { thing } from '@/aliased';\napp.get('/api/users/:id', (req, res) => res.json({}));\n",
    ),
    ("src/index.ts", "export * from './api/routes';\n"),
    ("src/broken.ts", "export function ok() {}\nclass {{{\n"),
    ("README.md", "# backend\n"),
    (".env", "TOKEN=secret\n"),
];

struct Fx {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    store: SqliteStore,
}

fn repo_id() -> RepositoryId {
    RepositoryId::new("backend").unwrap()
}

fn fixture(index: bool) -> Fx {
    fixture_files(FILES, index)
}

fn fixture_files(files: &[(&str, &str)], index: bool) -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap().join("backend");
    for (path, content) in files {
        let p = root.join(path);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }
    let store = SqliteStore::open(&tmp.path().join("b.db"), OpenMode::CreateIfMissing).unwrap();
    let now = Timestamp::now();
    let ws = Workspace {
        id: WorkspaceId::new("w").unwrap(),
        name: WorkspaceName::new("W").unwrap(),
        root_path: tmp.path().to_owned(),
        created_at: now,
        updated_at: now,
    };
    store
        .create_workspace(
            &ws,
            "{}",
            &Event::new(
                ws.id.clone(),
                EventType::WorkspaceInitialized,
                serde_json::json!({}),
            ),
        )
        .unwrap();
    store
        .upsert_repository(
            &Repository {
                id: repo_id(),
                workspace_id: ws.id,
                name: "backend".into(),
                path: root.clone(),
                remote_url: None,
                default_branch: None,
                current_branch: None,
                head_commit: None,
                indexed_commit: None,
                status: RepositoryStatus::Active,
                created_at: now,
                updated_at: now,
                last_inspected_at: None,
            },
            None,
        )
        .unwrap();
    if index {
        let snap = NewSnapshot {
            id: Uid::new(),
            job_id: Uid::new(),
            repository_id: repo_id(),
            commit_sha: Some("c1".into()),
            branch: Some("main".into()),
            dirty: false,
            parser_version: PARSER_VERSION.into(),
            full_rebuild: false,
            started_at: Timestamp::now(),
        };
        index_repository(
            &store,
            &root,
            &snap,
            &IndexOptions::default(),
            &CancelToken::new(),
            &|_| {},
        )
        .unwrap();
    }
    Fx {
        _tmp: tmp,
        root,
        store,
    }
}

fn backend<'a>(f: &'a Fx, git: &'a FakeGit) -> NativeBackend<'a, SqliteStore, FakeGit> {
    NativeBackend::new(
        &f.store,
        git,
        vec![RepositoryRef {
            id: repo_id(),
            root: f.root.clone(),
        }],
        PARSER_VERSION,
    )
}

const CLEAN: FakeGit = FakeGit {
    head: "c1",
    dirty: false,
};

fn scope(limit: u32) -> QueryScope {
    QueryScope {
        limit,
        ..QueryScope::default()
    }
}

fn file(path: &str) -> NodeRef {
    NodeRef::File {
        repository_id: repo_id(),
        path: path.into(),
    }
}

fn targets(page: &Page<TraceStep>) -> Vec<String> {
    let mut out: Vec<String> = page
        .items
        .iter()
        .map(|s| match (&s.from, &s.to) {
            (NodeRef::File { path: from, .. }, NodeRef::File { path: to, .. }) => {
                format!("{from}->{to}")
            }
            (NodeRef::File { path: from, .. }, NodeRef::External { native_ref, .. }) => {
                format!("{from}->{native_ref}")
            }
            other => format!("{other:?}"),
        })
        .collect();
    out.sort();
    out
}

#[test]
fn descriptor_matches_implementation() {
    let f = fixture(false);
    let b = backend(&f, &CLEAN);
    assert!(
        descriptor_problems(&b).is_empty(),
        "{:?}",
        descriptor_problems(&b)
    );
    let caps: Vec<&str> = b
        .descriptor()
        .capabilities
        .keys()
        .map(|c| c.as_str())
        .collect();
    assert_eq!(
        caps,
        vec![
            "symbol_search",
            "text_search",
            "file_search",
            "symbol_lookup",
            "snippet",
            "dependency_trace",
            "impact_analysis",
            "index_coverage"
        ]
    );
    assert!(b.descriptor().supports(
        Capability::SymbolSearch,
        Some(barnhouse_domain::Language::TypeScript)
    ));
    assert!(b.descriptor().supports(
        Capability::SymbolSearch,
        Some(barnhouse_domain::Language::Python)
    ));
    assert!(!b.descriptor().supports(
        Capability::SymbolSearch,
        Some(barnhouse_domain::Language::Go)
    ));
    assert!(b.descriptor().version.contains(PARSER_VERSION));
}

#[test]
fn health_binding_and_freshness_follow_the_index() {
    let f = fixture(false);
    let b = backend(&f, &CLEAN);
    let r = RepositoryRef {
        id: repo_id(),
        root: f.root.clone(),
    };
    assert!(matches!(b.health(), BackendHealth::Degraded(_)));
    assert!(b.binding(&r).unwrap().is_none());
    assert_eq!(
        b.freshness(&r).unwrap().freshness,
        EvidenceFreshness::Unknown
    );

    let f = fixture(true);
    let b = backend(&f, &CLEAN);
    let r = RepositoryRef {
        id: repo_id(),
        root: f.root.clone(),
    };
    assert_eq!(b.health(), BackendHealth::Available);
    assert_eq!(b.binding(&r).unwrap().unwrap().external_ref, "backend");
    let fresh = b.freshness(&r).unwrap();
    assert_eq!(
        fresh.freshness,
        EvidenceFreshness::Fresh,
        "{}",
        fresh.detail
    );
    assert!(matches!(fresh.source_state, SourceState::Snapshot { .. }));

    let moved = FakeGit {
        head: "c2",
        dirty: false,
    };
    assert_eq!(
        backend(&f, &moved).freshness(&r).unwrap().freshness,
        EvidenceFreshness::Stale
    );
    let dirty = FakeGit {
        head: "c1",
        dirty: true,
    };
    assert_eq!(
        backend(&f, &dirty).freshness(&r).unwrap().freshness,
        EvidenceFreshness::Dirty
    );
}

#[test]
fn symbol_search_returns_valid_provenance_and_pages() {
    let f = fixture(true);
    let b = backend(&f, &CLEAN);
    let search = b.symbol_search().unwrap();
    let q = SymbolQuery {
        text: "user".into(),
        kinds: vec![],
        scope: scope(2),
    };
    let first = search.search_symbols(&q, &CancelToken::new()).unwrap();
    assert_eq!(first.items.len(), 2);
    assert_eq!(
        first.items[0].summary.split_whitespace().nth(1),
        Some("User"),
        "exact name ranks first"
    );
    for item in &first.items {
        assert!(item.problems().is_empty(), "{:?}", item.problems());
        assert_eq!(item.freshness, EvidenceFreshness::Fresh);
        assert_eq!(item.backend.as_str(), NATIVE_BACKEND_ID);
        assert!(
            matches!(item.source_state, SourceState::Snapshot { ref commit_sha, .. } if commit_sha.as_deref() == Some("c1"))
        );
    }
    let cursor = first.next_cursor.clone().expect("more results");
    let mut q2 = q.clone();
    q2.scope.cursor = Some(cursor);
    let second = search.search_symbols(&q2, &CancelToken::new()).unwrap();
    assert!(!second.items.is_empty());
    assert!(second.items.iter().all(|i| !first.items.contains(i)));

    let mut bad = q.clone();
    bad.scope.cursor = Some("nope".into());
    assert!(matches!(
        search.search_symbols(&bad, &CancelToken::new()),
        Err(BackendError::InvalidRequest(_))
    ));
    let mut unknown = q.clone();
    unknown.scope.repositories = vec![RepositoryId::new("ghost").unwrap()];
    assert!(matches!(
        search.search_symbols(&unknown, &CancelToken::new()),
        Err(BackendError::InvalidRequest(_))
    ));
    let empty = SymbolQuery {
        text: "  ".into(),
        ..q.clone()
    };
    assert!(matches!(
        search.search_symbols(&empty, &CancelToken::new()),
        Err(BackendError::InvalidRequest(_))
    ));
    let cancelled = CancelToken::new();
    cancelled.cancel();
    assert!(matches!(
        search.search_symbols(&q, &cancelled),
        Err(BackendError::Cancelled)
    ));
}

#[test]
fn heuristic_endpoints_are_marked_inferred() {
    let f = fixture(true);
    let b = backend(&f, &CLEAN);
    let q = SymbolQuery {
        text: "/api/users".into(),
        kinds: vec![SymbolKind::ApiEndpoint],
        scope: scope(10),
    };
    let page = b
        .symbol_search()
        .unwrap()
        .search_symbols(&q, &CancelToken::new())
        .unwrap();
    assert_eq!(page.items.len(), 1);
    let e = &page.items[0];
    assert_eq!(e.evidence, EvidenceClass::Inferred);
    assert_eq!(e.method, "heuristic");
    assert!(e.confidence.unwrap() < 1.0);
}

#[test]
fn file_search_and_exact_lookup() {
    let f = fixture(true);
    let b = backend(&f, &CLEAN);
    let page = b
        .file_search()
        .unwrap()
        .search_files(
            &FileQuery {
                text: "users".into(),
                scope: scope(10),
            },
            &CancelToken::new(),
        )
        .unwrap();
    let paths: Vec<_> = page.items.iter().filter_map(|i| i.path.clone()).collect();
    assert_eq!(paths.len(), 2, "{paths:?}");
    assert!(
        page.items
            .iter()
            .all(|i| i.lines.is_none() && i.confidence.is_none())
    );

    let hits = b
        .symbol_lookup()
        .unwrap()
        .lookup_symbol("UserService.find", None, &CancelToken::new())
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path.as_deref(), Some("src/users/service.ts"));
    assert_eq!(hits[0].lines, Some((4, 4)));
    assert!(
        b.symbol_lookup()
            .unwrap()
            .lookup_symbol("userservice.find", None, &CancelToken::new())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn text_search_ranks_files_by_content_terms() {
    let f = fixture(true);
    let b = backend(&f, &CLEAN);
    let search = |text: &str| {
        b.text_search()
            .unwrap()
            .search_text(
                &TextQuery {
                    text: text.into(),
                    scope: scope(10),
                },
                &CancelToken::new(),
            )
            .unwrap()
    };
    // "find" is a method body identifier, "service" a path and symbol term.
    let page = search("find the user service");
    let paths: Vec<_> = page.items.iter().filter_map(|i| i.path.clone()).collect();
    assert_eq!(
        paths.first().map(String::as_str),
        Some("src/users/service.ts"),
        "{paths:?}"
    );
    assert!(page.items.iter().all(|i| i.method == "content_terms"));
    // Secret files are never indexed, so their contents never match.
    assert!(
        search("secret token")
            .items
            .iter()
            .all(|i| i.path.as_deref() != Some(".env"))
    );
    assert!(
        b.text_search()
            .unwrap()
            .search_text(
                &TextQuery {
                    text: "!!".into(),
                    scope: scope(10),
                },
                &CancelToken::new(),
            )
            .is_err()
    );
}

#[test]
fn outgoing_trace_resolves_relative_imports_and_reports_packages() {
    let f = fixture(true);
    let b = backend(&f, &CLEAN);
    let trace = b.dependency_trace().unwrap();
    let req = |depth| TraceRequest {
        start: file("src/api/routes.ts"),
        direction: Direction::Outgoing,
        depth,
        relationships: vec![],
        limit: 50,
    };
    let one = trace.trace(&req(1), &CancelToken::new()).unwrap();
    assert_eq!(
        targets(&one),
        vec![
            "src/api/routes.ts->src/users/model.ts",
            "src/api/routes.ts->src/users/service.ts"
        ],
        "`.js` specifier maps to model.ts; the `@/` alias is not resolved"
    );
    let two = trace.trace(&req(2), &CancelToken::new()).unwrap();
    let t = targets(&two);
    assert!(
        t.contains(&"src/users/service.ts->package:express".to_owned()),
        "{t:?}"
    );
    assert!(
        t.contains(&"src/users/service.ts->src/users/model.ts".to_owned()),
        "{t:?}"
    );
    assert_eq!(two.total, Some(two.items.len() as u64));
    for step in &two.items {
        assert!(step.evidence.problems().is_empty());
        assert_eq!(step.relationship, IMPORTS);
        match step.to {
            NodeRef::File { .. } => assert_eq!(step.evidence.evidence, EvidenceClass::Derived),
            NodeRef::External { .. } => assert_eq!(step.evidence.evidence, EvidenceClass::Observed),
            _ => unreachable!(),
        }
    }
    let type_only = one
        .items
        .iter()
        .find(|s| s.evidence.summary.contains("model.js"))
        .unwrap();
    assert!(type_only.evidence.summary.contains("type-only"));
}

#[test]
fn incoming_trace_and_impact_find_transitive_importers() {
    let f = fixture(true);
    let b = backend(&f, &CLEAN);
    let req = TraceRequest {
        start: file("src/users/model.ts"),
        direction: Direction::Incoming,
        depth: 3,
        relationships: vec![],
        limit: 50,
    };
    let page = b
        .dependency_trace()
        .unwrap()
        .trace(&req, &CancelToken::new())
        .unwrap();
    assert_eq!(
        targets(&page),
        vec![
            "src/api/routes.ts->src/users/model.ts",
            "src/api/routes.ts->src/users/service.ts",
            "src/index.ts->src/api/routes.ts",
            "src/users/service.ts->src/users/model.ts",
        ]
    );

    let impact = b
        .impact_analysis()
        .unwrap()
        .impact(
            &ImpactRequest {
                targets: vec![NodeRef::Symbol {
                    repository_id: repo_id(),
                    qualified_name: "User".into(),
                    path: None,
                }],
                depth: 3,
                limit: 50,
            },
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(targets(&impact), targets(&page));

    // Bounded: a small limit truncates and reports no total.
    let small = TraceRequest {
        limit: 1,
        ..req.clone()
    };
    let p = b
        .dependency_trace()
        .unwrap()
        .trace(&small, &CancelToken::new())
        .unwrap();
    assert_eq!(p.items.len(), 1);
    assert_eq!(p.total, None);
    // Other relationship types are not produced by the native backend.
    let calls = TraceRequest {
        relationships: vec!["CALLS".into()],
        ..req
    };
    assert!(
        b.dependency_trace()
            .unwrap()
            .trace(&calls, &CancelToken::new())
            .unwrap()
            .items
            .is_empty()
    );
}

#[test]
fn coverage_reports_gaps_and_rejects_traversal() {
    let f = fixture(true);
    let b = backend(&f, &CLEAN);
    let r = RepositoryRef {
        id: repo_id(),
        root: f.root.clone(),
    };
    let cov = b.index_coverage().unwrap();
    let all = cov.coverage_gaps(&r, &[], &CancelToken::new()).unwrap();
    let mut gap_paths: Vec<&str> = all.iter().map(|g| g.path.as_str()).collect();
    gap_paths.sort();
    assert_eq!(gap_paths, vec!["README.md", "src/broken.ts"]);

    let asked = cov
        .coverage_gaps(
            &r,
            &[
                "src/users/model.ts".into(),
                ".env".into(),
                "README.md".into(),
            ],
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(
        asked
            .iter()
            .any(|g| g.path == ".env" && g.reason.contains("not in the current snapshot"))
    );
    assert!(matches!(
        cov.coverage_gaps(&r, &["../etc/passwd".into()], &CancelToken::new()),
        Err(BackendError::InvalidRequest(_))
    ));
}

#[test]
fn snippets_are_bounded_scoped_and_freshness_checked() {
    let f = fixture(true);
    let b = backend(&f, &CLEAN);
    let snip = b.snippets().unwrap();
    let node = NodeRef::Symbol {
        repository_id: repo_id(),
        qualified_name: "UserService".into(),
        path: None,
    };
    let (ev, text) = snip
        .snippet(&node, 50, &CancelToken::new())
        .unwrap()
        .unwrap();
    assert!(text.starts_with("export class UserService"), "{text}");
    assert_eq!(ev.lines, Some((3, 5)));
    assert_eq!(ev.freshness, EvidenceFreshness::Fresh);
    assert!(ev.problems().is_empty());

    let (_, one) = snip
        .snippet(&node, 1, &CancelToken::new())
        .unwrap()
        .unwrap();
    assert_eq!(one.lines().count(), 1, "bounded by max_lines");
    let (ev, whole) = snip
        .snippet(&file("src/users/model.ts"), 10, &CancelToken::new())
        .unwrap()
        .unwrap();
    assert_eq!(whole, "export interface User { id: string }");
    assert_eq!(ev.lines, Some((1, 1)));

    // Edited after indexing: still returned, but marked dirty.
    fs::write(
        f.root.join("src/users/model.ts"),
        "export interface User { id: number }\n",
    )
    .unwrap();
    let (ev, _) = snip
        .snippet(&file("src/users/model.ts"), 10, &CancelToken::new())
        .unwrap()
        .unwrap();
    assert_eq!(ev.freshness, EvidenceFreshness::Dirty);

    assert!(
        snip.snippet(&file("src/nope.ts"), 10, &CancelToken::new())
            .unwrap()
            .is_none()
    );
    assert!(
        snip.snippet(&file(".env"), 10, &CancelToken::new())
            .unwrap()
            .is_none(),
        "secret files are never indexed"
    );
    assert!(matches!(
        snip.snippet(&node, 0, &CancelToken::new()),
        Err(BackendError::InvalidRequest(_))
    ));
}

#[cfg(unix)]
#[test]
fn snippets_never_follow_symlinks_out_of_the_repository() {
    let f = fixture(true);
    let outside = f.root.parent().unwrap().join("outside.ts");
    fs::write(&outside, "export const secret = 1;\n").unwrap();
    // Replace an indexed file with a symlink pointing outside the repository.
    fs::remove_file(f.root.join("src/index.ts")).unwrap();
    std::os::unix::fs::symlink(&outside, f.root.join("src/index.ts")).unwrap();
    let b = backend(&f, &CLEAN);
    let r = b
        .snippets()
        .unwrap()
        .snippet(&file("src/index.ts"), 10, &CancelToken::new());
    assert!(matches!(r, Err(BackendError::InvalidRequest(_))), "{r:?}");
}

const PY_FILES: &[(&str, &str)] = &[
    ("app/__init__.py", ""),
    (
        "app/models.py",
        "class User:\n    def __init__(self, name):\n        self.name = name\n",
    ),
    (
        "app/repository.py",
        "from .models import User\n\n\ndef load(name):\n    return User(name)\n",
    ),
    ("app/util.py", "def slug(s):\n    return s.lower()\n"),
    (
        "app/service.py",
        "from app.repository import load\nfrom app import util\n\n\nclass UserService:\n    def get(self, name):\n        return self.decorate(load(util.slug(name)))\n\n    def decorate(self, user):\n        return user\n",
    ),
    (
        "app/api.py",
        "from .service import UserService\n\n\n@router.get(\"/users/{name}\")\ndef get_user(name: str):\n    return UserService().get(name)\n",
    ),
];

fn sym_node(path: &str, q: &str) -> NodeRef {
    NodeRef::Symbol {
        repository_id: repo_id(),
        qualified_name: q.into(),
        path: Some(path.into()),
    }
}

fn edges(page: &Page<TraceStep>) -> Vec<String> {
    let name = |n: &NodeRef| match n {
        NodeRef::Symbol {
            qualified_name,
            path,
            ..
        } => {
            format!("{}#{qualified_name}", path.as_deref().unwrap_or_default())
        }
        NodeRef::File { path, .. } => path.clone(),
        NodeRef::External { native_ref, .. } => native_ref.clone(),
    };
    let mut out: Vec<String> = page
        .items
        .iter()
        .map(|s| {
            format!(
                "{}->{} [{}]",
                name(&s.from),
                name(&s.to),
                s.evidence.evidence
            )
        })
        .collect();
    out.sort();
    out
}

#[test]
fn python_imports_symbols_and_calls() {
    let f = fixture_files(PY_FILES, true);
    let b = backend(&f, &CLEAN);
    // Imports: relative and absolute, files and packages.
    let page = b
        .dependency_trace()
        .unwrap()
        .trace(
            &TraceRequest {
                start: file("app/service.py"),
                direction: Direction::Outgoing,
                depth: 1,
                relationships: vec![],
                limit: 50,
            },
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(
        targets(&page),
        vec![
            "app/service.py->app/repository.py",
            "app/service.py->app/util.py"
        ]
    );
    // Symbols are searchable.
    let found = b
        .symbol_search()
        .unwrap()
        .search_symbols(
            &SymbolQuery {
                text: "UserService".into(),
                kinds: vec![],
                scope: scope(10),
            },
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(found.items[0].path.as_deref(), Some("app/service.py"));
    // Calls: self method, imported function, module alias.
    let out = b
        .dependency_trace()
        .unwrap()
        .trace(
            &TraceRequest {
                start: sym_node("app/service.py", "UserService.get"),
                direction: Direction::Outgoing,
                depth: 2,
                relationships: vec![],
                limit: 50,
            },
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(
        edges(&out),
        vec![
            "app/repository.py#load->app/models.py#User [derived]",
            "app/service.py#UserService.get->app/repository.py#load [derived]",
            "app/service.py#UserService.get->app/service.py#UserService.decorate [derived]",
            "app/service.py#UserService.get->app/util.py#slug [derived]",
        ]
    );
    assert!(out.items.iter().all(|s| s.relationship == "CALLS"));
    // Incoming: who calls `load`, transitively.
    let callers = b
        .dependency_trace()
        .unwrap()
        .trace(
            &TraceRequest {
                start: sym_node("app/repository.py", "load"),
                direction: Direction::Incoming,
                depth: 3,
                relationships: vec![],
                limit: 50,
            },
            &CancelToken::new(),
        )
        .unwrap();
    let callers = edges(&callers);
    assert!(
        callers.contains(
            &"app/service.py#UserService.get->app/repository.py#load [derived]".to_owned()
        ),
        "{callers:?}"
    );
    assert!(
        callers
            .iter()
            .any(|e| e.starts_with("app/api.py#get_user->app/service.py#UserService.get")),
        "{callers:?}"
    );
    // Impact of a function includes its callers.
    let impact = b
        .impact_analysis()
        .unwrap()
        .impact(
            &ImpactRequest {
                targets: vec![sym_node("app/util.py", "slug")],
                depth: 2,
                limit: 50,
            },
            &CancelToken::new(),
        )
        .unwrap();
    assert!(
        edges(&impact)
            .iter()
            .any(|e| e.contains("UserService.get->app/util.py#slug"))
    );
    // Unknown symbols are reported, not guessed.
    assert!(
        b.dependency_trace()
            .unwrap()
            .trace(
                &TraceRequest {
                    start: sym_node("app/util.py", "nope"),
                    direction: Direction::Outgoing,
                    depth: 1,
                    relationships: vec![],
                    limit: 5,
                },
                &CancelToken::new(),
            )
            .is_err()
    );
}

const GO_FILES: &[(&str, &str)] = &[
    ("go.mod", "module example.com/shop\n\ngo 1.22\n"),
    (
        "internal/store/store.go",
        "package store\n\ntype Store struct{}\n\nfunc New() *Store { return &Store{} }\n\nfunc (s *Store) Find(id string) string { return s.key(id) }\n",
    ),
    (
        "internal/store/keys.go",
        "package store\n\nfunc (s *Store) key(id string) string { return prefix(id) }\n\nfunc prefix(id string) string { return \"u:\" + id }\n",
    ),
    (
        "api/server.go",
        "package api\n\nimport (\n\t\"errors\"\n\t\"fmt\"\n\n\tst \"example.com/shop/internal/store\"\n)\n\nfunc Handle(id string) (string, error) {\n\ts := st.New()\n\tfmt.Println(id)\n\tif id == \"\" {\n\t\treturn \"\", errors.New(\"empty\")\n\t}\n\treturn s.Find(id), nil\n}\n",
    ),
    (
        "api/server_test.go",
        "package api\n\nimport \"testing\"\n\nfunc TestHandle(t *testing.T) { Handle(\"1\") }\n",
    ),
];

#[test]
fn go_packages_imports_and_calls() {
    let f = fixture_files(GO_FILES, true);
    let b = backend(&f, &CLEAN);
    let trace = |start: NodeRef, direction: Direction, depth: u8| {
        b.dependency_trace()
            .unwrap()
            .trace(
                &TraceRequest {
                    start,
                    direction,
                    depth,
                    relationships: vec![],
                    limit: 50,
                },
                &CancelToken::new(),
            )
            .unwrap()
    };
    // An import of a package reaches each of its files; the standard
    // library is external.
    let out = trace(file("api/server.go"), Direction::Outgoing, 1);
    let t = targets(&out);
    assert!(
        t.contains(&"api/server.go->internal/store/store.go".to_owned()),
        "{t:?}"
    );
    assert!(
        t.contains(&"api/server.go->internal/store/keys.go".to_owned()),
        "{t:?}"
    );
    assert!(
        t.contains(&"api/server.go->package:fmt".to_owned()),
        "{t:?}"
    );
    // Importers of one file of the package.
    let incoming = targets(&trace(
        file("internal/store/keys.go"),
        Direction::Incoming,
        1,
    ));
    assert_eq!(incoming, vec!["api/server.go->internal/store/keys.go"]);

    // Calls: through the package alias, a function of the same package in
    // a test file, and a method on the receiver's type in another file.
    let calls = edges(&trace(
        sym_node("api/server.go", "Handle"),
        Direction::Outgoing,
        3,
    ));
    for want in [
        "api/server.go#Handle->internal/store/store.go#New [derived]",
        "api/server.go#Handle->internal/store/store.go#Store.Find [inferred]",
        "internal/store/store.go#Store.Find->internal/store/keys.go#Store.key [inferred]",
        "internal/store/keys.go#Store.key->internal/store/keys.go#prefix [derived]",
    ] {
        assert!(calls.contains(&want.to_owned()), "{want} not in {calls:?}");
    }
    // `errors.New` goes to the standard library, never to `store.New`.
    assert!(
        !calls.iter().any(|c| c.contains("errors"))
            && calls
                .iter()
                .filter(|c| c.ends_with("#New [derived]"))
                .count()
                == 1,
        "{calls:?}"
    );
    let callers = edges(&trace(
        sym_node("api/server.go", "Handle"),
        Direction::Incoming,
        1,
    ));
    assert_eq!(
        callers,
        vec!["api/server_test.go#TestHandle->api/server.go#Handle [derived]"]
    );
}

/// The Go import graph is equal whether the modules are filtered from all
/// symbols (a caller that holds them) or come from the targeted query.
#[test]
fn go_graph_is_equal_with_the_module_query_and_with_all_symbols() {
    let files: &[(&str, &str)] = &[
        ("go.mod", "module example.com/shop\n\ngo 1.22\n"),
        ("tools/go.mod", "module example.com/shop/tools\n\ngo 1.22\n"),
        ("lib/go.mod", "module example.org/lib\n\ngo 1.22\n"),
        ("notgo.mod", "module example.com/decoy\n\ngo 1.22\n"),
        (
            "store/store.go",
            "package store\n\nfunc New() int { return 1 }\n",
        ),
        ("tools/gen/gen.go", "package gen\n\nfunc Run() {}\n"),
        ("lib/lib.go", "package lib\n\nfunc L() {}\n"),
        ("lib/sub/sub.go", "package sub\n\nfunc S() {}\n"),
        (
            "main.go",
            "package main\n\nimport (\n\t\"fmt\"\n\t\"example.com/shop/store\"\n\t\"example.com/shop/tools/gen\"\n\t\"example.org/lib\"\n\t\"example.org/lib/sub\"\n\t\"example.com/decoy/x\"\n)\n\nfunc main() { fmt.Println(store.New()); gen.Run(); lib.L(); sub.S() }\n",
        ),
        (
            "tools/gen/use.go",
            "package gen\n\nimport \"example.com/shop/store\"\n\nfunc U() { store.New() }\n",
        ),
    ];
    let f = fixture_files(files, true);
    let b = backend(&f, &CLEAN);
    let repo = repo_id();
    let current = b.store.current_files(&repo).unwrap();
    let snapshot = current.first().map(|x| x.snapshot.clone());
    let paths: BTreeSet<String> = current.into_iter().map(|x| x.path).collect();
    let rows = b.store.current_imports(&repo).unwrap();
    let all = b.store.current_symbols(&repo).unwrap();
    assert!(
        all.iter()
            .filter(|s| s.kind == SymbolKind::Module && s.path.ends_with("go.mod"))
            .count()
            >= 3
    );
    let old = b
        .build_graph(
            &repo,
            snapshot.clone(),
            &paths,
            rows.clone(),
            &mut Some(all),
        )
        .unwrap();
    let new = b
        .build_graph(&repo, snapshot, &paths, rows, &mut None)
        .unwrap();
    let show = |g: &ImportGraph| {
        let edge =
            |(t, r): &(Target, std::rc::Rc<ImportRow>)| format!("{t:?} {} {}", r.specifier, r.line);
        let out: Vec<String> = g
            .outgoing
            .iter()
            .map(|(k, v)| format!("{k}: {:?}", v.iter().map(edge).collect::<Vec<_>>()))
            .collect();
        let inc: Vec<String> = g
            .incoming
            .iter()
            .map(|(k, v)| {
                let v: Vec<String> = v.iter().map(|(p, r)| format!("{p} {}", r.line)).collect();
                format!("{k}: {v:?}")
            })
            .collect();
        (out, inc)
    };
    let (out, inc) = show(&new);
    assert_eq!((out.clone(), inc.clone()), show(&old));
    // The nested modules resolve; the decoy module is not a module.
    let main = out.iter().find(|l| l.starts_with("main.go:")).unwrap();
    let main = main.replace('\\', "");
    let main = main.as_str();
    assert!(main.contains("File(\"store/store.go\")"), "{main}");
    assert!(main.contains("File(\"tools/gen/gen.go\")"), "{main}");
    assert!(main.contains("File(\"lib/sub/sub.go\")"), "{main}");
    assert!(main.contains("Package(\"example.com/decoy/x\")"), "{main}");
    assert!(
        inc.iter()
            .any(|l| l.starts_with("store/store.go: [\"main.go"))
    );
}

/// Every relative import form, name resolution rule and fallback the
/// narrowed impact lookup has to reproduce.
const NARROW_FILES: &[(&str, &str)] = &[
    (
        "a.ts",
        "export function top() {}\nexport function shared() {}\n",
    ),
    ("index.ts", "export function rootIndex() {}\n"),
    (
        "lib/index.ts",
        "export function entry() {}\nexport default function main() {}\n",
    ),
    (
        "lib/util.ts",
        "export function help() {}\nexport function dup() {}\n",
    ),
    ("lib/util/index.ts", "export function shadowed() {}\n"),
    ("lib.ts", "export function entry() {}\n"),
    (
        "lib/user.service.ts",
        "export class UserService {\n  static make() { return new UserService(); }\n  run() { this.stop(); }\n  stop() {}\n}\n",
    ),
    ("lib/types.d.ts", "export interface Shape { id: string }\n"),
    ("lib/view.tsx", "export function View() { return null; }\n"),
    (
        "lib/deep/leaf.ts",
        "import { entry } from '..';\nimport main from '../';\nimport { help } from '../util.js';\nimport { top } from '../..';\nimport { rootIndex } from '../../.';\nexport function leaf() { entry(); main(); help(); top(); rootIndex(); }\n",
    ),
    (
        "lib/deep/other.ts",
        "import { help as assist } from './../util';\nimport * as u from '../util';\nimport { UserService as Users } from '../user.service';\nimport type { Shape } from '../types';\nimport { View } from '../view.jsx';\nimport { entry } from './x/..';\nexport function other() { assist(); u.dup(); Users.make(); View(); entry(); }\n",
    ),
    (
        "lib/barrel.ts",
        "export * from './util';\nexport { entry } from '.';\n",
    ),
    (
        "app/main.ts",
        "import { help } from '../lib/util'; import { top } from '../a';\nimport { dup } from '../lib/barrel';\nimport express from 'express';\nimport { shared as help2 } from '../a';\nimport { gone } from './missing';\nexport function start() { help(); top(); dup(); help2(); unique(); express(); }\nhelp();\n",
    ),
    (
        "app/alias.ts",
        "import { shared as onlyOne } from '../a';\nexport function go() { onlyOne(); leaf(); shadowed(); }\n",
    ),
    (
        "app/one.ts",
        "export function onlyOne() {}\nexport function unique() {}\nexport function dup() {}\n",
    ),
    (
        "app/star.ts",
        "export * from '../lib/util';\nimport * as all from '../lib';\nexport function s() { all.entry(); obj.help(); a.b.top(); }\n",
    ),
    (
        "tools/gen.py",
        "def generate():\n    emit()\n\ndef emit():\n    pass\n\ndef pyonly():\n    pass\n",
    ),
    (
        "tools/user.py",
        "from .gen import pyonly\n\ndef use():\n    pyonly()\n",
    ),
    (
        "cmd/main.go",
        "package main\n\nfunc Run() { help2() }\n\nfunc help2() {}\n",
    ),
];

/// Impact of `targets` read narrowly and from the whole repository.
fn assert_same_impact(f: &Fx, targets: &[NodeRef], limit: u32) -> usize {
    let request = ImpactRequest {
        targets: targets.to_vec(),
        depth: 1,
        limit,
    };
    let run = |narrowing| {
        backend(f, &CLEAN)
            .analyze_impact(&request, narrowing, &CancelToken::new())
            .map_err(|e| e.to_string())
    };
    let (narrow, full) = (run(true), run(false));
    assert_eq!(narrow, full, "{targets:?} limit {limit}");
    full.map_or(0, |p| p.items.len())
}

/// Compare every file, every symbol and every file with its symbols.
/// Returns (steps seen, files narrowed).
fn compare_all(f: &Fx) -> (usize, usize) {
    let store: &SqliteStore = &f.store;
    let files = store.current_files(&repo_id()).unwrap();
    let symbols = store.current_symbols(&repo_id()).unwrap();
    let (mut steps, mut narrowed) = (0, 0);
    for hit in &files {
        let keys: Vec<SymbolKey> = symbols
            .iter()
            .filter(|s| s.path == hit.path)
            .map(|s| SymbolKey {
                path: s.path.clone(),
                qualified: s.qualified_name.clone(),
            })
            .collect();
        let node = |k: &SymbolKey| NodeRef::Symbol {
            repository_id: repo_id(),
            qualified_name: k.qualified.clone(),
            path: Some(k.path.clone()),
        };
        let mut together = vec![file(&hit.path)];
        together.extend(keys.iter().map(node));
        for limit in [1, 3, 200] {
            steps += assert_same_impact(f, &[file(&hit.path)], limit);
            steps += assert_same_impact(f, &together, limit);
            for k in &keys {
                steps += assert_same_impact(f, &[node(k)], limit);
            }
        }
        let b = backend(f, &CLEAN);
        let paths = [hit.path.clone()];
        narrowed += usize::from(b.narrow(&repo_id(), &paths, &keys).unwrap().is_some());
    }
    (steps, narrowed)
}

/// Depth-1 file traces after `prepare_file_traces` (one narrow read for the
/// files given) against the same traces from the whole repository. Returns
/// (steps seen, backends that used a narrow graph).
fn compare_prepared_traces(f: &Fx) -> (usize, usize) {
    let store: &SqliteStore = &f.store;
    let all: Vec<String> = store
        .current_files(&repo_id())
        .unwrap()
        .into_iter()
        .map(|h| h.path)
        .collect();
    let cancel = CancelToken::new();
    let (mut steps, mut narrowed) = (0, 0);
    // One file at a time, and every file together.
    let mut groups: Vec<Vec<String>> = all.iter().map(|p| vec![p.clone()]).collect();
    groups.push(all.clone());
    for group in groups {
        let nodes: Vec<NodeRef> = group.iter().map(|p| file(p)).collect();
        let prepared = backend(f, &CLEAN);
        prepared.prepare_file_traces(&nodes, &cancel);
        narrowed += usize::from(
            prepared
                .narrow_trace_cache
                .borrow()
                .contains_key(&repo_id()),
        );
        let plain = backend(f, &CLEAN);
        for path in &group {
            for direction in [Direction::Outgoing, Direction::Incoming, Direction::Both] {
                for limit in [1, 3, 20] {
                    let request = TraceRequest {
                        start: file(path),
                        direction,
                        depth: 1,
                        relationships: Vec::new(),
                        limit,
                    };
                    let run = |b: &NativeBackend<'_, SqliteStore, FakeGit>| {
                        b.trace(&request, &cancel).map_err(|e| e.to_string())
                    };
                    let (narrow, full) = (run(&prepared), run(&plain));
                    assert_eq!(narrow, full, "{path} {direction:?} limit {limit}");
                    steps += full.map_or(0, |p| p.items.len());
                }
            }
        }
    }
    (steps, narrowed)
}

#[test]
fn prepared_file_traces_match_the_whole_repository() {
    let f = fixture_files(NARROW_FILES, true);
    let (steps, narrowed) = compare_prepared_traces(&f);
    assert!(steps > 100, "{steps}");
    assert!(narrowed >= 12, "{narrowed}");
    // A depth of 2 never uses the narrow graph.
    let b = backend(&f, &CLEAN);
    b.prepare_file_traces(&[file("lib/util.ts")], &CancelToken::new());
    let deep = |b: &NativeBackend<'_, SqliteStore, FakeGit>| {
        b.trace(
            &TraceRequest {
                start: file("lib/util.ts"),
                direction: Direction::Incoming,
                depth: 2,
                relationships: Vec::new(),
                limit: 50,
            },
            &CancelToken::new(),
        )
        .unwrap()
    };
    assert_eq!(deep(&b), deep(&backend(&f, &CLEAN)));
}

#[test]
fn narrowed_impact_matches_the_whole_repository() {
    let f = fixture_files(NARROW_FILES, true);
    let (steps, narrowed) = compare_all(&f);
    assert!(steps > 100, "{steps}");
    assert!(narrowed >= 12, "{narrowed}");
    // Directory forms reach files that are not called `index`.
    let page = backend(&f, &CLEAN)
        .analyze_impact(
            &ImpactRequest {
                targets: vec![file("lib.ts")],
                depth: 1,
                limit: 50,
            },
            true,
            &CancelToken::new(),
        )
        .unwrap();
    assert!(!page.items.is_empty());
    // An undefined symbol is the same error both ways.
    assert_same_impact(
        &f,
        &[NodeRef::Symbol {
            repository_id: repo_id(),
            qualified_name: "nope".into(),
            path: Some("a.ts".into()),
        }],
        10,
    );
    assert_same_impact(&f, &[file("no/such.ts")], 10);
}

/// The same comparison over generated trees: random layouts, specifier
/// spellings and colliding names.
#[test]
fn narrowed_impact_matches_on_generated_trees() {
    const PATHS: &[&str] = &[
        "index.ts",
        "a.ts",
        "a/index.ts",
        "a/b.ts",
        "a/b.tsx",
        "a/b/index.js",
        "a/b/c.ts",
        "a/b/a.service.ts",
        "b.js",
        "b/index.d.ts",
        "b/a.mts",
        "c.d.ts",
        "c/index.tsx",
    ];
    const SPECIFIERS: &[&str] = &[
        ".",
        "./",
        "..",
        "../",
        "../..",
        "./a",
        "../a",
        "./a.js",
        "./b",
        "../b",
        "./b.js",
        "./b.jsx",
        "./b/",
        "./c",
        "../c",
        "./a/b",
        "./a/..",
        "./b/.",
        "./index",
        "../index.js",
        "./a.service",
        "./a.mjs",
        "../../a",
    ];
    const NAMES: &[&str] = &["one", "two", "three"];
    let mut seed = 7_u64;
    let mut next = move |n: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % n
    };
    let mut total = 0;
    for _ in 0..8 {
        let mut sources = Vec::new();
        for path in PATHS {
            if next(6) == 0 {
                continue;
            }
            let mut text = String::new();
            let mut body = String::new();
            for _ in 0..next(5) {
                let spec = SPECIFIERS[next(SPECIFIERS.len())];
                let (imported, local) = (NAMES[next(3)], NAMES[next(3)]);
                match next(5) {
                    0 => text += &format!("import {{ {imported} as {local} }} from '{spec}';\n"),
                    1 => text += &format!("import {local} from '{spec}';\n"),
                    2 => text += &format!("import * as {local} from '{spec}';\n"),
                    3 => text += &format!("export * from '{spec}';\n"),
                    _ => text += &format!("import {{ {local} }} from '{spec}';\n"),
                }
                body += &format!("  {local}();\n  {local}.{imported}();\n");
            }
            let defined = NAMES[next(3)];
            text += &format!(
                "export function {defined}() {{\n{body}  {}();\n}}\n",
                NAMES[next(3)]
            );
            sources.push((*path, text));
        }
        let files: Vec<(&str, &str)> = sources.iter().map(|(p, t)| (*p, t.as_str())).collect();
        let f = fixture_files(&files, true);
        total += compare_all(&f).0;
        total += compare_prepared_traces(&f).0;
    }
    assert!(total > 500, "{total}");
}

#[test]
fn unlabelled_impact_differs_only_in_freshness() {
    let f = fixture(true);
    let request = ImpactRequest {
        targets: vec![file("src/users/model.ts")],
        depth: 1,
        limit: 10,
    };
    let run = |b: NativeBackend<'_, SqliteStore, FakeGit>| {
        b.analyze_impact(&request, true, &CancelToken::new())
            .unwrap()
            .items
    };
    let mut labelled = run(backend(&f, &CLEAN));
    let unlabelled = run(backend(&f, &CLEAN).without_freshness());
    assert!(!unlabelled.is_empty());
    for step in &mut labelled {
        assert_eq!(step.evidence.freshness, EvidenceFreshness::Fresh);
        step.evidence.freshness = EvidenceFreshness::Unknown;
    }
    assert_eq!(labelled, unlabelled);
}

fn import_row(path: &str, line: u32, bindings: usize) -> ImportRow {
    ImportRow {
        path: path.into(),
        specifier: "pkg".into(),
        kind: barnhouse_domain::ImportKind::Static,
        type_only: false,
        line,
        bindings: (0..bindings)
            .map(|i| barnhouse_domain::index::ImportBinding {
                imported: format!("n{i}"),
                local: format!("n{i}"),
            })
            .collect(),
    }
}

#[test]
fn replaced_rows_match_the_quadratic_scan() {
    let mut seed = 0x1234_5678_9abc_def1_u64;
    let mut next = move |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    let paths = ["a.py", "b.py", "c.ts", "d.go"];
    for _ in 0..300 {
        let rows: Vec<ImportRow> = (0..next(30))
            .map(|_| import_row(paths[next(4) as usize], next(5) as u32, next(2) as usize))
            .collect();
        let split: Vec<ImportRow> = (0..next(8))
            .map(|_| import_row(paths[next(4) as usize], next(5) as u32, 1))
            .collect();
        let mut old = rows.clone();
        old.retain(|r| {
            !(is_python(&r.path)
                && r.bindings.is_empty()
                && split.iter().any(|s| s.path == r.path && s.line == r.line))
        });
        let mut new = rows;
        graph::drop_replaced_rows(&mut new, &split);
        assert_eq!(new, old);
    }
}

/// The call index as built before symbols were shared with the graph build:
/// graph first, then a separate symbol read.
fn call_index_oracle(b: &NativeBackend<'_, SqliteStore, FakeGit>) -> CallIndex {
    use barnhouse_domain::ports::SearchStore;
    let graph = b.graph(&repo_id()).unwrap();
    let symbols = b.store.current_symbols(&repo_id()).unwrap();
    let calls = b.store.current_calls(&repo_id()).unwrap();
    NativeBackend::<SqliteStore, FakeGit>::build_calls(&graph, &symbols, calls)
}

#[test]
fn call_index_sharing_symbols_matches_a_separate_read() {
    use barnhouse_domain::ports::SearchStore;
    for files in [GO_FILES, PY_FILES, FILES] {
        let f = fixture_files(files, true);
        let b = backend(&f, &CLEAN);
        let oracle = call_index_oracle(&b);
        // A fresh backend: nothing cached, so the shared read is exercised.
        let b = backend(&f, &CLEAN);
        let index = b.call_index(&repo_id()).unwrap();
        assert_eq!(index.calls, oracle.calls);
        for s in b.store.current_symbols(&repo_id()).unwrap() {
            let k = SymbolKey {
                path: s.path.clone(),
                qualified: s.qualified_name.clone(),
            };
            assert_eq!(index.outgoing(&k), oracle.outgoing(&k), "{k:?}");
            assert_eq!(index.incoming(&k), oracle.incoming(&k), "{k:?}");
        }
    }
}

#[test]
fn truncate_matches_the_old_body() {
    fn old_truncate(text: String) -> String {
        if text.chars().count() <= MAX_SUMMARY_CHARS {
            text
        } else {
            let mut t: String = text.chars().take(MAX_SUMMARY_CHARS - 1).collect();
            t.push('…');
            t
        }
    }
    for text in [
        String::new(),
        "é".repeat(MAX_SUMMARY_CHARS - 1),
        "é".repeat(MAX_SUMMARY_CHARS),
        "é".repeat(MAX_SUMMARY_CHARS + 1),
        "日本 語 ".repeat(200),
    ] {
        assert_eq!(truncate(text.clone()), old_truncate(text));
    }
}

// ---- 42P4: half-narrow Python impact -------------------------------------

/// A Django-like tree: packages, absolute and relative imports, aliases, a
/// star import, `self`/`cls`, constructors, module calls, same-name
/// functions, a shadowing variable, a dotted receiver, a TS caller and a Go
/// package.
const HALF_FILES: &[(&str, &str)] = &[
    ("pkg/__init__.py", "from .core import run\n"),
    (
        "pkg/core.py",
        "def run():\n    return get()\n\n\ndef get():\n    return 1\n\n\ndef dup():\n    return 2\n\n\nclass Model:\n    def save(self):\n        return self.get()\n\n    def get(self):\n        return dup()\n\n    @classmethod\n    def make(cls):\n        return cls.get(cls)\n",
    ),
    (
        "pkg/utils.py",
        "def foo():\n    return 1\n\n\ndef helper():\n    return foo()\n\n\ndef dup():\n    return 3\n\n\ndef shared_name():\n    return 4\n",
    ),
    (
        "pkg/other.py",
        "def bar():\n    return 5\n\n\ndef unrelated():\n    return bar()\n",
    ),
    (
        "pkg/views.py",
        "import pkg.core as c\nfrom . import utils\nfrom .core import run, Model\nfrom .utils import foo as bar\nfrom pkg.core import *\n\n\nclass View:\n    def get(self):\n        return self.render()\n\n    def render(self):\n        run()\n        bar()\n        utils.helper()\n        c.get()\n        Model().save()\n        Model.get(1)\n        self.repo.find_page()\n        return self.get()\n\n    def find_page(self):\n        return 1\n\n\ndef index():\n    dup()\n    return get()\n",
    ),
    (
        "pkg/shadow.py",
        "from .utils import helper\n\nhelper = 5\n\n\ndef use():\n    return helper()\n",
    ),
    (
        "pkg/stars.py",
        "from .utils import *\n\n\ndef star():\n    foo()\n    return helper()\n",
    ),
    (
        "pkg/ambig.py",
        "from .utils import shared_name\n\n\ndef ambig():\n    shared_name()\n    unrelated()\n    dup()\n",
    ),
    (
        "web/app.ts",
        "import { shared_name } from './x';\n\nexport function tsUse() {\n  shared_name();\n}\n",
    ),
    (
        "tool/main.go",
        "package main\n\nfunc main() { run() }\n\nfunc run() { golocal() }\n\nfunc golocal() {}\n",
    ),
];

/// The whole battery of targets: every symbol alone, windows of 2 and 3
/// symbols, and each file with its symbols (what the hook sends).
fn half_battery(f: &Fx) -> Vec<Vec<NodeRef>> {
    let store: &SqliteStore = &f.store;
    let symbols = store.current_symbols(&repo_id()).unwrap();
    let nodes: Vec<NodeRef> = symbols
        .iter()
        .map(|s| sym_node(&s.path, &s.qualified_name))
        .collect();
    let mut out: Vec<Vec<NodeRef>> = nodes.iter().map(|n| vec![n.clone()]).collect();
    for w in nodes.windows(2) {
        out.push(w.to_vec());
    }
    for w in nodes.windows(3) {
        out.push(w.to_vec());
    }
    for step in [5, 11] {
        for i in 0..nodes.len().saturating_sub(step) {
            out.push(vec![nodes[i].clone(), nodes[i + step].clone()]);
        }
    }
    for hit in store.current_files(&repo_id()).unwrap() {
        let mut together = vec![file(&hit.path)];
        together.extend(
            symbols
                .iter()
                .filter(|s| s.path == hit.path)
                .map(|s| sym_node(&s.path, &s.qualified_name)),
        );
        out.push(together);
    }
    out
}

/// `serde_json` text of an impact result, or its error text.
fn impact_json(
    b: &NativeBackend<'_, SqliteStore, FakeGit>,
    targets: &[NodeRef],
    depth: u8,
    limit: u32,
    narrowing: bool,
) -> String {
    let request = ImpactRequest {
        targets: targets.to_vec(),
        depth,
        limit,
    };
    match b.analyze_impact(&request, narrowing, &CancelToken::new()) {
        Ok(page) => serde_json::to_string(&page).unwrap(),
        Err(e) => format!("error: {e}"),
    }
}

/// Byte-for-byte equality of the half-narrow and the full answer for the
/// whole battery. Returns (queries, queries answered by the half index,
/// steps seen).
fn compare_half(f: &Fx) -> (usize, usize, usize) {
    let (mut queries, mut half, mut steps) = (0, 0, 0);
    for targets in half_battery(f) {
        for limit in [1, 3, 200] {
            let narrow = backend(f, &CLEAN);
            let narrowed = impact_json(&narrow, &targets, 1, limit, true);
            let full = backend(f, &CLEAN);
            let whole = impact_json(&full, &targets, 1, limit, false);
            assert_eq!(narrowed, whole, "{targets:?} limit {limit}");
            queries += 1;
            // The half index is never cached; the full one is.
            half += usize::from(
                narrow.call_cache.borrow().is_empty() && !full.call_cache.borrow().is_empty(),
            );
            steps += whole.matches("\"relationship\"").count();
        }
    }
    (queries, half, steps)
}

#[test]
fn half_narrow_impact_is_byte_identical_to_the_full_index() {
    let f = fixture_files(HALF_FILES, true);
    let (queries, half, steps) = compare_half(&f);
    assert!(queries > 300, "{queries}");
    assert!(half > 100, "the half path ran for {half} of {queries}");
    assert!(steps > 300, "{steps}");
}

#[test]
fn half_narrow_runs_and_never_fills_the_call_cache() {
    let f = fixture_files(HALF_FILES, true);
    let b = backend(&f, &CLEAN);
    let json = impact_json(&b, &[sym_node("pkg/utils.py", "helper")], 1, 50, true);
    assert!(json.contains("views.py"), "{json}");
    assert!(b.call_cache.borrow().is_empty());
    assert!(b.graph_cache.borrow().contains_key(&repo_id()));
    // The same query without narrowing builds the full index.
    let full = backend(&f, &CLEAN);
    assert_eq!(
        impact_json(&full, &[sym_node("pkg/utils.py", "helper")], 1, 50, false),
        json
    );
    assert!(!full.call_cache.borrow().is_empty());
}

#[test]
fn half_narrow_falls_back_to_the_full_index() {
    let f = fixture_files(HALF_FILES, true);
    let full_index_used = |targets: &[NodeRef], depth: u8| {
        let b = backend(&f, &CLEAN);
        let narrowed = impact_json(&b, targets, depth, 50, true);
        let whole = impact_json(&backend(&f, &CLEAN), targets, depth, 50, false);
        assert_eq!(narrowed, whole, "{targets:?} depth {depth}");
        !b.call_cache.borrow().is_empty()
    };
    // A Go key, a Go caller (`run` is called from main.go), a TS caller.
    assert!(full_index_used(&[sym_node("tool/main.go", "golocal")], 1));
    assert!(full_index_used(&[sym_node("pkg/core.py", "run")], 1));
    assert!(full_index_used(
        &[sym_node("pkg/utils.py", "shared_name")],
        1
    ));
    // Depth 2 needs other names.
    assert!(full_index_used(&[sym_node("pkg/utils.py", "helper")], 2));
    // An unknown symbol is the same error text as today.
    let nope = [sym_node("pkg/utils.py", "nope")];
    assert!(full_index_used(&nope, 1));
    let b = backend(&f, &CLEAN);
    let text = impact_json(&b, &nope, 1, 50, true);
    assert!(
        text.starts_with("error: ") && text.contains("`nope` is not defined"),
        "{text}"
    );
    // File targets alone never use the call index.
    assert!(!full_index_used(&[file("pkg/utils.py")], 1));
    // The half path itself, for contrast.
    assert!(!full_index_used(&[sym_node("pkg/utils.py", "helper")], 1));
}

#[test]
fn half_narrow_matches_on_an_incrementally_updated_index() {
    fn strip(v: &mut serde_json::Value) {
        match v {
            serde_json::Value::Object(m) => {
                // Two fixtures differ in snapshot identity and its labels only.
                for k in ["snapshot_id", "commit_sha", "freshness", "backend_version"] {
                    m.remove(k);
                }
                m.values_mut().for_each(strip);
            }
            serde_json::Value::Array(a) => a.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let edited: Vec<(&str, String)> = HALF_FILES
        .iter()
        .map(|(p, t)| {
            let text = match *p {
                "pkg/utils.py" => format!("{t}\n\ndef added():\n    return helper()\n"),
                "pkg/views.py" => t.replace(
                    "run()\n        bar()",
                    "run()\n        added()\n        bar()",
                ),
                _ => (*t).to_owned(),
            };
            (*p, text)
        })
        .collect();
    let edited_refs: Vec<(&str, &str)> = edited.iter().map(|(p, t)| (*p, t.as_str())).collect();
    // Incremental: index the originals, edit two files, reindex.
    let inc = fixture_files(HALF_FILES, true);
    for (path, text) in &edited {
        if HALF_FILES.iter().any(|(p, t)| p == path && t != text) {
            fs::write(inc.root.join(path), text).unwrap();
        }
    }
    let snap = NewSnapshot {
        id: Uid::new(),
        job_id: Uid::new(),
        repository_id: repo_id(),
        commit_sha: Some("c2".into()),
        branch: Some("main".into()),
        dirty: false,
        parser_version: PARSER_VERSION.into(),
        full_rebuild: false,
        started_at: Timestamp::now(),
    };
    index_repository(
        &inc.store,
        &inc.root,
        &snap,
        &IndexOptions::default(),
        &CancelToken::new(),
        &|_| {},
    )
    .unwrap();
    let fresh = fixture_files(&edited_refs, true);
    let (q, half, _) = compare_half(&inc);
    assert!(q > 300 && half > 100, "{q} {half}");
    compare_half(&fresh);
    let git = FakeGit {
        head: "c2",
        dirty: false,
    };
    let mut same = 0;
    for targets in half_battery(&fresh) {
        let (bi, bf) = (backend(&inc, &git), backend(&fresh, &git));
        let (mut a, mut c) = (
            serde_json::from_str::<serde_json::Value>(&impact_json(&bi, &targets, 1, 200, true))
                .unwrap_or_default(),
            serde_json::from_str::<serde_json::Value>(&impact_json(&bf, &targets, 1, 200, true))
                .unwrap_or_default(),
        );
        strip(&mut a);
        strip(&mut c);
        assert_eq!(a, c, "{targets:?}");
        same += 1;
    }
    assert!(same > 100);
}

// ---- 42P9: import-graph goldens ------------------------------------------
//
// Every key and every edge of the import graph, in order, with the whole row,
// plus the JSON of the queries that read the graph. The golden files are
// checked in and must not change when the graph shares its rows between edges
// (`git diff` of `goldens/` across that change is empty). Bless with
// `BARNHOUSE_UPDATE_GOLDENS=1` only on code whose behaviour is meant to be the
// reference.

/// A Go module with a package of three files imported by several files, an
/// aliased import, a dot import, a blank import, external imports and
/// `_test.go` files.
const FANOUT_FILES: &[(&str, &str)] = &[
    ("go.mod", "module example.com/app\n\ngo 1.22\n"),
    (
        "pkg/store/a.go",
        "package store\n\ntype Store struct{}\n\nfunc Open() *Store { return &Store{} }\n\nfunc (s *Store) Get(id string) string { return s.key(id) }\n",
    ),
    (
        "pkg/store/b.go",
        "package store\n\nfunc (s *Store) key(id string) string { return prefix(id) }\n\nfunc prefix(id string) string { return \"k:\" + id }\n",
    ),
    (
        "pkg/store/c.go",
        "package store\n\nfunc Close(s *Store) { s.flush() }\n\nfunc (s *Store) flush() {}\n",
    ),
    (
        "pkg/store/store_test.go",
        "package store\n\nimport \"testing\"\n\nfunc TestOpen(t *testing.T) { Open() }\n",
    ),
    (
        "pkg/util/slug.go",
        "package util\n\nfunc Slug(s string) string { return s }\n",
    ),
    (
        "pkg/util/trim.go",
        "package util\n\nfunc Trim(s string) string { return s }\n",
    ),
    (
        "pkg/drivers/sqlite.go",
        "package drivers\n\nfunc init() {}\n",
    ),
    (
        "cmd/api/main.go",
        "package main\n\nimport (\n\t\"fmt\"\n\n\t_ \"example.com/app/pkg/drivers\"\n\tst \"example.com/app/pkg/store\"\n\t. \"example.com/app/pkg/util\"\n\t\"github.com/acme/log\"\n)\n\nfunc main() {\n\ts := st.Open()\n\tfmt.Println(Slug(s.Get(\"a\")))\n\tlog.Info(\"up\")\n\tst.Close(s)\n}\n",
    ),
    (
        "cmd/api/main_test.go",
        "package main\n\nimport (\n\t\"testing\"\n\n\t\"example.com/app/pkg/store\"\n)\n\nfunc TestMain2(t *testing.T) { store.Open() }\n",
    ),
    (
        "cmd/worker/main.go",
        "package main\n\nimport (\n\t\"example.com/app/pkg/store\"\n\t\"example.com/app/pkg/util\"\n)\n\nfunc run() {\n\ts := store.Open()\n\tutil.Trim(s.Get(\"w\"))\n}\n",
    ),
    (
        "internal/api/handlers.go",
        "package api\n\nimport \"example.com/app/pkg/store\"\n\nfunc Handle(id string) string { return store.Open().Get(id) }\n",
    ),
];

/// A golden file under `goldens/`: compared, or rewritten when
/// `BARNHOUSE_UPDATE_GOLDENS` is set.
fn check_golden(name: &str, actual: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("goldens")
        .join(name);
    if std::env::var_os("BARNHOUSE_UPDATE_GOLDENS").is_some() {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, actual).unwrap();
        return;
    }
    let want = fs::read_to_string(&path)
        .unwrap_or_else(|e| {
            panic!(
                "{}: {e} (BARNHOUSE_UPDATE_GOLDENS=1 writes it)",
                path.display()
            )
        })
        .replace("\r\n", "\n");
    if want != actual {
        let line = want
            .lines()
            .zip(actual.lines())
            .position(|(w, a)| w != a)
            .unwrap_or_else(|| want.lines().count().min(actual.lines().count()));
        panic!(
            "golden {name} differs at line {}:\n want: {:?}\n  got: {:?}",
            line + 1,
            want.lines().nth(line),
            actual.lines().nth(line)
        );
    }
}

/// Every key of both maps and every edge in order, the whole row of each.
fn graph_dump(b: &NativeBackend<'_, SqliteStore, FakeGit>) -> String {
    let graph = b.graph(&repo_id()).unwrap();
    let mut out = String::from("[outgoing]\n");
    for (key, edges) in &graph.outgoing {
        out.push_str(&format!("{key}\n"));
        for (target, row) in edges {
            out.push_str(&format!("  {target:?} {row:?}\n"));
        }
    }
    out.push_str("[incoming]\n");
    for (key, edges) in &graph.incoming {
        out.push_str(&format!("{key}\n"));
        for (importer, row) in edges {
            out.push_str(&format!("  {importer} {row:?}\n"));
        }
    }
    out
}

/// Drop what differs between two indexes of the same files (snapshot identity
/// and its labels) or between releases (the parser version).
fn strip_volatile(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::Object(m) => {
            for k in ["snapshot_id", "commit_sha", "freshness", "backend_version"] {
                m.remove(k);
            }
            m.values_mut().for_each(strip_volatile);
        }
        serde_json::Value::Array(a) => a.iter_mut().for_each(strip_volatile),
        _ => {}
    }
}

fn stable_json(text: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(text) {
        Ok(mut v) => {
            strip_volatile(&mut v);
            serde_json::to_string(&v).unwrap()
        }
        Err(_) => text.to_owned(),
    }
}

/// `importers()` and `trace` (outgoing, incoming and both, depth 2) from every
/// file, as `serde_json` text.
fn query_dump(f: &Fx, git: &FakeGit) -> String {
    let b = backend(f, git);
    let mut out = String::from("[importers]\n");
    out.push_str(&serde_json::to_string(&b.importers(&repo_id()).unwrap()).unwrap());
    out.push('\n');
    let mut files: Vec<String> = f
        .store
        .current_files(&repo_id())
        .unwrap()
        .into_iter()
        .map(|h| h.path)
        .collect();
    files.sort();
    for path in files {
        for (name, direction) in [
            ("outgoing", Direction::Outgoing),
            ("incoming", Direction::Incoming),
            ("both", Direction::Both),
        ] {
            let page = b
                .dependency_trace()
                .unwrap()
                .trace(
                    &TraceRequest {
                        start: file(&path),
                        direction,
                        depth: 2,
                        relationships: vec![],
                        limit: 200,
                    },
                    &CancelToken::new(),
                )
                .map_err(|e| e.to_string());
            let text = match page {
                Ok(page) => serde_json::to_string(&page).unwrap(),
                Err(e) => format!("error: {e}"),
            };
            out.push_str(&format!("[trace {name} {path}]\n{}\n", stable_json(&text)));
        }
    }
    out
}

/// `analyze_impact` at depth 1 with narrowing on and off: every symbol as a
/// single target, and each file together with its symbols.
fn impact_dump(f: &Fx, git: &FakeGit) -> String {
    let symbols = f.store.current_symbols(&repo_id()).unwrap();
    let mut batteries: Vec<Vec<NodeRef>> = symbols
        .iter()
        .map(|s| vec![sym_node(&s.path, &s.qualified_name)])
        .collect();
    let mut paths: Vec<&str> = symbols.iter().map(|s| s.path.as_str()).collect();
    paths.sort();
    paths.dedup();
    for path in paths {
        let mut together = vec![file(path)];
        together.extend(
            symbols
                .iter()
                .filter(|s| s.path == path)
                .map(|s| sym_node(&s.path, &s.qualified_name)),
        );
        batteries.push(together);
    }
    let mut out = String::new();
    for targets in batteries {
        for narrowing in [true, false] {
            let b = backend(f, git);
            let text = impact_json(&b, &targets, 1, 200, narrowing);
            let names: Vec<String> = targets.iter().map(|t| format!("{t:?}")).collect();
            out.push_str(&format!(
                "[impact narrowing={narrowing} {}]\n{}\n",
                names.join(" + "),
                stable_json(&text)
            ));
        }
    }
    out
}

fn check_graph_goldens(name: &str, f: &Fx, git: &FakeGit, impact: bool) {
    check_golden(&format!("{name}-graph.txt"), &graph_dump(&backend(f, git)));
    check_golden(&format!("{name}-queries.txt"), &query_dump(f, git));
    if impact {
        check_golden(&format!("{name}-impact.txt"), &impact_dump(f, git));
    }
}

#[test]
fn nested_module_go_graph_matches_the_golden() {
    let f = fixture_files(
        &[
            ("go.mod", "module example.com/shop\n\ngo 1.22\n"),
            ("tools/go.mod", "module example.com/shop/tools\n\ngo 1.22\n"),
            ("lib/go.mod", "module example.org/lib\n\ngo 1.22\n"),
            ("notgo.mod", "module example.com/decoy\n\ngo 1.22\n"),
            (
                "store/store.go",
                "package store\n\nfunc New() int { return 1 }\n",
            ),
            ("tools/gen/gen.go", "package gen\n\nfunc Run() {}\n"),
            ("lib/lib.go", "package lib\n\nfunc L() {}\n"),
            ("lib/sub/sub.go", "package sub\n\nfunc S() {}\n"),
            (
                "main.go",
                "package main\n\nimport (\n\t\"fmt\"\n\t\"example.com/shop/store\"\n\t\"example.com/shop/tools/gen\"\n\t\"example.org/lib\"\n\t\"example.org/lib/sub\"\n\t\"example.com/decoy/x\"\n)\n\nfunc main() { fmt.Println(store.New()); gen.Run(); lib.L(); sub.S() }\n",
            ),
            (
                "tools/gen/use.go",
                "package gen\n\nimport \"example.com/shop/store\"\n\nfunc U() { store.New() }\n",
            ),
        ],
        true,
    );
    check_graph_goldens("go-nested", &f, &CLEAN, false);
}

#[test]
fn go_fan_out_graph_matches_the_golden() {
    let f = fixture_files(FANOUT_FILES, true);
    let graph = graph_dump(&backend(&f, &CLEAN));
    // The shape the golden is meant to cover.
    for want in [
        "pkg/store/a.go",
        "pkg/store/b.go",
        "pkg/store/c.go",
        "Package(\"github.com/acme/log\")",
        "Package(\"fmt\")",
        // Blank import: no bindings. Dot import: `*`. Alias: `st`.
        "line: 6, bindings: []",
        "imported: \"*\", local: \"*\"",
        "local: \"st\"",
    ] {
        assert!(graph.contains(want), "{want} not in {graph}");
    }
    let (_, incoming) = graph.split_once("[incoming]\n").unwrap();
    for target in ["pkg/store/a.go", "pkg/store/b.go", "pkg/store/c.go"] {
        let at = incoming.find(&format!("\n{target}\n")).unwrap();
        let importers = incoming[at + target.len() + 2..]
            .lines()
            .take_while(|l| l.starts_with("  "))
            .count();
        assert!(importers >= 3, "{target}: {importers}");
    }
    assert!(
        !incoming.contains("\npkg/store/store_test.go\n"),
        "test files are not import targets"
    );
    check_graph_goldens("go-fanout", &f, &CLEAN, true);
}

#[test]
fn ts_graph_matches_the_golden() {
    let f = fixture_files(NARROW_FILES, true);
    check_graph_goldens("ts-narrow", &f, &CLEAN, false);
}

#[test]
fn python_graph_matches_the_golden() {
    let f = fixture_files(HALF_FILES, true);
    check_graph_goldens("py-half", &f, &CLEAN, false);
}

#[test]
fn go_fan_out_goldens_are_the_same_on_an_incrementally_updated_index() {
    let reindex = |f: &Fx, commit: &str| {
        let snap = NewSnapshot {
            id: Uid::new(),
            job_id: Uid::new(),
            repository_id: repo_id(),
            commit_sha: Some(commit.into()),
            branch: Some("main".into()),
            dirty: false,
            parser_version: PARSER_VERSION.into(),
            full_rebuild: false,
            started_at: Timestamp::now(),
        };
        index_repository(
            &f.store,
            &f.root,
            &snap,
            &IndexOptions::default(),
            &CancelToken::new(),
            &|_| {},
        )
        .unwrap();
    };
    let dump = |f: &Fx, git: &FakeGit| {
        (
            graph_dump(&backend(f, git)),
            query_dump(f, git),
            impact_dump(f, git),
        )
    };
    // Two edited files: a new function in the package, a new import.
    let edited: Vec<(&str, String)> = FANOUT_FILES
        .iter()
        .map(|(p, t)| {
            let text = match *p {
                "pkg/store/c.go" => format!("{t}\nfunc Reset() {{}}\n"),
                "cmd/worker/main.go" => t.replace(
                    "import (\n",
                    "import (\n\t_ \"example.com/app/pkg/drivers\"\n",
                ),
                _ => (*t).to_owned(),
            };
            (*p, text)
        })
        .collect();
    let edited_refs: Vec<(&str, &str)> = edited.iter().map(|(p, t)| (*p, t.as_str())).collect();
    let inc = fixture_files(FANOUT_FILES, true);
    for (path, text) in &edited {
        fs::write(inc.root.join(path), text).unwrap();
    }
    reindex(&inc, "c2");
    let head2 = FakeGit {
        head: "c2",
        dirty: false,
    };
    let fresh = fixture_files(&edited_refs, true);
    let (inc_graph, inc_queries, inc_impact) = dump(&inc, &head2);
    let (fresh_graph, fresh_queries, fresh_impact) = dump(&fresh, &CLEAN);
    assert_ne!(
        inc_graph,
        graph_dump(&backend(&fixture_files(FANOUT_FILES, true), &CLEAN))
    );
    assert_eq!(inc_graph, fresh_graph);
    assert_eq!(inc_queries, fresh_queries);
    assert_eq!(inc_impact, fresh_impact);
    // Edited back, the incremental index gives the checked-in goldens.
    for (path, text) in FANOUT_FILES {
        fs::write(inc.root.join(path), text).unwrap();
    }
    reindex(&inc, "c3");
    let head3 = FakeGit {
        head: "c3",
        dirty: false,
    };
    check_graph_goldens("go-fanout", &inc, &head3, true);
}
