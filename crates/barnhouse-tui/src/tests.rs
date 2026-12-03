#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use barnhouse_application::{
    AgentService, IndexRequest, IndexService, InitializeWorkspace, LocalIndexService,
    LocalRepositoryService, LocalWorkspaceService, MemoryService, NewTask, RegisterRepository,
    RepositoryService, WorkspaceService,
};
use barnhouse_database::SqliteStoreProvider;
use barnhouse_domain::memory::{
    Actor, ActorKind, MemoryCategory, MemoryDraft, MemoryScope, MemoryStatus, MemoryType,
};
use barnhouse_repositories::GitCli;
use barnhouse_shared::CancelToken;
use barnhouse_workspace::WorkspaceLayout;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::Services;
use crate::dashboard::{App, Mode};
use crate::shell::{Outcome, execute, run_batch};
use crate::views;

type S = Services<SqliteStoreProvider, GitCli>;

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
    services: S,
}

fn repo(root: &Path, layout: &WorkspaceLayout, name: &str, files: &[(&str, &str)]) {
    let dir = root.join(name);
    for (path, content) in files {
        let p = dir.join(path);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }
    git(&dir, &["init", "-q"]);
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "init"]);
    LocalRepositoryService::new(SqliteStoreProvider, GitCli::new())
        .register(
            layout,
            RegisterRepository {
                path: dir,
                ..Default::default()
            },
        )
        .unwrap();
}

fn fixture() -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let root: PathBuf = fs::canonicalize(tmp.path()).unwrap().join("ws");
    fs::create_dir_all(&root).unwrap();
    LocalWorkspaceService::new(SqliteStoreProvider)
        .initialize(InitializeWorkspace {
            root: root.clone(),
            id: Some("ws".into()),
            name: None,
        })
        .unwrap();
    let layout = WorkspaceLayout::open_existing(&root).unwrap();
    repo(
        &root,
        &layout,
        "shared",
        &[
            ("package.json", r#"{ "name": "@acme/shared" }"#),
            ("src/index.ts", "export interface User { id: string }\n"),
        ],
    );
    repo(
        &root,
        &layout,
        "api",
        &[(
            "src/routes.ts",
            "import { User } from '@acme/shared';\napp.get('/api/users/:id', (req, res) => res.json({}));\n",
        )],
    );
    repo(
        &root,
        &layout,
        "web",
        &[(
            "src/client.ts",
            "export async function loadUser(id: string) {\n  return fetch(`/api/users/${id}`);\n}\n",
        )],
    );
    LocalIndexService::new(SqliteStoreProvider, GitCli::new())
        .index(
            &layout,
            &IndexRequest::default(),
            &CancelToken::new(),
            &|_, _| {},
        )
        .unwrap();
    let services = Services::new(layout, SqliteStoreProvider, GitCli::new());
    let agent = Actor {
        kind: ActorKind::Agent,
        id: "claude-code".into(),
        session: None,
    };
    services
        .memory
        .propose(
            &services.layout,
            &agent,
            MemoryDraft {
                scope: MemoryScope::Workspace,
                memory_type: MemoryType::RepositoryConvention,
                category: MemoryCategory::Learned,
                title: "Web calls the API through fetch".into(),
                content: "Use relative /api paths.".into(),
                confidence: None,
                sources: vec![],
                supersedes: None,
            },
        )
        .unwrap();
    services
        .agent
        .create_task(
            &services.layout,
            &Actor::human("lead"),
            NewTask {
                title: "Paginate users".into(),
                description: None,
                repositories: vec!["api".into()],
                start: true,
            },
        )
        .unwrap();
    Fx {
        _tmp: tmp,
        services,
    }
}

fn text(o: Outcome) -> String {
    match o {
        Outcome::Lines(l) => views::to_plain(&l),
        other => panic!("not lines: {other:?}"),
    }
}

#[test]
fn shell_commands() {
    let f = fixture();
    let s = &f.services;
    assert!(text(execute(s, "/help")).contains("/map"));
    assert!(text(execute(s, "loadUser")).contains("web:src/client.ts"));
    let map = text(execute(s, "/map"));
    assert!(
        map.contains("web → api") && map.contains("GET /api/users/{}"),
        "{map}"
    );
    assert!(map.contains("api → shared"), "{map}");
    let link = text(execute(s, "/link web api"));
    assert!(
        link.contains("web:src/client.ts:2") && link.contains("api:src/routes.ts:2"),
        "{link}"
    );
    assert!(text(execute(s, "/link api web")).contains("no links"));
    assert!(text(execute(s, "/overview")).contains("1 awaiting approval"));
    assert!(text(execute(s, "/tasks")).contains("* "));
    assert!(text(execute(s, "/recover")).contains("Barnhouse task: Paginate users"));
    assert!(text(execute(s, "/trace web:src/client.ts")).contains("backend native"));
    assert!(text(execute(s, "/context load user from the api")).contains("Context:"));
    assert!(text(execute(s, "/reject abc")).contains("usage: /reject"));
    assert!(text(execute(s, "/nope")).contains("unknown command"));
    assert!(matches!(execute(s, "/quit"), Outcome::Quit));
    assert!(matches!(execute(s, "/ui"), Outcome::OpenDashboard));

    let pending = text(execute(s, "/memories pending"));
    assert!(pending.contains("Web calls the API"), "{pending}");
    let id = pending.split_whitespace().next().unwrap().to_owned();
    assert!(text(execute(s, &format!("/memory {id}"))).contains("agent:claude-code"));
    assert!(text(execute(s, &format!("/approve {id} reviewed"))).contains("approved"));
    assert!(text(execute(s, "/memories")).contains("Web calls the API"));
}

#[test]
fn batch_mode_prints_results_without_a_prompt() {
    let f = fixture();
    let mut out = Vec::new();
    run_batch(
        &f.services,
        "/map\n\n/quit\n/tasks\n".as_bytes(),
        &mut out,
        false,
    )
    .unwrap();
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("web → api"));
    assert!(!out.contains("Paginate users"), "stops at /quit: {out}");
    assert!(!out.contains('\x1b'));
}

#[test]
fn ansi_rendering() {
    let lines = vec![views::title("Hi"), ratatui::text::Line::from("plain")];
    assert_eq!(views::to_plain(&lines), "Hi\nplain");
    assert_eq!(views::to_ansi(&lines), "\x1b[1;36mHi\x1b[0m\nplain");
}

fn key(c: KeyCode) -> KeyEvent {
    KeyEvent::new(c, KeyModifiers::NONE)
}

fn screen(app: &mut App<'_, SqliteStoreProvider, GitCli>) -> String {
    let mut terminal = Terminal::new(TestBackend::new(140, 40)).unwrap();
    terminal.draw(|f| app.draw(f)).unwrap();
    let buf = terminal.backend().buffer().clone();
    (0..buf.area.height)
        .map(|y| {
            (0..buf.area.width)
                .map(|x| buf[(x, y)].symbol().to_owned())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn typ(app: &mut App<'_, SqliteStoreProvider, GitCli>, s: &str) {
    for c in s.chars() {
        app.handle_key(key(KeyCode::Char(c)));
    }
}

#[test]
fn dashboard_views_and_actions() {
    let f = fixture();
    let mut app = App::new(&f.services);
    let s = screen(&mut app);
    assert!(
        s.contains("1 Overview") && s.contains("4 Memory (1)"),
        "{s}"
    );
    assert!(
        s.contains("shared") && s.contains("web") && s.contains("native"),
        "{s}"
    );

    app.handle_key(key(KeyCode::Char('2')));
    let s = screen(&mut app);
    assert!(s.contains("api → shared"), "{s}");
    app.handle_key(key(KeyCode::Down));
    let s = screen(&mut app);
    assert!(s.contains("web:src/client.ts:2"), "{s}");

    // Explore: search, then trace the selected result.
    app.handle_key(key(KeyCode::Char('3')));
    app.handle_key(key(KeyCode::Char('/')));
    typ(&mut app, "loadUser");
    assert!(screen(&mut app).contains("search: loadUser"));
    app.handle_key(key(KeyCode::Enter));
    assert!(screen(&mut app).contains("web:src/client.ts"));
    app.handle_key(key(KeyCode::Enter));
    assert!(screen(&mut app).contains("backend native"));

    // Memory: approve needs an explicit y.
    app.handle_key(key(KeyCode::Char('4')));
    assert!(screen(&mut app).contains("agent:claude-code"));
    app.handle_key(key(KeyCode::Char('a')));
    assert!(matches!(app.mode, Mode::ConfirmApprove(_)));
    app.handle_key(key(KeyCode::Char('n')));
    assert_eq!(app.snapshot.proposed.as_ref().unwrap().items.len(), 1);
    app.handle_key(key(KeyCode::Char('a')));
    app.handle_key(key(KeyCode::Char('y')));
    assert!(app.snapshot.proposed.as_ref().unwrap().items.is_empty());
    let approved = f
        .services
        .memories(vec![MemoryStatus::Approved], 10)
        .unwrap();
    assert_eq!(approved.items.len(), 1);
    assert_eq!(
        approved.items[0].decision.as_ref().unwrap().by.id,
        "local-user"
    );

    // Tasks: the focused task's recovery brief.
    app.handle_key(key(KeyCode::Char('5')));
    assert!(screen(&mut app).contains("Barnhouse task: Paginate users"));

    // Context: compile a packet.
    app.handle_key(key(KeyCode::Char('6')));
    app.handle_key(key(KeyCode::Char('/')));
    typ(&mut app, "load user");
    app.handle_key(key(KeyCode::Enter));
    assert!(screen(&mut app).contains("Context: load user"));

    app.handle_key(key(KeyCode::Char('q')));
    assert!(app.quit);
}

fn ingest(s: &S, kind: &str, payload: serde_json::Value) {
    let e: barnhouse_domain::agent::AgentEvent = serde_json::from_value(serde_json::json!({
        "schema_version": 1, "event_type": kind, "session_id": "live-1",
        "client": { "kind": "claude-code" }, "payload": payload,
    }))
    .unwrap();
    s.agent.ingest(&s.layout, e).unwrap();
}

#[test]
fn activity_is_live_and_packets_can_be_opened() {
    use barnhouse_application::{ActivityInput, ActivityService, ContextService};
    use barnhouse_domain::activity::{ActivityKind, ActivitySource};

    let f = fixture();
    let s = &f.services;
    ingest(
        s,
        "SESSION_STARTED",
        serde_json::json!({ "source": "startup" }),
    );
    // An agent compiled a packet over MCP.
    let packet = s
        .context
        .compile(
            &s.layout,
            barnhouse_domain::context::ContextRequest::new("load user from the api"),
            &CancelToken::new(),
        )
        .unwrap();
    let mut call = ActivityInput::new(ActivitySource::Mcp, ActivityKind::ToolCall, "claude-code");
    call.tool = Some("barnhouse_context_compile".into());
    call.summary = Some("load user from the api".into());
    call.result_count = Some(u32::try_from(packet.items.len()).unwrap());
    call.packet_id = Some(packet.id);
    s.activity.record(&s.layout, vec![call]).unwrap();

    let mut app = App::new(s);
    app.handle_key(key(KeyCode::Char('7')));
    let screen1 = screen(&mut app);
    assert!(
        screen1.contains("7 Activity") && screen1.contains("live"),
        "{screen1}"
    );
    assert!(screen1.contains("context_compile"), "{screen1}");
    assert!(
        screen1.contains("given") && screen1.contains("start"),
        "{screen1}"
    );
    // The newest entry is selected: what the agent was given, item by item.
    assert!(screen1.contains("What the agent was given"), "{screen1}");
    assert!(screen1.contains("web:src/client.ts"), "{screen1}");

    // New work shows up on the next tick without a refresh.
    ingest(
        s,
        "FILES_READ",
        serde_json::json!({ "tool": "Read", "paths": ["api:src/routes.ts"] }),
    );
    assert!(app.tick());
    assert!(!app.tick(), "nothing new");
    assert!(screen(&mut app).contains("api:src/routes.ts"));
    app.handle_key(key(KeyCode::Char('p')));
    assert!(app.paused);
    ingest(s, "TOOL_USED", serde_json::json!({ "tool": "Bash" }));
    assert!(!app.tick(), "paused");
    app.handle_key(key(KeyCode::Char('p')));
    assert!(app.tick());

    // Context: recent packets with their contents.
    app.handle_key(key(KeyCode::Char('6')));
    let screen2 = screen(&mut app);
    assert!(screen2.contains("load user from the api"), "{screen2}");
    assert!(screen2.contains("What it contains and why"), "{screen2}");

    // Overview shows the latest activity too.
    app.handle_key(key(KeyCode::Char('1')));
    assert!(screen(&mut app).contains("Recent agent activity"));
}

#[test]
fn shell_shows_activity_and_packets() {
    let f = fixture();
    let s = &f.services;
    ingest(
        s,
        "FILES_READ",
        serde_json::json!({ "tool": "Read", "paths": ["web:src/client.ts"] }),
    );
    let out = text(execute(s, "/activity"));
    assert!(
        out.contains("read") && out.contains("web:src/client.ts"),
        "{out}"
    );
    assert!(text(execute(s, "/activity 0")).contains("usage: /activity"));
    assert!(text(execute(s, "/packets")).contains("no packets yet"));
    text(execute(s, "/context load user"));
    let packets = text(execute(s, "/packets"));
    assert!(packets.contains("load user"), "{packets}");
    let id = packets.split_whitespace().nth(1).unwrap().to_owned();
    let shown = text(execute(s, &format!("/packet {id}")));
    assert!(
        shown.contains("Packet") && shown.contains("items"),
        "{shown}"
    );
}

#[test]
fn graph_view_navigates_neighbourhoods() {
    let f = fixture();
    let mut app = App::new(&f.services);
    // Without a centre: how to start, and the repository graph.
    app.handle_key(key(KeyCode::Char('8')));
    let s = screen(&mut app);
    assert!(s.contains("8 Graph") && s.contains("press g"), "{s}");
    assert!(s.contains("api → shared"), "{s}");

    app.open_graph("api:src/routes.ts");
    let s = screen(&mut app);
    assert!(s.contains("Neighbours of api:src/routes.ts"), "{s}");
    assert!(s.contains("→ package:@acme/shared"), "{s}");

    // From Explore, `g` centres the graph on the selected result.
    app.handle_key(key(KeyCode::Char('3')));
    app.handle_key(key(KeyCode::Char('/')));
    typ(&mut app, "loadUser");
    app.handle_key(key(KeyCode::Enter));
    app.handle_key(key(KeyCode::Char('g')));
    assert_eq!(app.tab, 7);
    let s = screen(&mut app);
    assert!(
        s.contains("Neighbours of web:src/client.ts#loadUser"),
        "{s}"
    );

    // Back to the previous centre.
    app.handle_key(key(KeyCode::Backspace));
    let s = screen(&mut app);
    assert!(s.contains("Neighbours of api:src/routes.ts"), "{s}");
    app.handle_key(key(KeyCode::Backspace));
    assert!(screen(&mut app).contains("Neighbours of api:src/routes.ts"));
}
