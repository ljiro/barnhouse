#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use barnhouse_domain::knowledge::{QueryScope, descriptor_problems};

use super::transport::{READ_ONLY_TOOLS, parse_envelope};
use super::*;

const LIST: &str = include_str!("../../fixtures/codebase-memory/list_projects.json");
const STATUS: &str = include_str!("../../fixtures/codebase-memory/index_status.json");
const SEARCH: &str = include_str!("../../fixtures/codebase-memory/search_graph.json");
const LOOKUP: &str = include_str!("../../fixtures/codebase-memory/search_graph_lookup.json");
const TRACE: &str = include_str!("../../fixtures/codebase-memory/trace_path.json");
const NOT_INDEXED: &str = include_str!("../../fixtures/codebase-memory/error_not_indexed.json");

/// Replays fixture envelopes and records every call.
struct Replay {
    version: Result<String, String>,
    root: PathBuf,
    responses: BTreeMap<&'static str, &'static str>,
    calls: RefCell<Vec<(String, Value)>>,
}

impl Replay {
    fn new(root: &Path) -> Self {
        Self {
            version: Ok("codebase-memory-mcp 0.12.1".into()),
            root: root.to_path_buf(),
            responses: BTreeMap::from([
                ("list_projects", LIST),
                ("index_status", STATUS),
                ("search_graph", SEARCH),
                ("trace_path", TRACE),
            ]),
            calls: RefCell::new(Vec::new()),
        }
    }

    fn tools(&self) -> Vec<String> {
        self.calls.borrow().iter().map(|(t, _)| t.clone()).collect()
    }
}

impl CbmTransport for Replay {
    fn version(&self, _: &CancelToken) -> BackendResult<String> {
        self.version.clone().map_err(BackendError::Unavailable)
    }

    fn run_tool(&self, tool: &str, args_json: &str, _: &CancelToken) -> BackendResult<String> {
        let args: Value = serde_json::from_str(args_json).unwrap();
        let lookup = args.get("name_pattern").is_some();
        self.calls.borrow_mut().push((tool.to_owned(), args));
        let body = if lookup {
            LOOKUP
        } else {
            self.responses
                .get(tool)
                .copied()
                .unwrap_or_else(|| panic!("unexpected tool {tool}"))
        };
        // The placeholder sits inside a JSON string: insert the escaped form.
        let root = serde_json::to_string(&reported_path(&self.root.to_string_lossy())).unwrap();
        let root = &root[1..root.len() - 1];
        Ok(body.replace("{{ROOT}}", root))
    }
}

/// A root as codebase-memory reports it (`cbm_canonical_path`, then
/// `cbm_normalize_path_sep`): on Windows without the `\\?\` prefix that
/// `std::fs::canonicalize` adds, and with forward slashes. Appending
/// `/backend` to a verbatim path would not work, as `/` is no separator there.
fn reported_path(canonical: &str) -> String {
    canonical
        .strip_prefix(r"\\?\")
        .unwrap_or(canonical)
        .replace('\\', "/")
}

#[test]
fn fake_backend_reports_windows_roots_like_codebase_memory() {
    assert_eq!(
        reported_path(r"\\?\C:\Users\me\Temp\.tmp1"),
        "C:/Users/me/Temp/.tmp1"
    );
    assert_eq!(reported_path("/private/tmp/x"), "/private/tmp/x");
}

fn repo_id(s: &str) -> RepositoryId {
    RepositoryId::new(s).unwrap()
}

/// A workspace with `backend` (bound to the fixture project) and `frontend`
/// (not known to codebase-memory).
fn workspace() -> (tempfile::TempDir, Vec<RepositoryRef>) {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    for (dir, file, body) in [
        (
            "backend/src/users",
            "service.ts",
            "export class UserService {\n  constructor() {}\n  list() {\n    return [];\n  }\n}\n",
        ),
        ("frontend/src", "app.ts", "export const app = 1;\n"),
    ] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
        std::fs::write(root.join(dir).join(file), body).unwrap();
    }
    let repos = vec![
        RepositoryRef {
            id: repo_id("backend"),
            root: root.join("backend"),
        },
        RepositoryRef {
            id: repo_id("frontend"),
            root: root.join("frontend"),
        },
    ];
    (tmp, repos)
}

fn backend(tmp: &tempfile::TempDir, repos: Vec<RepositoryRef>) -> CbmBackend<Replay> {
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    CbmBackend::new(Replay::new(&root), repos)
}

fn scope(repos: &[&str]) -> QueryScope {
    QueryScope {
        repositories: repos.iter().map(|r| repo_id(r)).collect(),
        limit: 10,
        ..QueryScope::default()
    }
}

#[test]
fn advertised_capabilities_match_implementations() {
    let (tmp, repos) = workspace();
    let b = backend(&tmp, repos);
    assert!(
        descriptor_problems(&b).is_empty(),
        "{:?}",
        descriptor_problems(&b)
    );
    let d = b.descriptor();
    assert_eq!(d.id.as_str(), "codebase-memory");
    assert_eq!(d.version, "0.12.1");
    for cap in [
        Capability::FileSearch,
        Capability::TextSearch,
        Capability::Indexing,
    ] {
        assert!(d.capability(cap).is_none(), "{cap} must not be advertised");
    }
}

#[test]
fn only_read_only_tools_can_be_called() {
    let (tmp, repos) = workspace();
    let b = backend(&tmp, repos);
    for tool in [
        "index_repository",
        "delete_project",
        "manage_adr",
        "ingest_traces",
        "query_graph",
    ] {
        let err = call_tool(&b.transport, tool, &json!({}), &CancelToken::new()).unwrap_err();
        assert!(
            matches!(err, BackendError::InvalidRequest(_)),
            "{tool}: {err}"
        );
    }
    let err = call_tool(
        &b.transport,
        "search_graph",
        &json!({"project": "p", "persistence": true}),
        &CancelToken::new(),
    )
    .unwrap_err();
    assert!(err.to_string().contains("persistence"));
    assert!(
        b.transport.tools().is_empty(),
        "nothing reached the process"
    );
    assert!(!READ_ONLY_TOOLS.contains(&"index_repository"));
}

#[test]
fn envelopes_are_parsed_and_errors_classified() {
    let ok = parse_envelope(STATUS).unwrap();
    assert_eq!(ok["status"], "ready");
    // Text-only envelope (no structuredContent).
    let text = r#"{"content":[{"type":"text","text":"{\"status\":\"empty\"}"}],"isError":false}"#;
    assert_eq!(parse_envelope(text).unwrap()["status"], "empty");
    let err = parse_envelope(NOT_INDEXED).unwrap_err();
    assert!(transport::is_not_indexed(&err), "{err}");
    assert!(matches!(
        parse_envelope("not json").unwrap_err(),
        BackendError::Contract(_)
    ));
    let tree = r#"{"content":[{"type":"text","text":"results[1]{qn}: x"}],"isError":false}"#;
    assert!(matches!(
        parse_envelope(tree).unwrap_err(),
        BackendError::Contract(_)
    ));
}

#[test]
fn version_gates_health() {
    let (tmp, repos) = workspace();
    let cases = [
        (Ok("codebase-memory-mcp 0.12.1"), "available"),
        (Ok("codebase-memory-mcp 0.12.4"), "available"),
        (Ok("codebase-memory-mcp 0.11.9"), "unavailable"),
        (Ok("codebase-memory-mcp 0.13.0"), "degraded"),
        (Ok("garbage"), "unavailable"),
        (Err("not found"), "unavailable"),
    ];
    for (version, expected) in cases {
        let mut b = backend(&tmp, repos.clone());
        b.transport.version = version.map(str::to_owned).map_err(str::to_owned);
        let state = match b.health() {
            BackendHealth::Available => "available",
            BackendHealth::Degraded(_) => "degraded",
            BackendHealth::Unavailable(_) => "unavailable",
        };
        assert_eq!(state, expected, "{version:?}");
    }
}

#[test]
fn repositories_bind_by_root_directory() {
    let (tmp, repos) = workspace();
    let b = backend(&tmp, repos.clone());
    let bound = b.binding(&repos[0]).unwrap().unwrap();
    assert_eq!(bound.external_ref, "ws-backend");
    assert!(b.binding(&repos[1]).unwrap().is_none());
    assert!(matches!(
        b.freshness(&repos[1]),
        Err(BackendError::NotIndexed(_))
    ));
    assert_eq!(b.health(), BackendHealth::Available);

    // No repository bound: usable only in name, with a reason.
    let lonely = backend(&tmp, vec![repos[1].clone()]);
    assert!(matches!(lonely.health(), BackendHealth::Degraded(_)));
}

#[test]
fn freshness_follows_the_codebase_memory_verdict() {
    let (tmp, repos) = workspace();
    let b = backend(&tmp, repos.clone());
    let f = b.freshness(&repos[0]).unwrap();
    assert_eq!(f.freshness, EvidenceFreshness::Fresh);
    assert_eq!(
        f.source_state,
        SourceState::Commit {
            sha: "1".repeat(40)
        }
    );
    let status = |verdict: &str, reasons: &[&str]| {
        model::index_status(&json!({
            "status": "ready",
            "freshness": {"verdict": verdict, "reasons": reasons},
        }))
        .unwrap()
        .freshness
    };
    assert_eq!(
        status("stale", &["tracked_changes_present"]),
        EvidenceFreshness::Dirty
    );
    assert_eq!(
        status(
            "stale",
            &["indexed_checkout_mismatch", "tracked_changes_present"]
        ),
        EvidenceFreshness::Stale
    );
    assert_eq!(
        status("unknown", &["untracked_not_indexed"]),
        EvidenceFreshness::Unknown
    );
}

#[test]
fn search_maps_rows_to_backend_neutral_evidence() {
    let (tmp, repos) = workspace();
    let b = backend(&tmp, repos);
    let page = b
        .search_symbols(
            &SymbolQuery {
                text: "list users".into(),
                kinds: Vec::new(),
                scope: scope(&["backend"]),
            },
            &CancelToken::new(),
        )
        .unwrap();
    let refs: Vec<&str> = page
        .items
        .iter()
        .map(|e| e.native_ref.as_deref().unwrap())
        .collect();
    assert_eq!(
        refs,
        vec![
            "backend:src/users/service.ts#UserService.list",
            "backend:src/users/service.ts#UserService",
            // `index` files contribute no module segment.
            "backend:src/users/index.ts#listUsers",
        ]
    );
    let first = &page.items[0];
    assert_eq!(first.lines, Some((3, 5)));
    assert_eq!(first.evidence, EvidenceClass::Observed);
    assert_eq!(first.confidence, None, "no invented confidence");
    assert_eq!(first.freshness, EvidenceFreshness::Fresh);
    assert_eq!(first.summary, "method UserService.list");
    assert!(first.problems().is_empty());
    assert_eq!(page.total, Some(3));

    let (_, args) = b
        .transport
        .calls
        .borrow()
        .iter()
        .find(|(t, _)| t == "search_graph")
        .cloned()
        .unwrap();
    assert_eq!(args["project"], "ws-backend");
    assert_eq!(args["format"], "json");
    assert!(args.get("persistence").is_none());
}

#[test]
fn unsupported_filters_and_unbound_repositories_are_reported() {
    let (tmp, repos) = workspace();
    let b = backend(&tmp, repos);
    let mut q = SymbolQuery {
        text: "x".into(),
        kinds: vec![barnhouse_domain::SymbolKind::Class],
        scope: scope(&["backend"]),
    };
    assert!(matches!(
        b.search_symbols(&q, &CancelToken::new()),
        Err(BackendError::Unsupported(Capability::SymbolSearch))
    ));
    q.kinds.clear();
    q.scope = scope(&["frontend"]);
    assert!(matches!(
        b.search_symbols(&q, &CancelToken::new()),
        Err(BackendError::NotIndexed(_))
    ));
}

#[test]
fn lookup_matches_exact_file_relative_names() {
    let (tmp, repos) = workspace();
    let b = backend(&tmp, repos);
    let hits = b
        .lookup_symbol(
            "UserService.list",
            Some(&repo_id("backend")),
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(hits.len(), 1, "AdminService.list is a different symbol");
    assert_eq!(hits[0].path.as_deref(), Some("src/users/service.ts"));
    let calls = b.transport.calls.borrow();
    let (_, args) = calls.iter().find(|(t, _)| t == "search_graph").unwrap();
    assert_eq!(args["name_pattern"], "^list$");
}

#[test]
fn snippets_are_read_from_the_working_tree() {
    let (tmp, repos) = workspace();
    let b = backend(&tmp, repos);
    let node = NodeRef::Symbol {
        repository_id: repo_id("backend"),
        qualified_name: "UserService.list".into(),
        path: Some("src/users/service.ts".into()),
    };
    let (ev, text) = b.snippet(&node, 50, &CancelToken::new()).unwrap().unwrap();
    assert_eq!(text, "  list() {\n    return [];\n  }");
    assert_eq!(ev.lines, Some((3, 5)));
    let lookups = b
        .transport
        .tools()
        .iter()
        .filter(|t| *t == "search_graph")
        .count();
    assert_eq!(lookups, 1);
    // A second read uses the location already seen.
    b.snippet(&node, 50, &CancelToken::new()).unwrap().unwrap();
    let lookups = b
        .transport
        .tools()
        .iter()
        .filter(|t| *t == "search_graph")
        .count();
    assert_eq!(lookups, 1);

    let escape = NodeRef::File {
        repository_id: repo_id("backend"),
        path: "../frontend/src/app.ts".into(),
    };
    assert!(b.snippet(&escape, 10, &CancelToken::new()).is_err());
}

#[test]
fn traces_carry_resolution_class_and_confidence() {
    let (tmp, repos) = workspace();
    let b = backend(&tmp, repos);
    let start = NodeRef::Symbol {
        repository_id: repo_id("backend"),
        qualified_name: "UserService.list".into(),
        path: Some("src/users/service.ts".into()),
    };
    let page = b
        .trace(
            &TraceRequest {
                start: start.clone(),
                direction: Direction::Both,
                depth: 2,
                relationships: Vec::new(),
                limit: 20,
            },
            &CancelToken::new(),
        )
        .unwrap();
    let summary: Vec<(&str, u8, EvidenceClass, Option<f64>)> = page
        .items
        .iter()
        .map(|s| {
            (
                s.relationship.as_str(),
                s.depth,
                s.evidence.evidence,
                s.evidence.confidence,
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            ("CALLS", 1, EvidenceClass::Derived, Some(0.95)),
            ("CALLS*2", 2, EvidenceClass::Inferred, Some(0.6)),
            ("CALLS", 1, EvidenceClass::Inferred, None),
        ]
    );
    assert_eq!(page.items[0].from, start);
    assert_eq!(page.items[2].to, start, "callers point at the start");
    assert_eq!(page.total, Some(3));
    let calls = b.transport.calls.borrow();
    let (_, args) = calls.iter().find(|(t, _)| t == "trace_path").unwrap();
    assert_eq!(
        args["function_name"],
        "ws-backend.src.users.service.UserService.list"
    );
    assert_eq!(args["include_evidence"], true);
    drop(calls);

    let file = TraceRequest {
        start: NodeRef::File {
            repository_id: repo_id("backend"),
            path: "src/users/service.ts".into(),
        },
        direction: Direction::Outgoing,
        depth: 1,
        relationships: Vec::new(),
        limit: 5,
    };
    assert!(matches!(
        b.trace(&file, &CancelToken::new()),
        Err(BackendError::Unsupported(Capability::DependencyTrace))
    ));
}

#[test]
fn qualified_names_map_to_file_relative_names() {
    assert_eq!(
        model::module_prefix("proj", "src/users/service.ts"),
        "proj.src.users.service"
    );
    assert_eq!(model::module_prefix("proj", "src/index.ts"), "proj.src");
    assert_eq!(model::module_prefix("proj", "index.ts"), "proj");
    assert_eq!(
        model::local_name("proj.src.a.Foo.bar", "proj", "src/a.py"),
        Some("Foo.bar")
    );
    assert_eq!(
        model::local_name("proj.src.b.Foo", "proj", "src/a.py"),
        None
    );
    assert_eq!(model::local_name("proj.src.a", "proj", "src/a.py"), None);
}

#[test]
fn versions_parse() {
    assert_eq!(
        model::parse_version("codebase-memory-mcp 0.12.1\n"),
        Some((0, 12, 1))
    );
    assert_eq!(model::parse_version("v1.2.3-rc1"), Some((1, 2, 3)));
    assert_eq!(model::parse_version("codebase-memory-mcp dev"), None);
}

/// The real process transport, against fake executables.
#[cfg(unix)]
mod cli {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    use super::super::transport::{CliTransport, resolve_program};
    use super::*;

    fn fake(dir: &Path, name: &str, body: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(
            &path,
            format!("#!/bin/sh\n[ -n \"$FAKE_PROBE\" ] && exit 0\n{body}\n"),
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        // A parallel test's fork can hold our write descriptor until it execs,
        // and exec then fails with ETXTBSY (os error 26). Wait that out here
        // so the test's own spawn never sees it.
        for _ in 0..200 {
            match std::process::Command::new(&path)
                .env("FAKE_PROBE", "1")
                .output()
            {
                Err(e) if e.raw_os_error() == Some(26) => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                _ => break,
            }
        }
        path
    }

    #[test]
    fn arguments_travel_in_a_file_and_the_envelope_is_returned() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("response.json"), STATUS).unwrap();
        let script = fake(
            tmp.path(),
            "cbm",
            r#"if [ "$1" = "--version" ]; then echo "codebase-memory-mcp 0.12.1"; exit 0; fi
d=$(dirname "$0")
printf '%s\n' "$@" > "$d/argv"
for last; do :; done
cp "$last" "$d/args"
cat "$d/response.json""#,
        );
        let t = CliTransport::resolve(script.to_str().unwrap(), Duration::from_secs(10)).unwrap();
        assert_eq!(
            t.version(&CancelToken::new()).unwrap(),
            "codebase-memory-mcp 0.12.1"
        );
        let payload = call_tool(
            &t,
            "index_status",
            &json!({"project": "ws-backend", "format": "json"}),
            &CancelToken::new(),
        )
        .unwrap();
        assert_eq!(payload["status"], "ready");
        let argv = std::fs::read_to_string(tmp.path().join("argv")).unwrap();
        let argv: Vec<&str> = argv.lines().collect();
        assert_eq!(
            &argv[..5],
            &["cli", "--quiet", "--json", "index_status", "--args-file"]
        );
        assert_eq!(argv.len(), 6);
        assert!(!Path::new(argv[5]).exists(), "arguments file is removed");
        let args: Value =
            serde_json::from_str(&std::fs::read_to_string(tmp.path().join("args")).unwrap())
                .unwrap();
        assert_eq!(args, json!({"project": "ws-backend", "format": "json"}));
    }

    #[test]
    fn slow_processes_time_out_and_cancellation_stops_them() {
        let tmp = tempfile::tempdir().unwrap();
        let script = fake(tmp.path(), "slow", "sleep 5");
        let t =
            CliTransport::resolve(script.to_str().unwrap(), Duration::from_millis(200)).unwrap();
        let started = Instant::now();
        let err = t
            .run_tool("index_status", "{}", &CancelToken::new())
            .unwrap_err();
        assert!(matches!(err, BackendError::Timeout(_)), "{err}");
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "killed, not awaited"
        );

        let cancel = CancelToken::new();
        cancel.cancel();
        let t = CliTransport::resolve(script.to_str().unwrap(), Duration::from_secs(10)).unwrap();
        let err = t.run_tool("index_status", "{}", &cancel).unwrap_err();
        assert!(matches!(err, BackendError::Cancelled), "{err}");
    }

    #[test]
    fn failures_report_a_bounded_screened_message() {
        let tmp = tempfile::tempdir().unwrap();
        let script = fake(
            tmp.path(),
            "fails",
            "echo 'daemon admission refused: build mismatch' >&2; exit 1",
        );
        let t = CliTransport::resolve(script.to_str().unwrap(), Duration::from_secs(10)).unwrap();
        let err = t
            .run_tool("index_status", "{}", &CancelToken::new())
            .unwrap_err();
        assert_eq!(
            err.to_string(),
            "backend error: daemon admission refused: build mismatch"
        );

        let secret = ["password=", "Sup3rS3cretValue"].concat();
        let leaky = fake(tmp.path(), "leaky", &format!("echo '{secret}' >&2; exit 1"));
        let t = CliTransport::resolve(leaky.to_str().unwrap(), Duration::from_secs(10)).unwrap();
        let err = t
            .run_tool("index_status", "{}", &CancelToken::new())
            .unwrap_err();
        assert!(!err.to_string().contains("Sup3r"), "{err}");
    }

    #[test]
    fn programs_resolve_from_absolute_paths_or_path_only() {
        let tmp = tempfile::tempdir().unwrap();
        let script = fake(tmp.path(), "codebase-memory-mcp", "exit 0");
        let path_var = Some(tmp.path().as_os_str().to_owned());
        assert_eq!(
            resolve_program("codebase-memory-mcp", path_var.clone()).unwrap(),
            script
        );
        assert!(resolve_program("missing-tool", path_var.clone()).is_err());
        assert!(resolve_program("bin/codebase-memory-mcp", path_var).is_err());
        let not_exec = tmp.path().join("plain");
        std::fs::write(&not_exec, "x").unwrap();
        assert!(resolve_program(not_exec.to_str().unwrap(), None).is_err());
        assert!(resolve_program("", None).is_err());

        let missing = CliTransport::new("/nonexistent/codebase-memory-mcp", Duration::from_secs(1));
        assert!(missing.program().is_none());
        assert!(matches!(
            missing.version(&CancelToken::new()),
            Err(BackendError::Unavailable(_))
        ));
        let b = CbmBackend::new(missing, Vec::new());
        assert!(matches!(b.health(), BackendHealth::Unavailable(_)));
    }
}
