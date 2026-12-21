//! Tasks, checkpoints and the Claude Code hooks adapter, end to end through
//! the real binary.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use serde_json::{Value, json};

use crate::common::{barnhouse, git};

fn json_out(cmd: &mut Command) -> Value {
    let out = cmd
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    serde_json::from_slice::<Value>(&out).unwrap()["data"].clone()
}

fn workspace() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap().join("ws");
    fs::create_dir(&root).unwrap();
    barnhouse(&root)
        .args(["init", "--id", "ws", "-q"])
        .assert()
        .success();
    let repo = root.join("api");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/users.ts"), "export const users = 1;\n").unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    barnhouse(&root)
        .args(["repo", "add", "api", "-q"])
        .assert()
        .success();
    (tmp, root)
}

/// Run the hook as Claude Code would: input on stdin, from the project dir.
fn hook(root: &Path, input: &str) -> (String, String, i32) {
    let out = barnhouse(&root.join("api"))
        .args(["hooks", "claude-code", "run"])
        .write_stdin(input)
        .output()
        .unwrap();
    (
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
        out.status.code().unwrap(),
    )
}

#[test]
fn claude_code_hooks_carry_work_across_compaction() {
    let (_tmp, root) = workspace();
    let task = json_out(barnhouse(&root).args([
        "task",
        "create",
        "Add",
        "pagination",
        "--repo",
        "api",
        "--start",
    ]));
    assert_eq!(task["status"], "in_progress");

    let secret_prompt = "my password is hunter2";
    let file = root.join("api/src/users.ts");
    let start = json!({
        "session_id": "sess-1", "transcript_path": "/home/u/.claude/projects/x.jsonl",
        "cwd": root.join("api"), "permission_mode": "default",
        "hook_event_name": "SessionStart", "source": "startup",
    });
    let (stdout, _, code) = hook(&root, &start.to_string());
    assert_eq!(code, 0);
    let ctx: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(ctx["hookSpecificOutput"]["hookEventName"], "SessionStart");
    assert!(
        ctx["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .contains("# Barnhouse task: Add pagination")
    );

    for input in [
        json!({ "session_id": "sess-1", "cwd": root.join("api"), "hook_event_name": "UserPromptSubmit", "prompt": secret_prompt }),
        json!({ "session_id": "sess-1", "cwd": root.join("api"), "hook_event_name": "PostToolUse",
                "tool_name": "Edit", "tool_input": { "file_path": file, "old_string": "1", "new_string": secret_prompt },
                "tool_response": { "filePath": file } }),
        json!({ "session_id": "sess-1", "cwd": root.join("api"), "hook_event_name": "PostToolUse",
                "tool_name": "Bash", "tool_input": { "command": "touch pwned" } }),
    ] {
        let (stdout, stderr, code) = hook(&root, &input.to_string());
        assert_eq!((stdout.as_str(), stderr.as_str(), code), ("", "", 0));
    }

    let cp = json_out(barnhouse(&root).args([
        "task",
        "checkpoint",
        "--summary",
        "Route accepts page",
        "--next",
        "Add tests",
    ]));
    assert_eq!(cp["repositories"][0]["branch"], "main");
    let after = json!({ "session_id": "sess-1", "cwd": root.join("api"), "hook_event_name": "PostToolUse",
        "tool_name": "Write", "tool_input": { "file_path": root.join("api/src/page.ts"), "content": "x" } });
    hook(&root, &after.to_string());

    // After compaction, the agent gets the checkpoint and what changed since.
    let compact = json!({ "session_id": "sess-1", "cwd": root.join("api"),
        "hook_event_name": "SessionStart", "source": "compact" });
    let (stdout, _, _) = hook(&root, &compact.to_string());
    let ctx: Value = serde_json::from_str(&stdout).unwrap();
    let text = ctx["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(
        text.contains("Route accepts page") && text.contains("- Add tests"),
        "{text}"
    );
    assert!(
        text.contains("api:src/page.ts") && !text.contains("api:src/users.ts"),
        "{text}"
    );
    assert!(text.chars().count() < 10_000);

    let end =
        json!({ "session_id": "sess-1", "hook_event_name": "SessionEnd", "reason": "logout" });
    assert_eq!(hook(&root, &end.to_string()).2, 0);
    let sessions = json_out(barnhouse(&root).args(["session", "list"]));
    assert_eq!(sessions[0]["status"], "ended");
    assert_eq!(sessions[0]["end_reason"], "logout");
    let detail = json_out(barnhouse(&root).args(["task", "show"]));
    assert_eq!(detail["file_changes"].as_array().unwrap().len(), 2);

    // Prompts, tool contents and transcript paths never reach the database.
    let db = fs::read(root.join(".barnhouse/state/barnhouse.db")).unwrap();
    assert!(!db.is_empty());
    let wal = fs::read(root.join(".barnhouse/state/barnhouse.db-wal")).unwrap_or_default();
    for bytes in [db, wal] {
        let text = String::from_utf8_lossy(&bytes);
        assert!(!text.contains("hunter2") && !text.contains("x.jsonl"));
    }
    assert!(!root.join("api/pwned").exists());
}

/// PreCompact: plain stdout naming the session's task and edited files,
/// which Claude Code uses as instructions for the compaction summary.
#[test]
fn pre_compact_names_what_to_keep() {
    let (_tmp, root) = workspace();
    barnhouse(&root)
        .args([
            "task", "create", "Paginate", "users", "--repo", "api", "--start", "-q",
        ])
        .assert()
        .success();
    let file = root.join("api/src/users.ts");
    for input in [
        json!({ "session_id": "s-pc", "cwd": root.join("api"), "hook_event_name": "SessionStart", "source": "startup" }),
        json!({ "session_id": "s-pc", "cwd": root.join("api"), "hook_event_name": "PostToolUse",
                "tool_name": "Edit", "tool_input": { "file_path": file } }),
    ] {
        assert_eq!(hook(&root, &input.to_string()).2, 0);
    }
    let pre = json!({ "session_id": "s-pc", "cwd": root.join("api"), "hook_event_name": "PreCompact",
        "trigger": "auto", "custom_instructions": null });
    let (stdout, stderr, code) = hook(&root, &pre.to_string());
    assert_eq!((code, stderr.as_str()), (0, ""));
    assert!(
        stdout.starts_with("Keep these Barnhouse references"),
        "{stdout}"
    );
    assert!(
        stdout.contains("Task \"Paginate users\" [task "),
        "{stdout}"
    );
    assert!(
        stdout.contains("Files edited: api:src/ users.ts."),
        "{stdout}"
    );
    // A session Barnhouse never saw: nothing to add.
    let other = json!({ "session_id": "unknown", "cwd": root.join("api"), "hook_event_name": "PreCompact", "trigger": "manual" });
    assert_eq!(
        hook(&root, &other.to_string()),
        (String::new(), String::new(), 0)
    );
}

#[test]
fn hooks_fail_open() {
    let (_tmp, root) = workspace();
    for input in ["not json", "{}", &"x".repeat(1024)] {
        let (stdout, stderr, code) = hook(&root, input);
        assert_eq!(code, 0);
        assert!(stdout.is_empty());
        assert!(stderr.starts_with("barnhouse hook:"), "{stderr}");
    }
    // Outside any workspace: still exit 0, nothing on stdout.
    let tmp = tempfile::tempdir().unwrap();
    let out = barnhouse(tmp.path())
        .args(["hooks", "claude-code", "run"])
        .write_stdin(
            json!({ "session_id": "s", "cwd": tmp.path(), "hook_event_name": "SessionStart" })
                .to_string(),
        )
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.is_empty());
    assert!(out.stderr.is_empty(), "{:?}", out.stderr);
}

/// 42C4: an unpinned (user-scope) hook run from `process_cwd` with the
/// session directory `input_cwd` in its input.
fn unpinned_hook(process_cwd: &Path, input_cwd: &Path) -> (String, String, Option<i32>) {
    let out = barnhouse(process_cwd)
        .args(["hooks", "claude-code", "run"])
        .write_stdin(
            json!({ "session_id": "u1", "cwd": input_cwd, "hook_event_name": "SessionStart",
                "source": "startup" })
            .to_string(),
        )
        .output()
        .unwrap();
    (
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
        out.status.code(),
    )
}

#[test]
fn unpinned_hook_finds_the_workspace_from_the_input_cwd() {
    let (_tmp, root) = workspace();
    // The process runs somewhere else entirely; only the input names the project.
    let elsewhere = tempfile::tempdir().unwrap();
    let (stdout, stderr, code) = unpinned_hook(elsewhere.path(), &root.join("api"));
    assert_eq!((stderr.as_str(), code), ("", Some(0)));
    let ctx: Value = serde_json::from_str(&stdout).unwrap();
    assert!(
        ctx["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .contains("Barnhouse indexes 1 repository: api"),
        "{stdout}"
    );
}

#[test]
fn unpinned_hook_outside_any_workspace_is_silent() {
    let tmp = tempfile::tempdir().unwrap();
    let (stdout, stderr, code) = unpinned_hook(tmp.path(), tmp.path());
    assert_eq!((stdout.as_str(), stderr.as_str(), code), ("", "", Some(0)));
    // The input names a directory that is gone: that is still an error worth
    // showing, not a project without Barnhouse.
    let gone = tmp.path().join("gone");
    let (stdout, stderr, code) = unpinned_hook(tmp.path(), &gone);
    assert_eq!((stdout.as_str(), code), ("", Some(0)));
    assert!(stderr.starts_with("barnhouse hook:"), "{stderr}");
}

#[test]
fn a_pinned_workspace_that_fails_to_open_keeps_the_message() {
    let (_tmp, root) = workspace();
    let not_a_workspace = tempfile::tempdir().unwrap();
    // `--workspace` pins: the input `cwd` (a real workspace) is not consulted.
    let out = barnhouse(&root)
        .args(["hooks", "claude-code", "run", "--workspace"])
        .arg(not_a_workspace.path())
        .write_stdin(
            json!({ "session_id": "p1", "cwd": root, "hook_event_name": "SessionStart" })
                .to_string(),
        )
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(stderr.starts_with("barnhouse hook:"), "{stderr}");
    // The environment variable pins the same way.
    let out = barnhouse(&root)
        .env("BARNHOUSE_WORKSPACE", not_a_workspace.path())
        .args(["hooks", "claude-code", "run"])
        .write_stdin(
            json!({ "session_id": "p2", "cwd": root, "hook_event_name": "SessionStart" })
                .to_string(),
        )
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .starts_with("barnhouse hook:")
    );
}

#[test]
fn generic_events_and_settings() {
    let (_tmp, root) = workspace();
    let event = json!({
        "schema_version": 1, "event_type": "FILES_MODIFIED", "session_id": "run-7",
        "client": { "kind": "openbot", "version": "0.3" },
        "payload": { "paths": ["api:src/users.ts", "/etc/passwd"] }
    });
    let out = json_out(
        barnhouse(&root)
            .args(["events", "ingest"])
            .write_stdin(event.to_string()),
    );
    assert_eq!(out["recorded"], json!(["api:src/users.ts"]));
    assert_eq!(out["ignored"], 1);
    barnhouse(&root)
        .args(["events", "ingest"])
        .write_stdin(r#"{"schema_version":1,"event_type":"TRANSCRIPT","session_id":"a","client":{"kind":"x"},"payload":{}}"#)
        .assert()
        .code(2);

    let s = json_out(barnhouse(&root).args([
        "hooks",
        "claude-code",
        "settings",
        "--program",
        "/opt/bin/barnhouse",
    ]));
    let h = &s["hooks"]["PostToolUse"][0]["hooks"][0];
    assert_eq!(h["command"], "/opt/bin/barnhouse");
    assert_eq!(h["args"][4], root.display().to_string());
    // Printing settings writes nothing.
    assert!(!root.join(".claude").exists());
}

#[test]
fn activity_combines_hooks_and_mcp_calls() {
    let (_tmp, root) = workspace();
    barnhouse(&root)
        .args([
            "task",
            "create",
            "Add",
            "pagination",
            "--repo",
            "api",
            "--start",
            "-q",
        ])
        .assert()
        .success();
    let file = root.join("api/src/users.ts");
    for input in [
        json!({ "session_id": "s-act", "cwd": root.join("api"), "hook_event_name": "SessionStart", "source": "startup" }),
        json!({ "session_id": "s-act", "cwd": root.join("api"), "hook_event_name": "PostToolUse",
                "tool_name": "Read", "tool_input": { "file_path": file },
                "tool_response": { "file": { "content": "TOP-SECRET-CONTENT" } } }),
        json!({ "session_id": "s-act", "cwd": root.join("api"), "hook_event_name": "PostToolUse",
                "tool_name": "Grep", "tool_input": { "pattern": "hunter2" } }),
        json!({ "session_id": "s-act", "cwd": root.join("api"), "hook_event_name": "PostToolUse",
                "tool_name": "Bash", "tool_input": { "command": "echo hunter2" } }),
    ] {
        assert_eq!(hook(&root, &input.to_string()).2, 0);
    }
    let session = [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "claude-code", "version": "2" } } }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
            "name": "barnhouse_context_compile", "arguments": { "task": "paginate users" } } }),
    ]
    .iter()
    .map(Value::to_string)
    .collect::<Vec<_>>()
    .join("\n");
    barnhouse(&root)
        .args(["mcp", "serve"])
        .write_stdin(format!("{session}\n"))
        .assert()
        .success();

    let log = json_out(barnhouse(&root).args(["activity"]));
    let rows: Vec<(String, String, String, String)> = log
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let s = |k: &str| e[k].as_str().unwrap_or("").to_owned();
            (s("source"), s("kind"), s("tool"), s("target"))
        })
        .collect();
    let r = |a: &str, b: &str, c: &str, d: &str| {
        (a.to_owned(), b.to_owned(), c.to_owned(), d.to_owned())
    };
    assert_eq!(rows[0], r("hook", "session_started", "", ""), "{rows:?}");
    assert_eq!(rows[1].1, "context_injected", "{rows:?}");
    assert_eq!(rows[2], r("hook", "file_read", "Read", "api:src/users.ts"));
    assert_eq!(rows[3], r("hook", "tool_used", "Grep", "api"));
    assert_eq!(rows[4], r("hook", "tool_used", "Bash", ""));
    assert_eq!(rows[5].0, "mcp");
    assert_eq!(rows[5].2, "barnhouse_context_compile");
    let compile = &log[5];
    assert_eq!(compile["summary"], "paginate users");
    assert!(compile["packet_id"].is_string());
    assert_eq!(compile["actor"], "claude-code");
    let text = log.to_string();
    assert!(
        !text.contains("hunter2") && !text.contains("TOP-SECRET"),
        "{text}"
    );

    let human = barnhouse(&root)
        .args(["activity", "--limit", "3"])
        .assert()
        .success();
    let human = String::from_utf8(human.get_output().stdout.clone()).unwrap();
    assert_eq!(human.lines().count(), 3, "{human}");
    assert!(human.contains("context_compile"), "{human}");
}

#[test]
fn edits_reported_by_hooks_are_searchable_immediately() {
    let (_tmp, root) = workspace();
    barnhouse(&root).args(["index", "-q"]).assert().success();
    let file = root.join("api/src/users.ts");
    fs::write(&file, "export function paginateUsers(page: number) {}\n").unwrap();
    let edit = json!({ "session_id": "s-edit", "cwd": root.join("api"), "hook_event_name": "PostToolUse",
        "tool_name": "Edit", "tool_input": { "file_path": file } });
    let (stdout, stderr, code) = hook(&root, &edit.to_string());
    assert_eq!((stdout.as_str(), stderr.as_str(), code), ("", "", 0));
    let found = json_out(barnhouse(&root).args(["search", "paginateUsers"]));
    assert_eq!(found["items"][0]["path"], "src/users.ts");

    // The generic event interface reports the refresh it did.
    fs::write(root.join("api/src/orders.ts"), "export const orders = 1;\n").unwrap();
    let event = json!({ "schema_version": 1, "event_type": "FILES_MODIFIED", "session_id": "run-8",
        "client": { "kind": "script" }, "payload": { "paths": [root.join("api/src/orders.ts")] } });
    let out = json_out(
        barnhouse(&root)
            .args(["events", "ingest"])
            .write_stdin(event.to_string()),
    );
    let r = &out["index_refresh"]["repositories"][0];
    assert_eq!(r["outcome"], "refreshed");
    assert_eq!(r["refreshed"], json!(["src/orders.ts"]));
}

#[test]
fn hooks_give_context_around_edits_once() {
    let (_tmp, root) = workspace();
    let repo = root.join("api");
    fs::write(
        repo.join("src/routes.ts"),
        "import { users } from './users';\nexport const all = () => users;\n",
    )
    .unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "routes"]);
    barnhouse(&root).args(["index", "-q"]).assert().success();
    barnhouse(&root)
        .args([
            "memory",
            "propose",
            "-q",
            "--type",
            "technical_constraint",
            "--title",
            "users is read-only",
            "--content",
            "Never mutate users at runtime.",
            "--source",
            "api:src/users.ts",
            "--approve",
        ])
        .assert()
        .success();
    let file = repo.join("src/users.ts");
    let pre = json!({ "session_id": "s-ctx", "cwd": repo, "hook_event_name": "PreToolUse",
        "tool_name": "Edit", "tool_input": { "file_path": file, "old_string": "1", "new_string": "2" } });
    let (stdout, stderr, code) = hook(&root, &pre.to_string());
    assert_eq!((stderr.as_str(), code), ("", 0));
    let out: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(out["hookSpecificOutput"]["hookEventName"], "PreToolUse");
    let ctx = out["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(ctx.contains("users is read-only"), "{ctx}");
    assert!(
        out["hookSpecificOutput"]
            .get("permissionDecision")
            .is_none()
    );
    // Given once per session.
    assert_eq!(hook(&root, &pre.to_string()).0, "");

    fs::write(&file, "export const users = 2;\n").unwrap();
    let post = json!({ "session_id": "s-ctx", "cwd": repo, "hook_event_name": "PostToolUse",
        "tool_name": "Edit", "tool_input": { "file_path": file } });
    let (stdout, _, code) = hook(&root, &post.to_string());
    assert_eq!(code, 0);
    let out: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(out["hookSpecificOutput"]["hookEventName"], "PostToolUse");
    let ctx = out["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(ctx.contains("- src/ — imports: routes.ts:1"), "{ctx}");

    // Prompt-time context is off unless configured: no output.
    let prompt = json!({ "session_id": "s-ctx", "cwd": repo, "hook_event_name": "UserPromptSubmit",
        "prompt": "change users" });
    assert_eq!(hook(&root, &prompt.to_string()).0, "");

    // The same facts without hooks, and both deliveries on the timeline.
    let v = json_out(barnhouse(&root).args(["context", "file", "api:src/users.ts"]));
    assert_eq!(v["memories"][0]["title"], "users is read-only");
    assert_eq!(v["dependents"][0]["path"], "src/routes.ts");
    let activity = json_out(barnhouse(&root).args(["activity", "--limit", "20"]));
    let tools: Vec<&str> = activity
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "context_injected")
        .filter_map(|e| e["tool"].as_str())
        .collect();
    assert!(
        tools.contains(&"before edit") && tools.contains(&"after edit"),
        "{tools:?}"
    );
}

/// A subagent has its own conversation: Claude Code names it in hook input
/// (`agent_id`, with the parent's `session_id`), and it is given the context
/// its parent already got, once. Input without an agent behaves as before.
#[test]
fn a_subagent_is_given_the_context_its_parent_got() {
    let (_tmp, root) = workspace();
    let repo = root.join("api");
    fs::write(
        repo.join("src/routes.ts"),
        "import { users } from './users';\nexport const all = () => users;\n",
    )
    .unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "routes"]);
    barnhouse(&root).args(["index", "-q"]).assert().success();
    barnhouse(&root)
        .args([
            "memory",
            "propose",
            "-q",
            "--type",
            "technical_constraint",
            "--title",
            "users is read-only",
            "--content",
            "Never mutate users at runtime.",
            "--source",
            "api:src/users.ts",
            "--approve",
        ])
        .assert()
        .success();
    let file = repo.join("src/users.ts");
    let pre = |agent: Option<&str>| {
        let mut v = json!({ "session_id": "s-sub", "cwd": repo, "hook_event_name": "PreToolUse",
            "tool_name": "Edit", "tool_input": { "file_path": file, "old_string": "1", "new_string": "2" } });
        if let Some(a) = agent {
            v["agent_id"] = json!(a);
            v["agent_type"] = json!("Explore");
        }
        v.to_string()
    };
    let given = |input: String| {
        let (stdout, stderr, code) = hook(&root, &input);
        assert_eq!((stderr.as_str(), code), ("", 0));
        stdout.contains("users is read-only")
    };
    assert!(given(pre(None)), "the parent is given the memory");
    assert!(!given(pre(None)), "once");
    assert!(given(pre(Some("agent-1"))), "the subagent is given it too");
    assert!(!given(pre(Some("agent-1"))), "once per subagent");
    assert!(
        given(pre(Some("agent-2"))),
        "another subagent, its own turn"
    );
    assert!(!given(pre(None)), "the parent is not given it again");

    // After the edit: the dependents, to the parent and to a subagent.
    fs::write(&file, "export const users = 2;\n").unwrap();
    let post = |agent: Option<&str>| {
        let mut v = json!({ "session_id": "s-sub", "cwd": repo, "hook_event_name": "PostToolUse",
            "tool_name": "Edit", "tool_input": { "file_path": file } });
        if let Some(a) = agent {
            v["agent_id"] = json!(a);
        }
        v.to_string()
    };
    let dependents = |input: String| hook(&root, &input).0.contains("imports: routes.ts:1");
    assert!(dependents(post(None)));
    assert!(!dependents(post(None)));
    assert!(dependents(post(Some("agent-1"))));
    assert!(!dependents(post(Some("agent-1"))));
}

#[test]
fn stop_hook_nudges_once_when_enabled() {
    let (_tmp, root) = workspace();
    let repo = root.join("api");
    let stop = json!({ "session_id": "s-stop", "cwd": repo, "hook_event_name": "Stop",
        "stop_hook_active": false, "last_assistant_message": "all done" });
    let config = root.join(".barnhouse/config.toml");
    let enable = || {
        let text = fs::read_to_string(&config).unwrap();
        fs::write(
            &config,
            format!("{text}\n[context]\nsession_end_nudge = true\n"),
        )
        .unwrap();
    };

    // Off by default: no Stop hook in the settings, no output.
    let settings = json_out(barnhouse(&root).args(["hooks", "claude-code", "settings"]));
    assert!(settings["hooks"].get("Stop").is_none());
    assert_eq!(hook(&root, &stop.to_string()).0, "");

    enable();
    let settings = json_out(barnhouse(&root).args(["hooks", "claude-code", "settings"]));
    assert!(settings["hooks"]["Stop"].is_array());
    // Nothing changed in this session: nothing to ask.
    assert_eq!(hook(&root, &stop.to_string()).0, "");

    let file = repo.join("src/users.ts");
    fs::write(&file, "export const users = 3;\n").unwrap();
    let post = json!({ "session_id": "s-stop", "cwd": repo, "hook_event_name": "PostToolUse",
        "tool_name": "Edit", "tool_input": { "file_path": file } });
    assert_eq!(hook(&root, &post.to_string()).2, 0);

    let (stdout, stderr, code) = hook(&root, &stop.to_string());
    assert_eq!((stderr.as_str(), code), ("", 0));
    let out: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(out["decision"], "block");
    let reason = out["reason"].as_str().unwrap();
    assert!(reason.contains("api:src/users.ts"), "{reason}");
    assert!(reason.contains("barnhouse_memory_propose"), "{reason}");
    assert!(!reason.contains("all done"));

    // Never twice, and never while already continuing.
    assert_eq!(hook(&root, &stop.to_string()).0, "");
    let continuing = json!({ "session_id": "s-other", "cwd": repo, "hook_event_name": "Stop",
        "stop_hook_active": true });
    assert_eq!(hook(&root, &continuing.to_string()).0, "");

    let activity = json_out(barnhouse(&root).args(["activity", "--limit", "20"]));
    let nudges = activity
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "context_injected" && e["tool"] == "session end")
        .count();
    assert_eq!(nudges, 1);
}

/// With no focused task, SessionStart says what is indexed and which tools
/// exist; `[context] session_orientation = false` silences it; a focused
/// task's recovery brief is unchanged by it.
#[test]
fn session_start_orientation_without_a_focused_task() {
    let (_tmp, root) = workspace();
    let start = |id: &str| {
        json!({ "session_id": id, "cwd": root.join("api"), "hook_event_name": "SessionStart",
            "source": "startup" })
        .to_string()
    };
    let text_of = |stdout: &str| -> String {
        let ctx: Value = serde_json::from_str(stdout).unwrap();
        assert_eq!(ctx["hookSpecificOutput"]["hookEventName"], "SessionStart");
        ctx["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .to_owned()
    };

    // Registered, not indexed yet: flagged. Two lines; the tools are named.
    let (stdout, stderr, code) = hook(&root, &start("o1"));
    assert_eq!((stderr.as_str(), code), ("", 0));
    let text = text_of(&stdout);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert_eq!(
        lines[0],
        "Barnhouse indexes 1 repository: api (not yet indexed: api)."
    );
    for tool in [
        "barnhouse_context_compile",
        "barnhouse_search",
        "barnhouse_trace",
        "barnhouse_file_context",
    ] {
        assert!(lines[1].contains(tool), "{text}");
    }

    // After indexing the flag is gone.
    barnhouse(&root).args(["index", "-q"]).assert().success();
    let text = text_of(&hook(&root, &start("o2")).0);
    assert!(
        text.starts_with("Barnhouse indexes 1 repository: api.\n"),
        "{text}"
    );

    // Off: nothing is printed.
    let config = root.join(".barnhouse/config.toml");
    let on = fs::read_to_string(&config).unwrap();
    fs::write(
        &config,
        format!("{on}\n[context]\nsession_orientation = false\n"),
    )
    .unwrap();
    assert_eq!(hook(&root, &start("o3")), (String::new(), String::new(), 0));

    // A focused task gets its recovery brief, not the orientation, whether
    // the setting is on or off.
    for setting in [false, true] {
        fs::write(
            &config,
            format!("{on}\n[context]\nsession_orientation = {setting}\n"),
        )
        .unwrap();
        let task = json_out(barnhouse(&root).args(["task", "create", "Add", "paging", "--start"]));
        let text = text_of(&hook(&root, &start(&format!("o-task-{setting}"))).0);
        assert!(text.contains("# Barnhouse task: Add paging"), "{text}");
        assert!(!text.contains("MCP tools:"), "{text}");
        let id = task["id"].as_str().unwrap();
        json_out(barnhouse(&root).args(["task", "update", id, "--status", "done"]));
    }
}
