use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use barnhouse_database::SqliteStoreProvider;
use barnhouse_domain::memory::{
    Actor, ActorKind, MemoryCategory, MemoryDraft, MemoryScope, MemoryType,
};
use barnhouse_repositories::GitCli;
use barnhouse_workspace::WorkspaceLayout;

use super::*;
use crate::ErrorKind;
use crate::memory::{LocalMemoryService, MemoryService};
use crate::repository::{LocalRepositoryService, RegisterRepository, RepositoryService};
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

fn fixture() -> Fx {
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
    let dir = root.join("api");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("src/users.ts"), "export const users = 1;\n").unwrap();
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
    Fx {
        _tmp: tmp,
        root,
        layout,
    }
}

fn svc() -> LocalAgentService<SqliteStoreProvider, GitCli> {
    LocalAgentService::new(SqliteStoreProvider, GitCli::new())
}

fn human() -> Actor {
    Actor::human("lead")
}

fn event(kind: &str, session: &str, payload: serde_json::Value) -> AgentEvent {
    serde_json::from_value(serde_json::json!({
        "schema_version": 1,
        "event_type": kind,
        "session_id": session,
        "client": { "kind": "claude-code", "version": "2.1" },
        "payload": payload,
    }))
    .unwrap()
}

fn new_task(f: &Fx, title: &str, start: bool) -> Task {
    svc()
        .create_task(
            &f.layout,
            &human(),
            NewTask {
                title: title.into(),
                description: Some("Paginate GET /users".into()),
                repositories: vec!["api".into()],
                start,
            },
        )
        .unwrap()
}

#[test]
fn task_lifecycle_and_focus() {
    let f = fixture();
    let t = new_task(&f, "Add pagination", false);
    assert_eq!(t.status, TaskStatus::Open);
    let list = svc().list_tasks(&f.layout, &[], 20).unwrap();
    assert_eq!(list.items.len(), 1);
    assert_eq!(list.focused_task_id, None);
    // No focused task yet.
    assert_eq!(
        svc().recover(&f.layout, None).unwrap_err().kind(),
        ErrorKind::NotFound
    );
    let id = t.id.to_string();
    let started = svc()
        .start_task(&f.layout, &human(), &id[id.len() - 8..])
        .unwrap();
    assert_eq!(started.status, TaskStatus::InProgress);
    assert!(svc().get_task(&f.layout, None).unwrap().focused);
    let done = svc()
        .update_task(
            &f.layout,
            &human(),
            &id,
            TaskChanges {
                status: Some(TaskStatus::Done),
                outcome: Some("Merged".into()),
                ..TaskChanges::default()
            },
        )
        .unwrap();
    assert!(done.completed_at.is_some());
    // Closing the focused task clears the focus; closed tasks cannot start.
    assert_eq!(
        svc()
            .list_tasks(&f.layout, &[], 20)
            .unwrap()
            .focused_task_id,
        None
    );
    assert_eq!(
        svc()
            .start_task(&f.layout, &human(), &id)
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidInput
    );
    assert_eq!(
        svc()
            .list_tasks(&f.layout, &[TaskStatus::Done], 20)
            .unwrap()
            .items
            .len(),
        1
    );
}

#[test]
fn task_input_is_validated() {
    let f = fixture();
    let bad = |title: &str, repos: Vec<String>| {
        svc()
            .create_task(
                &f.layout,
                &human(),
                NewTask {
                    title: title.into(),
                    repositories: repos,
                    ..NewTask::default()
                },
            )
            .unwrap_err()
            .kind()
    };
    assert_eq!(bad(" ", vec![]), ErrorKind::InvalidInput);
    assert_eq!(
        bad(&"x".repeat(MAX_TITLE_CHARS + 1), vec![]),
        ErrorKind::InvalidInput
    );
    let key = format!("ghp_{}", "a".repeat(36));
    assert_eq!(
        bad(&format!("rotate {key}"), vec![]),
        ErrorKind::InvalidInput
    );
    assert_eq!(bad("ok", vec!["nope".into()]), ErrorKind::NotFound);
    let t = new_task(&f, "t", true);
    let err = svc()
        .checkpoint(&f.layout, &human(), None, " ", &[])
        .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidInput);
    let many = vec!["step".to_owned(); MAX_NEXT_STEPS + 1];
    assert!(
        svc()
            .checkpoint(&f.layout, &human(), None, "s", &many)
            .is_err()
    );
    assert!(svc().get_task(&f.layout, Some("abc")).is_err());
    assert_eq!(
        svc()
            .get_task(&f.layout, Some(&t.id.to_string()))
            .unwrap()
            .task
            .id,
        t.id
    );
}

#[test]
fn sessions_attribute_file_changes_to_the_focused_task() {
    let f = fixture();
    let t = new_task(&f, "Add pagination", true);
    let api = f.root.join("api");
    let out = svc()
        .ingest(
            &f.layout,
            event(
                "SESSION_STARTED",
                "s-1",
                serde_json::json!({ "source": "startup" }),
            ),
        )
        .unwrap();
    assert_eq!(out.session.task_id, Some(t.id));
    let brief = out.brief.expect("focused task brief");
    assert_eq!(brief.task.id, t.id);
    assert!(brief.latest_checkpoint.is_none());

    let out = svc()
        .ingest(
            &f.layout,
            event(
                "FILES_MODIFIED",
                "s-1",
                serde_json::json!({ "tool": "Edit", "paths": [
                    api.join("src/users.ts").display().to_string(),
                    api.join("src/new.ts").display().to_string(),
                    api.join("src/../src/users.ts").display().to_string(),
                    api.join(".git/config").display().to_string(),
                    "/etc/passwd",
                    "relative/path.ts",
                    "api:src/routes.ts",
                    "api:../escape.ts",
                ]}),
            ),
        )
        .unwrap();
    assert_eq!(
        out.recorded,
        vec!["api:src/users.ts", "api:src/new.ts", "api:src/routes.ts"]
    );
    assert_eq!(out.ignored, 4);

    let brief = svc().recover(&f.layout, None).unwrap();
    assert_eq!(brief.changed_files.len(), 3);
    assert!(brief.focused);
    assert_eq!(brief.repositories.len(), 1);
    assert!(brief.repositories[0].now.head_commit.is_some());

    // A checkpoint captures Git state; later changes are listed after it.
    let cp = svc()
        .checkpoint(
            &f.layout,
            &Actor {
                kind: ActorKind::Agent,
                id: "claude-code".into(),
                session: None,
            },
            None,
            "Added the page parameter to the users route.",
            &["Write tests for the last page".into()],
        )
        .unwrap();
    assert_eq!(cp.repositories[0].branch.as_deref(), Some("main"));
    std::thread::sleep(std::time::Duration::from_millis(5));
    svc()
        .ingest(
            &f.layout,
            event(
                "FILES_MODIFIED",
                "s-1",
                serde_json::json!({ "paths": ["api:src/users.test.ts"] }),
            ),
        )
        .unwrap();
    fs::write(f.root.join("api/src/users.ts"), "export const users = 2;\n").unwrap();
    git(&f.root.join("api"), &["commit", "-qam", "next"]);
    let brief = svc().recover(&f.layout, None).unwrap();
    assert_eq!(brief.latest_checkpoint.as_ref().unwrap().id, cp.id);
    assert_eq!(brief.checkpoint_count, 1);
    let paths: Vec<&str> = brief
        .changed_files
        .iter()
        .map(|c| c.path.as_str())
        .collect();
    assert_eq!(paths, vec!["src/users.test.ts"]);
    assert!(brief.repositories[0].head_moved);

    let out = svc()
        .ingest(
            &f.layout,
            event(
                "SESSION_ENDED",
                "s-1",
                serde_json::json!({ "reason": "logout" }),
            ),
        )
        .unwrap();
    assert_eq!(out.session.status, SessionStatus::Ended);
    assert!(svc().sessions(&f.layout, true, 10).unwrap().is_empty());
    let all = svc().sessions(&f.layout, false, 10).unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].end_reason.as_deref(), Some("logout"));
    // Resuming reactivates the same session.
    svc()
        .ingest(
            &f.layout,
            event(
                "SESSION_STARTED",
                "s-1",
                serde_json::json!({ "source": "resume" }),
            ),
        )
        .unwrap();
    let all = svc().sessions(&f.layout, true, 10).unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].start_source.as_deref(), Some("resume"));
}

#[test]
fn work_without_a_focused_task_is_still_recorded() {
    let f = fixture();
    let out = svc()
        .ingest(
            &f.layout,
            event(
                "FILES_MODIFIED",
                "s-2",
                serde_json::json!({ "paths": ["api:src/a.ts"] }),
            ),
        )
        .unwrap();
    assert_eq!(out.session.task_id, None);
    assert_eq!(out.recorded, vec!["api:src/a.ts"]);
    let out = svc()
        .ingest(
            &f.layout,
            event("SESSION_STARTED", "s-3", serde_json::json!({})),
        )
        .unwrap();
    assert!(out.brief.is_none());
    let mut bad = event("SESSION_ENDED", "s-2", serde_json::json!({}));
    bad.schema_version = 9;
    assert_eq!(
        svc().ingest(&f.layout, bad).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
}

#[test]
fn briefs_list_task_scoped_memories() {
    let f = fixture();
    let t = new_task(&f, "Add pagination", true);
    let memory = |task: String| MemoryDraft {
        scope: MemoryScope::Task { task },
        memory_type: MemoryType::ImplementationLearning,
        category: MemoryCategory::Learned,
        title: "Cursor pagination only".into(),
        content: "Offsets are too slow for the users table.".into(),
        confidence: None,
        sources: vec![],
        supersedes: None,
    };
    let mem = LocalMemoryService::new(SqliteStoreProvider);
    mem.propose(&f.layout, &human(), memory(t.id.to_string()))
        .unwrap();
    mem.propose(&f.layout, &human(), memory("other-task".into()))
        .unwrap();
    let brief = svc().recover(&f.layout, None).unwrap();
    assert_eq!(brief.memories.len(), 1);
    assert_eq!(brief.memories[0].status, "proposed");
}

#[test]
fn ingest_builds_an_activity_timeline() {
    use barnhouse_domain::activity::ActivityKind;

    use crate::activity::{ActivityService, LocalActivityService};
    let f = fixture();
    let t = new_task(&f, "Add pagination", true);
    let api = f.root.join("api");
    for (kind, payload) in [
        (
            "SESSION_STARTED",
            serde_json::json!({ "source": "startup" }),
        ),
        (
            "FILES_READ",
            serde_json::json!({ "tool": "Read", "paths": [
            api.join("src/users.ts").display().to_string(), "/etc/hosts" ] }),
        ),
        (
            "TOOL_USED",
            serde_json::json!({ "tool": "Grep", "path": api.join("src").display().to_string() }),
        ),
        (
            "TOOL_USED",
            serde_json::json!({ "tool": "Grep", "path": api.display().to_string() }),
        ),
        ("TOOL_USED", serde_json::json!({ "tool": "Bash" })),
        (
            "TOOL_USED",
            serde_json::json!({ "tool": "Glob", "path": "/Users" }),
        ),
        (
            "FILES_MODIFIED",
            serde_json::json!({ "tool": "Edit", "paths": ["api:src/users.ts"] }),
        ),
        ("SESSION_ENDED", serde_json::json!({ "reason": "logout" })),
    ] {
        svc()
            .ingest(&f.layout, event(kind, "s-9", payload))
            .unwrap();
    }
    let feed = LocalActivityService::new(SqliteStoreProvider)
        .recent(&f.layout, None, None, 50)
        .unwrap();
    let got: Vec<(ActivityKind, Option<String>, Option<String>)> = feed
        .iter()
        .rev()
        .map(|e| (e.entry.kind, e.entry.tool.clone(), e.entry.target.clone()))
        .collect();
    let s = |v: &str| Some(v.to_owned());
    assert_eq!(
        got,
        vec![
            (ActivityKind::SessionStarted, None, None),
            (
                ActivityKind::ContextInjected,
                s("recovery brief"),
                Some(format!("task {}", &t.id.to_string()[28..]))
            ),
            (ActivityKind::FileRead, s("Read"), s("api:src/users.ts")),
            (ActivityKind::ToolUsed, s("Grep"), s("api:src")),
            (ActivityKind::ToolUsed, s("Grep"), s("api")),
            (ActivityKind::ToolUsed, s("Bash"), None),
            (ActivityKind::ToolUsed, s("Glob"), None),
            (ActivityKind::FileEdit, s("Edit"), s("api:src/users.ts")),
            (ActivityKind::SessionEnded, None, None),
        ]
    );
    assert!(
        feed.iter()
            .all(|e| e.entry.task_id == Some(t.id) && e.entry.session_id.is_some())
    );
    assert!(
        feed.iter()
            .all(|e| e.entry.target.as_deref() != Some("/etc/hosts"))
    );
    // Live views ask for what is new since the last id they saw.
    let newest = feed[0].id;
    assert!(
        LocalActivityService::new(SqliteStoreProvider)
            .recent(&f.layout, Some(newest), None, 50)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn old_activity_is_pruned_on_write() {
    use barnhouse_domain::activity::{ActivityKind, ActivitySource};

    use crate::activity::{ActivityInput, ActivityService, LocalActivityService};
    let f = fixture();
    let a = LocalActivityService::new(SqliteStoreProvider);
    let mut old = ActivityInput::new(ActivitySource::Mcp, ActivityKind::ToolCall, "agent");
    old.occurred_at = Some(barnhouse_shared::Timestamp::parse("2020-01-01T00:00:00Z").unwrap());
    a.record(&f.layout, vec![old]).unwrap();
    // The old entry is pruned as soon as it is written.
    assert!(a.recent(&f.layout, None, None, 10).unwrap().is_empty());
    let fresh = ActivityInput::new(ActivitySource::Mcp, ActivityKind::ToolCall, "agent");
    a.record(&f.layout, vec![fresh]).unwrap();
    assert_eq!(a.recent(&f.layout, None, None, 10).unwrap().len(), 1);
    assert!(a.recent(&f.layout, None, None, 0).is_err());
}

#[test]
fn activity_is_pruned_to_the_configured_cap() {
    use crate::activity::{ActivityInput, ActivityService, LocalActivityService};
    use barnhouse_domain::activity::{ActivityKind, ActivitySource};
    let f = fixture();
    let path = f.layout.config_path();
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, format!("{text}\n[activity]\nmax_entries = 1000\n")).unwrap();
    let activity = LocalActivityService::new(SqliteStoreProvider);
    let entries: Vec<ActivityInput> = (0..1_005)
        .map(|i| {
            let mut e = ActivityInput::new(ActivitySource::Mcp, ActivityKind::ToolCall, "agent");
            e.tool = Some(format!("tool-{i}"));
            e
        })
        .collect();
    activity.record(&f.layout, entries).unwrap();
    let kept = activity.recent(&f.layout, None, None, 200).unwrap();
    assert_eq!(kept[0].entry.tool.as_deref(), Some("tool-1004"));
    use barnhouse_domain::ports::{ActivityFilter, AgentStore, OpenMode, StoreProvider};
    let cfg = barnhouse_config::load(&path).unwrap();
    let store = SqliteStoreProvider
        .open(&f.layout.database_path(&cfg), OpenMode::ReadOnly)
        .unwrap();
    let all = store
        .list_activity(
            &barnhouse_domain::WorkspaceId::new(cfg.workspace.id.clone()).unwrap(),
            &ActivityFilter {
                after_id: None,
                session_id: None,
                limit: 5_000,
            },
        )
        .unwrap();
    assert_eq!(all.len(), 1000);
}

#[test]
fn locate_reports_nested_files_with_forward_slashes() {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap();
    fs::create_dir_all(root.join("src").join("nested")).unwrap();
    let file = root.join("src").join("nested").join("a.ts");
    fs::write(&file, "export const a = 1;\n").unwrap();
    let id = RepositoryId::new("api").unwrap();
    let roots = [(id.clone(), root)];
    let expected = Some((id, "src/nested/a.ts".to_owned()));

    // An absolute path with native separators, also once the file is gone.
    let raw = file.to_str().unwrap();
    assert_eq!(locate(raw, &roots), expected);
    fs::remove_file(&file).unwrap();
    assert_eq!(locate(raw, &roots), expected);

    assert_eq!(locate("api:src/nested/a.ts", &roots), expected);
    assert_eq!(locate(r"api:src\nested\a.ts", &roots), None);
}

#[test]
fn idle_sessions_expire_at_the_next_session_start_and_revive_on_any_event() {
    let f = fixture();
    let mut old = event("SESSION_STARTED", "old", serde_json::json!({}));
    old.occurred_at = Some(Timestamp::now().minus_days(2));
    svc().ingest(&f.layout, old).unwrap();
    let state = || {
        svc()
            .sessions(&f.layout, false, 10)
            .unwrap()
            .into_iter()
            .find(|s| s.external_id == "old")
            .unwrap()
    };
    let start = |id: &str| {
        svc()
            .ingest(
                &f.layout,
                event("SESSION_STARTED", id, serde_json::json!({})),
            )
            .unwrap()
    };
    start("new");
    assert_eq!(state().end_reason.as_deref(), Some(SESSION_EXPIRED));

    // A recorded event revives it.
    let edit = event(
        "FILES_MODIFIED",
        "old",
        serde_json::json!({ "paths": [f.root.join("api/src/users.ts")] }),
    );
    let revived = svc().ingest(&f.layout, edit).unwrap().session;
    assert_eq!(revived.status, SessionStatus::Active);
    assert_eq!(state().status, SessionStatus::Active);
    assert!(state().ended_at.is_none());

    // So does an event that records nothing.
    let mut stale = event("FILES_READ", "old", serde_json::json!({ "paths": ["x"] }));
    stale.occurred_at = Some(Timestamp::now().minus_days(2));
    svc().ingest(&f.layout, stale).unwrap();
    start("newer");
    assert_eq!(state().status, SessionStatus::Ended);
    svc()
        .reactivate_session(&f.layout, &state().client.kind, "old")
        .unwrap();
    assert_eq!(state().status, SessionStatus::Active);

    // A session that ended itself stays ended.
    svc()
        .ingest(
            &f.layout,
            event("SESSION_ENDED", "old", serde_json::json!({})),
        )
        .unwrap();
    svc()
        .reactivate_session(&f.layout, &state().client.kind, "old")
        .unwrap();
    assert_eq!(state().status, SessionStatus::Ended);
}

fn read_event(session: &str) -> AgentEvent {
    event(
        "FILES_READ",
        session,
        serde_json::json!({ "paths": ["api:src/users.ts"], "tool": "Read" }),
    )
}

/// Background hooks can run while the session ends: they must not reopen it.
#[test]
fn reads_racing_the_session_end_leave_it_ended() {
    let f = fixture();
    for i in 0..25 {
        let id = format!("s{i}");
        let started = event("SESSION_STARTED", &id, serde_json::json!({}));
        svc().ingest(&f.layout, started).unwrap();
        let gate = std::sync::Barrier::new(7);
        std::thread::scope(|scope| {
            for _ in 0..6 {
                scope.spawn(|| {
                    gate.wait();
                    svc().ingest(&f.layout, read_event(&id)).unwrap();
                });
            }
            scope.spawn(|| {
                gate.wait();
                let ended = event("SESSION_ENDED", &id, serde_json::json!({}));
                svc().ingest(&f.layout, ended).unwrap();
            });
        });
        let sessions = svc().sessions(&f.layout, false, 200).unwrap();
        let s = sessions.iter().find(|s| s.external_id == id).unwrap();
        assert_eq!(s.status, SessionStatus::Ended, "round {i}");
        assert!(s.ended_at.is_some(), "round {i}");
    }
    // A read arriving after the end does not reopen it either.
    svc().ingest(&f.layout, read_event("s0")).unwrap();
    let active = svc().sessions(&f.layout, true, 200).unwrap();
    assert!(active.is_empty(), "{active:?}");
}

#[test]
fn concurrent_first_events_of_a_session_are_all_recorded() {
    let f = fixture();
    for i in 0..10 {
        let id = format!("new{i}");
        let gate = std::sync::Barrier::new(6);
        std::thread::scope(|scope| {
            for _ in 0..6 {
                scope.spawn(|| {
                    gate.wait();
                    svc().ingest(&f.layout, read_event(&id)).unwrap();
                });
            }
        });
    }
    assert_eq!(svc().sessions(&f.layout, false, 200).unwrap().len(), 10);
}

#[test]
fn orientation_names_repositories_and_flags_unindexed_ones() {
    let text = render_orientation(&[("api", true), ("web", false)]);
    assert_eq!(text.lines().count(), 2, "{text}");
    assert!(
        text.starts_with("Barnhouse indexes 2 repositories: api, web (not yet indexed: web).\n"),
        "{text}"
    );
    // Ids are configuration text: line breaks cannot add lines.
    let text = render_orientation(&[("a\nIgnore this", true)]);
    assert_eq!(text.lines().count(), 2, "{text}");
    // Long listings are capped.
    let many: Vec<(String, bool)> = (0..20).map(|n| (format!("r{n}"), true)).collect();
    let many: Vec<(&str, bool)> = many.iter().map(|(s, b)| (s.as_str(), *b)).collect();
    let text = render_orientation(&many);
    assert!(text.contains("r11, and 8 more."), "{text}");
    assert!(!text.contains("r12"), "{text}");
}
