use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use barnhouse_database::SqliteStoreProvider;
use barnhouse_domain::knowledge::{BackendHealth, Direction, EvidenceFreshness, NodeRef};
use barnhouse_repositories::GitCli;
use barnhouse_shared::CancelToken;
use barnhouse_workspace::WorkspaceLayout;

use super::*;
use crate::ErrorKind;
use crate::index::{IndexRequest, IndexService, LocalIndexService};
use crate::repository::{LocalRepositoryService, RegisterRepository, RepositoryService};
use crate::trim::{Budgeted, trim_page};
use crate::workspace::{InitializeWorkspace, LocalWorkspaceService, WorkspaceService};

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=T", "-c", "user.email=t@example.invalid"])
        .args([
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?}");
}

struct Fx {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    layout: WorkspaceLayout,
}

fn fixture(index: bool) -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap().join("ws");
    fs::create_dir_all(&root).unwrap();
    LocalWorkspaceService::new(SqliteStoreProvider)
        .initialize(InitializeWorkspace {
            root: root.clone(),
            id: Some("ws".into()),
            name: None,
        })
        .unwrap();
    let layout = WorkspaceLayout::open_existing(&root).unwrap();
    let repos: &[(&str, &[(&str, &str)])] = &[
        (
            "backend",
            &[
                (
                    "src/users/model.ts",
                    "export interface User { id: string }\n",
                ),
                (
                    "src/users/service.ts",
                    "import { User } from './model';\nexport class UserService { find(id: string): User { return { id }; } }\n",
                ),
                (
                    "src/server.ts",
                    "import { UserService } from './users/service';\napp.get('/api/users/:id', (req, res) => res.json({}));\n",
                ),
            ],
        ),
        (
            "frontend",
            &[
                (
                    "src/api.ts",
                    "export async function fetchUser(id: string) { return fetch(`/api/users/${id}`); }\n",
                ),
                ("src/model.ts", "export interface User { name: string }\n"),
            ],
        ),
    ];
    for (name, files) in repos {
        let dir = root.join(name);
        for (path, content) in *files {
            let p = dir.join(path);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, content).unwrap();
        }
        git(&dir, &["init", "-q"]);
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "init"]);
        LocalRepositoryService::new(SqliteStoreProvider, GitCli::new())
            .register(
                &layout,
                RegisterRepository {
                    path: dir,
                    ..Default::default()
                },
            )
            .unwrap();
    }
    if index {
        LocalIndexService::new(SqliteStoreProvider, GitCli::new())
            .index(
                &layout,
                &IndexRequest::default(),
                &CancelToken::new(),
                &|_, _| {},
            )
            .unwrap();
    }
    Fx {
        _tmp: tmp,
        root,
        layout,
    }
}

fn svc() -> LocalKnowledgeService<SqliteStoreProvider, GitCli> {
    LocalKnowledgeService::new(SqliteStoreProvider, GitCli::new())
}

fn search(f: &Fx, text: &str) -> EvidencePage {
    svc()
        .search(
            &f.layout,
            &SearchRequest {
                text: text.into(),
                limit: 20,
                ..SearchRequest::default()
            },
            &CancelToken::new(),
        )
        .unwrap()
}

#[test]
fn parses_targets() {
    let (r, t) = parse_target("backend:src/a.ts").unwrap();
    assert_eq!(r.unwrap().as_str(), "backend");
    assert_eq!(
        t,
        NodeTarget::InFile {
            path: "src/a.ts".into(),
            symbol: None
        }
    );
    let (_, t) = parse_target("backend:src/a.ts#A.b").unwrap();
    assert_eq!(
        t,
        NodeTarget::InFile {
            path: "src/a.ts".into(),
            symbol: Some("A.b".into())
        }
    );
    let (r, t) = parse_target("backend#User").unwrap();
    assert_eq!(
        (r.unwrap().as_str(), t),
        ("backend", NodeTarget::Symbol("User".into()))
    );
    let (r, t) = parse_target("UserService.find").unwrap();
    assert_eq!(
        (r, t),
        (None, NodeTarget::Symbol("UserService.find".into()))
    );
    for bad in [
        "",
        "backend:",
        "backend#",
        "Bad Repo:x.ts",
        "backend:../x.ts",
        "backend:src/../../x.ts#A",
        "backend:/etc/passwd",
        "backend:src\\..\\x.ts",
    ] {
        assert_eq!(
            parse_target(bad).unwrap_err().kind(),
            ErrorKind::InvalidInput,
            "{bad}"
        );
    }
}

#[test]
fn search_spans_repositories_with_provenance() {
    let f = fixture(true);
    let page = search(&f, "user");
    assert_eq!(page.backend, "native");
    let repos: std::collections::BTreeSet<&str> = page
        .items
        .iter()
        .map(|i| i.repository_id.as_str())
        .collect();
    assert_eq!(
        repos.into_iter().collect::<Vec<_>>(),
        vec!["backend", "frontend"]
    );
    assert!(
        page.items
            .iter()
            .all(|i| i.freshness == EvidenceFreshness::Fresh)
    );
    assert!(page.warnings.is_empty(), "{:?}", page.warnings);

    let files = svc()
        .search(
            &f.layout,
            &SearchRequest {
                text: "model".into(),
                target: SearchTarget::Files,
                repositories: vec!["frontend".into()],
                limit: 10,
                ..SearchRequest::default()
            },
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(files.items.len(), 1);
    assert_eq!(files.items[0].path.as_deref(), Some("src/model.ts"));
}

fn disable_auto_refresh(f: &Fx) {
    let path = f.layout.config_path();
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("auto_refresh = true"), "{text}");
    fs::write(
        &path,
        text.replace("auto_refresh = true", "auto_refresh = false"),
    )
    .unwrap();
}

#[test]
fn queries_refresh_changed_files_and_count_verified_edits_as_fresh() {
    let f = fixture(true);
    let backend = f.root.join("backend");
    // Uncommitted edit, made without any hook.
    fs::write(
        backend.join("src/users/service.ts"),
        "export class AccountService { find(id: string) { return id; } }\n",
    )
    .unwrap();
    // The refresh before a query has a wall-clock budget; on a slow machine
    // it can run out, and a later query finishes the work.
    let started = std::time::Instant::now();
    let mut page = search(&f, "AccountService");
    while page.items.is_empty() && started.elapsed() < std::time::Duration::from_secs(60) {
        page = search(&f, "AccountService");
    }
    assert!(!page.items.is_empty(), "{:?}", page.warnings);
    assert_eq!(page.items[0].path.as_deref(), Some("src/users/service.ts"));
    assert_eq!(page.items[0].freshness, EvidenceFreshness::Fresh);
    assert!(page.warnings.is_empty(), "{:?}", page.warnings);
    assert!(search(&f, "UserService").items.is_empty());
}

const NEW_FILE: &str = "src/brand_new.ts";
const NEW_SYMBOL: &str = "brandNewHandler";

fn add_untracked(f: &Fx) {
    fs::write(
        f.root.join("backend").join(NEW_FILE),
        format!("export function {NEW_SYMBOL}() {{ return 1; }}\n"),
    )
    .unwrap();
}

fn index_all(f: &Fx) {
    LocalIndexService::new(SqliteStoreProvider, GitCli::new())
        .index(
            &f.layout,
            &IndexRequest::default(),
            &CancelToken::new(),
            &|_, _| {},
        )
        .unwrap();
}

/// ADR 0069: `search` does not look for new untracked files, but still
/// brings tracked edits up to date; `barnhouse index` finds the new file.
#[test]
fn search_leaves_new_untracked_files_to_the_next_index_but_sees_tracked_edits() {
    let f = fixture(true);
    let backend = f.root.join("backend");
    add_untracked(&f);
    // A tracked edit made at the same time.
    fs::write(
        backend.join("src/users/service.ts"),
        "export class AccountService { find(id: string) { return id; } }\n",
    )
    .unwrap();
    let started = std::time::Instant::now();
    let mut page = search(&f, "AccountService");
    while page.items.is_empty() && started.elapsed() < std::time::Duration::from_secs(60) {
        page = search(&f, "AccountService");
    }
    assert_eq!(page.items[0].path.as_deref(), Some("src/users/service.ts"));
    assert_eq!(page.items[0].freshness, EvidenceFreshness::Fresh);
    assert!(search(&f, NEW_SYMBOL).items.is_empty());
    assert!(search(&f, "brand_new").items.is_empty());
    // The next index finds it.
    index_all(&f);
    let found = search(&f, NEW_SYMBOL);
    assert_eq!(found.items[0].path.as_deref(), Some(NEW_FILE));
}

/// The other queries that sync still look for untracked files first.
#[test]
fn lookup_and_impact_still_find_new_untracked_files() {
    let f = fixture(true);
    add_untracked(&f);
    let started = std::time::Instant::now();
    let mut found = svc().lookup(&f.layout, NEW_SYMBOL, None).unwrap();
    while found.items.is_empty() && started.elapsed() < std::time::Duration::from_secs(60) {
        found = svc().lookup(&f.layout, NEW_SYMBOL, None).unwrap();
    }
    assert_eq!(found.items.len(), 1, "{:?}", found.warnings);
    assert_eq!(found.items[0].path.as_deref(), Some(NEW_FILE));
    // The index now has it, so search finds it too.
    assert_eq!(
        search(&f, NEW_SYMBOL).items[0].path.as_deref(),
        Some(NEW_FILE)
    );

    let g = fixture(true);
    add_untracked(&g);
    let target = format!("backend:{NEW_FILE}");
    let started = std::time::Instant::now();
    let mut impact = svc().impact(
        &g.layout,
        std::slice::from_ref(&target),
        2,
        20,
        &CancelToken::new(),
    );
    while impact.is_err() && started.elapsed() < std::time::Duration::from_secs(60) {
        impact = svc().impact(
            &g.layout,
            std::slice::from_ref(&target),
            2,
            20,
            &CancelToken::new(),
        );
    }
    impact.expect("impact resolves a new untracked file");
}

#[test]
fn stale_evidence_is_flagged() {
    let f = fixture(true);
    disable_auto_refresh(&f);
    let backend = f.root.join("backend");
    fs::write(backend.join("src/new.ts"), "export const x = 1;\n").unwrap();
    git(&backend, &["add", "-A"]);
    git(&backend, &["commit", "-q", "-m", "new"]);
    let page = search(&f, "UserService");
    assert_eq!(page.items[0].freshness, EvidenceFreshness::Stale);
    assert!(
        page.warnings
            .iter()
            .any(|w| w.contains("`backend`") && w.contains("stale")),
        "{:?}",
        page.warnings
    );
}

#[test]
fn unindexed_workspace_reports_degraded_backend() {
    let f = fixture(false);
    let page = search(&f, "user");
    assert!(page.items.is_empty());
    assert!(
        page.warnings.iter().any(|w| w.contains("barnhouse index")),
        "{:?}",
        page.warnings
    );
    let backends = svc().backends(&f.layout).unwrap();
    assert_eq!(backends.len(), 1);
    assert!(matches!(backends[0].health, BackendHealth::Degraded(_)));
}

#[test]
fn lookup_trace_and_impact() {
    let f = fixture(true);
    let found = svc().lookup(&f.layout, "UserService.find", None).unwrap();
    assert_eq!(found.items.len(), 1);

    // `User` exists in both repositories: a bare target is ambiguous.
    let err = svc()
        .trace(
            &f.layout,
            "User",
            Direction::Incoming,
            2,
            20,
            &CancelToken::new(),
        )
        .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidInput);
    assert!(
        err.to_string().contains("backend:src/users/model.ts#User"),
        "{err}"
    );

    let report = svc()
        .trace(
            &f.layout,
            "backend#User",
            Direction::Incoming,
            3,
            20,
            &CancelToken::new(),
        )
        .unwrap();
    let importers: Vec<String> = report
        .steps
        .iter()
        .filter_map(|s| match &s.from {
            NodeRef::File { path, .. } => Some(path.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(importers, vec!["src/users/service.ts", "src/server.ts"]);
    assert!(!report.notes.is_empty(), "backend caveats are surfaced");

    let impact = svc()
        .impact(
            &f.layout,
            &["backend:src/users/model.ts".into()],
            3,
            20,
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(impact.steps.len(), report.steps.len());

    assert_eq!(
        svc()
            .trace(
                &f.layout,
                "Nope",
                Direction::Outgoing,
                1,
                5,
                &CancelToken::new()
            )
            .unwrap_err()
            .kind(),
        ErrorKind::NotFound
    );
    assert_eq!(
        svc()
            .trace(
                &f.layout,
                "backend:src/server.ts",
                Direction::Outgoing,
                99,
                5,
                &CancelToken::new()
            )
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidInput
    );
}

#[test]
fn invalid_filters_are_rejected() {
    let f = fixture(true);
    for req in [
        SearchRequest {
            text: "user".into(),
            kinds: vec!["widget".into()],
            limit: 5,
            ..SearchRequest::default()
        },
        SearchRequest {
            text: "user".into(),
            languages: vec!["klingon".into()],
            limit: 5,
            ..SearchRequest::default()
        },
        SearchRequest {
            text: "user".into(),
            repositories: vec!["ghost".into()],
            limit: 5,
            ..SearchRequest::default()
        },
        SearchRequest {
            text: "user".into(),
            limit: 0,
            ..SearchRequest::default()
        },
        SearchRequest {
            text: " ".into(),
            limit: 5,
            ..SearchRequest::default()
        },
    ] {
        let err = svc()
            .search(&f.layout, &req, &CancelToken::new())
            .unwrap_err();
        assert_eq!(err.kind(), ErrorKind::InvalidInput, "{req:?}: {err}");
    }
}

#[test]
fn a_budget_keeps_leading_results_and_pages_on_from_them() {
    let fx = fixture(true);
    let service = LocalKnowledgeService::new(SqliteStoreProvider, GitCli::new());
    let req = SearchRequest {
        text: "user".into(),
        limit: 10,
        ..SearchRequest::default()
    };
    let search = |r: &SearchRequest| service.search(&fx.layout, r, &CancelToken::new()).unwrap();
    let all = search(&req);
    assert!(all.items.len() > 2, "{:?}", all.items.len());
    let render = |p: &Budgeted<EvidencePage>| {
        let lines: String = p
            .result
            .items
            .iter()
            .map(|i| i.summary.clone() + "\n")
            .collect();
        lines + &p.result.warnings.concat()
    };
    let after = |n: u32| {
        Ok(search(&SearchRequest {
            limit: n,
            ..req.clone()
        })
        .next_cursor)
    };
    let two: String = all.items[..2]
        .iter()
        .map(|i| i.summary.clone() + "\n")
        .collect();
    let max = barnhouse_context::estimate_text(&two);
    let cut = trim_page(all.clone(), max, true, Some(&after), render).unwrap();
    let shown = cut.result.items.len();
    assert!(shown >= 2 && shown < all.items.len());
    assert_eq!(cut.budget.unwrap().shown, shown as u64);
    let rest = search(&SearchRequest {
        cursor: cut.result.next_cursor.clone(),
        ..req.clone()
    });
    assert_eq!(rest.items[0].native_ref, all.items[shown].native_ref);

    let roomy = trim_page(all.clone(), 100_000, true, Some(&after), render).unwrap();
    assert_eq!(roomy.result.items.len(), all.items.len());
    assert_eq!(roomy.result.next_cursor, all.next_cursor);
}

#[test]
fn ambiguous_names_list_the_likeliest_first() {
    let fx = fixture(false);
    let dir = fx.root.join("backend");
    let write = |path: &str, text: &str| {
        let p = dir.join(path);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    };
    write("a/local.ts", "function pick() {}\n");
    write("b/quiet.ts", "export function pick() {}\n");
    write("c/used.ts", "export function pick() {}\n");
    write(
        "c/user.ts",
        "import { pick } from './used';\nexport function go() { pick(); }\n",
    );
    write("a/tests/pick.ts", "export function pick() {}\n");
    for n in 0..8 {
        write(&format!("z/p{n}.ts"), "function pick() {}\n");
    }
    LocalIndexService::new(SqliteStoreProvider, GitCli::new())
        .index(
            &fx.layout,
            &IndexRequest::default(),
            &CancelToken::new(),
            &|_, _| {},
        )
        .unwrap();
    let err = LocalKnowledgeService::new(SqliteStoreProvider, GitCli::new())
        .trace(
            &fx.layout,
            "pick",
            Direction::Incoming,
            1,
            10,
            &CancelToken::new(),
        )
        .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidInput);
    let message = err.to_string();
    let at = |p: &str| message.find(p).unwrap_or_else(|| panic!("{p}: {message}"));
    // Exported and called, exported, exported test, then the rest by path.
    assert!(at("c/used.ts#pick") < at("b/quiet.ts#pick"), "{message}");
    assert!(
        at("b/quiet.ts#pick") < at("a/tests/pick.ts#pick"),
        "{message}"
    );
    assert!(
        at("a/tests/pick.ts#pick") < at("a/local.ts#pick"),
        "{message}"
    );
    assert_eq!(message.matches("#pick").count(), 10, "{message}");
    assert!(message.contains("(and 2 more;"), "{message}");
}

#[test]
fn a_path_is_as_weak_as_its_weakest_hop() {
    use barnhouse_domain::knowledge::EvidenceClass::{Derived, Inferred, Observed};
    let fx = fixture(true);
    let service = LocalKnowledgeService::new(SqliteStoreProvider, GitCli::new());
    let template = service
        .trace(
            &fx.layout,
            "backend:src/users/service.ts",
            Direction::Outgoing,
            1,
            10,
            &CancelToken::new(),
        )
        .unwrap()
        .steps
        .remove(0);
    assert_eq!(template.path_evidence, Some(template.evidence.evidence));
    let node = |p: &str| NodeRef::File {
        repository_id: template.evidence.repository_id.clone(),
        path: p.into(),
    };
    let step = |from: &str, to: &str, depth, class| {
        let mut s = template.clone();
        (s.from, s.to, s.depth) = (node(from), node(to), depth);
        s.evidence.evidence = class;
        s
    };
    // Outgoing: a→b (inferred), a→c (derived); b and c both reach d.
    let mut steps = vec![
        step("a", "b", 1, Inferred),
        step("a", "c", 1, Derived),
        step("b", "e", 2, Observed),
        step("b", "d", 2, Observed),
        step("c", "d", 2, Observed),
        step("d", "f", 3, Observed),
        step("x", "y", 3, Observed),
    ];
    mark_paths(&mut steps, Direction::Outgoing);
    let classes: Vec<_> = steps.iter().map(|s| s.path_evidence.unwrap()).collect();
    assert_eq!(
        classes,
        [
            Inferred, Derived, Inferred, Inferred, Derived, Derived, Inferred
        ]
    );
    // Incoming paths follow `to` back to `from`.
    let mut steps = vec![step("b", "a", 1, Inferred), step("c", "b", 2, Derived)];
    mark_paths(&mut steps, Direction::Incoming);
    assert_eq!(steps[1].path_evidence, Some(Inferred));
}

#[test]
fn parses_paths_without_a_repository() {
    for (raw, path, symbol) in [
        ("src/auth.py", "src/auth.py", None),
        ("./src/auth.py", "src/auth.py", None),
        ("auth.go", "auth.go", None),
        ("src/auth.py#login", "src/auth.py", Some("login")),
    ] {
        let (r, t) = parse_target(raw).unwrap();
        assert_eq!(r, None, "{raw}");
        assert_eq!(
            t,
            NodeTarget::InFile {
                path: path.into(),
                symbol: symbol.map(str::to_owned)
            },
            "{raw}"
        );
    }
    for bad in ["../x.py", "src/../../x.py", "/etc/passwd"] {
        assert_eq!(
            parse_target(bad).unwrap_err().kind(),
            ErrorKind::InvalidInput,
            "{bad}"
        );
    }
}

fn trace_target(f: &Fx, target: &str) -> AppResult<crate::knowledge::TraceReport> {
    svc().trace(
        &f.layout,
        target,
        Direction::Outgoing,
        1,
        10,
        &CancelToken::new(),
    )
}

#[test]
fn a_bare_or_absolute_path_traces_like_repo_path() {
    let f = fixture(true);
    let want = trace_target(&f, "backend:src/users/service.ts").unwrap();
    assert!(!want.steps.is_empty());
    let abs = f.root.join("backend/src/users/service.ts");
    for target in ["src/users/service.ts".to_owned(), abs.display().to_string()] {
        let got = trace_target(&f, &target).unwrap();
        assert_eq!(got.steps.len(), want.steps.len(), "{target}");
    }
    // An unknown path is not found and points at `repo:path`.
    let err = trace_target(&f, "src/nothing.ts").unwrap_err();
    assert_eq!(err.kind(), ErrorKind::NotFound);
    assert!(err.to_string().contains("repo:path"), "{err}");
    // Absolute on every platform (a bare `/x` has no drive letter on Windows).
    let elsewhere = std::env::temp_dir().join("barnhouse-not-registered/a.ts");
    let outside = trace_target(&f, &elsewhere.display().to_string()).unwrap_err();
    assert_eq!(outside.kind(), ErrorKind::InvalidInput);
    let m = outside.to_string();
    assert!(m.contains("outside every registered repository"), "{m}");
    assert!(m.contains("backend") && m.contains("frontend"), "{m}");
}

#[test]
fn a_short_name_resolves_when_unambiguous() {
    let f = fixture(true);
    let by_short = trace_target(&f, "find").unwrap();
    let by_full = trace_target(&f, "UserService.find").unwrap();
    assert_eq!(by_short.steps.len(), by_full.steps.len());
    assert!(trace_target(&f, "fetchUser").is_ok());
    let missing = trace_target(&f, "nopeNothing").unwrap_err();
    assert_eq!(missing.kind(), ErrorKind::NotFound);
    assert!(missing.to_string().contains("without `exact`"), "{missing}");
}

#[test]
fn a_short_name_in_two_places_lists_exact_ids() {
    let fx = fixture(false);
    let dir = fx.root.join("backend");
    fs::write(
        dir.join("src/a.ts"),
        "export class A { run() {} }\nexport class B { run() {} }\n",
    )
    .unwrap();
    LocalIndexService::new(SqliteStoreProvider, GitCli::new())
        .index(
            &fx.layout,
            &IndexRequest::default(),
            &CancelToken::new(),
            &|_, _| {},
        )
        .unwrap();
    let err = trace_target(&fx, "run").unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidInput);
    let m = err.to_string();
    assert!(m.contains("backend:src/a.ts#A.run"), "{m}");
    assert!(m.contains("backend:src/a.ts#B.run"), "{m}");
}
