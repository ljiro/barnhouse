//! Many hooks and MCP servers at once against one workspace database, as
//! several agent sessions in parallel produce them. Every process must
//! succeed (hooks fail open, so their stderr is checked too) and nothing
//! written may be lost.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command as StdCommand, Output};
use std::sync::{Arc, Barrier};
use std::thread;

use assert_cmd::Command;
use serde_json::{Value, json};

/// Parallel agent sessions (hook streams or MCP servers) per test.
const SESSIONS: usize = 8;

fn barnhouse(cwd: &Path) -> Command {
    let mut cmd = Command::new(assert_cmd::cargo::cargo_bin!("barnhouse"));
    cmd.current_dir(cwd)
        .env_remove("BARNHOUSE_WORKSPACE")
        .env_remove("BARNHOUSE_LOG");
    cmd
}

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

fn git(dir: &Path, args: &[&str]) {
    let ok = StdCommand::new("git")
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

/// A workspace with one indexed repository and one source file per session.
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
    for i in 0..SESSIONS {
        fs::write(
            repo.join(format!("src/mod{i}.ts")),
            format!("export const before{i} = {i};\n"),
        )
        .unwrap();
    }
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    barnhouse(&root)
        .args(["repo", "add", "api", "-q"])
        .assert()
        .success();
    barnhouse(&root).args(["index", "-q"]).assert().success();
    (tmp, root)
}

fn hook(root: &Path, input: &Value) -> Output {
    barnhouse(&root.join("api"))
        .args(["hooks", "claude-code", "run"])
        .write_stdin(input.to_string())
        .output()
        .unwrap()
}

/// One Claude Code session's hook stream: start, an edit to its own file,
/// a read, a command, end. Returns each hook's output in order.
fn session_hooks(root: &Path, i: usize) -> Vec<Output> {
    let id = format!("sess-{i}");
    let cwd = root.join("api");
    let file = cwd.join(format!("src/mod{i}.ts"));
    fs::write(
        &file,
        format!("export function editedBySession{i}() {{ return {i}; }}\n"),
    )
    .unwrap();
    [
        json!({ "session_id": id, "cwd": cwd, "hook_event_name": "SessionStart", "source": "startup" }),
        json!({ "session_id": id, "cwd": cwd, "hook_event_name": "PreToolUse",
                "tool_name": "Edit", "tool_input": { "file_path": file } }),
        json!({ "session_id": id, "cwd": cwd, "hook_event_name": "PostToolUse",
                "tool_name": "Edit", "tool_input": { "file_path": file }, "tool_response": { "filePath": file } }),
        json!({ "session_id": id, "cwd": cwd, "hook_event_name": "PostToolUse",
                "tool_name": "Read", "tool_input": { "file_path": file } }),
        json!({ "session_id": id, "cwd": cwd, "hook_event_name": "PostToolUse",
                "tool_name": "Bash", "tool_input": { "command": "true" } }),
        json!({ "session_id": id, "hook_event_name": "SessionEnd", "reason": "logout" }),
    ]
    .iter()
    .map(|input| hook(root, input))
    .collect()
}

/// One MCP server, as a client would drive it over stdio: initialize, a
/// search, a memory proposal, a context compile. Returns the responses.
fn mcp_session(root: &Path, i: usize) -> Vec<Value> {
    let requests = [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": { "name": format!("agent-{i}"), "version": "1" } } }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
            "name": "barnhouse_search_symbols", "arguments": { "query": "before" } } }),
        json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {
            "name": "barnhouse_memory_propose", "arguments": {
                "memory_type": "repository_convention", "title": format!("Convention from agent {i}"),
                "content": format!("Agent {i} learned something."), "repository": "api" } } }),
        json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {
            "name": "barnhouse_context_compile", "arguments": { "task": format!("change module {i}") } } }),
    ];
    let input = requests
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    let out = barnhouse(root)
        .args(["mcp", "serve"])
        .write_stdin(format!("{input}\n"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "mcp serve {i}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

/// Run `f(i)` for every session at the same moment.
fn all_at_once<T: Send + 'static>(
    root: &Path,
    f: impl Fn(&Path, usize) -> T + Send + Sync + 'static,
) -> Vec<T> {
    let f = Arc::new(f);
    let start = Arc::new(Barrier::new(SESSIONS));
    let handles: Vec<_> = (0..SESSIONS)
        .map(|i| {
            let (f, start, root) = (f.clone(), start.clone(), root.to_path_buf());
            thread::spawn(move || {
                start.wait();
                f(&root, i)
            })
        })
        .collect();
    handles.into_iter().map(|h| h.join().unwrap()).collect()
}

fn assert_hooks_ok(runs: &[Vec<Output>]) {
    for (i, outputs) in runs.iter().enumerate() {
        for (n, out) in outputs.iter().enumerate() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert_eq!(out.status.code(), Some(0), "session {i} hook {n}");
            // Hooks fail open: an error shows only on stderr.
            assert!(stderr.is_empty(), "session {i} hook {n}: {stderr}");
        }
    }
}

fn assert_mcp_ok(runs: &[Vec<Value>]) {
    for (i, responses) in runs.iter().enumerate() {
        assert_eq!(responses.len(), 4, "server {i}: {responses:?}");
        for r in responses {
            assert!(r.get("error").is_none(), "server {i}: {r}");
            if r["id"] != 1 {
                assert_eq!(r["result"]["isError"], false, "server {i}: {r}");
            }
        }
    }
}

fn assert_sessions_recorded(root: &Path) {
    let sessions = json_out(barnhouse(root).args(["session", "list", "--limit", "100"]));
    let sessions = sessions.as_array().unwrap();
    let ended = sessions.iter().filter(|s| s["status"] == "ended").count();
    assert_eq!(ended, SESSIONS, "{sessions:?}");
}

fn assert_edits_searchable(root: &Path) {
    for i in 0..SESSIONS {
        let found = json_out(barnhouse(root).args(["search", &format!("editedBySession{i}")]));
        assert_eq!(
            found["items"][0]["path"],
            format!("src/mod{i}.ts"),
            "edit of session {i} lost: {found}"
        );
    }
    let status = json_out(barnhouse(root).args(["index", "status"]));
    assert_eq!(status[0]["queued"], 0, "{status}");
}

fn count_activity(root: &Path, source: &str, kind: &str) -> usize {
    let log = json_out(barnhouse(root).args(["activity", "--limit", "1000"]));
    log.as_array()
        .unwrap()
        .iter()
        .filter(|e| e["source"] == source && (kind.is_empty() || e["kind"] == kind))
        .count()
}

#[test]
fn many_sessions_hooks_at_once() {
    let (_tmp, root) = workspace();
    let runs = all_at_once(&root, session_hooks);
    assert_hooks_ok(&runs);
    assert_sessions_recorded(&root);
    assert_eq!(count_activity(&root, "hook", "session_started"), SESSIONS);
    assert_eq!(count_activity(&root, "hook", "file_read"), SESSIONS);
    assert_edits_searchable(&root);
}

#[test]
fn many_mcp_servers_at_once() {
    let (_tmp, root) = workspace();
    let runs = all_at_once(&root, mcp_session);
    assert_mcp_ok(&runs);
    let proposed = json_out(
        barnhouse(&root).args(["memory", "search", "--status", "proposed", "--limit", "100"]),
    );
    assert_eq!(
        proposed["items"].as_array().unwrap().len(),
        SESSIONS,
        "{proposed}"
    );
    // Three tool calls per server.
    assert_eq!(count_activity(&root, "mcp", ""), 3 * SESSIONS);
}

#[test]
fn hooks_mcp_servers_and_an_index_run_together() {
    let (_tmp, root) = workspace();
    let index = {
        let root = root.clone();
        thread::spawn(move || {
            barnhouse(&root)
                .args(["index", "--full", "--json"])
                .output()
                .unwrap()
        })
    };
    let hooks = {
        let root = root.clone();
        thread::spawn(move || all_at_once(&root, session_hooks))
    };
    let mcp = all_at_once(&root, mcp_session);
    let hooks = hooks.join().unwrap();
    let index = index.join().unwrap();

    assert!(
        index.status.success(),
        "index exited {:?}: {} {}",
        index.status.code(),
        String::from_utf8_lossy(&index.stdout),
        String::from_utf8_lossy(&index.stderr)
    );
    assert_hooks_ok(&hooks);
    assert_mcp_ok(&mcp);
    assert_sessions_recorded(&root);
    assert_edits_searchable(&root);
    barnhouse(&root).args(["doctor"]).assert().success();
}
