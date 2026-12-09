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
        .env_remove("BARNHOUSE_LOG")
        .env("BARNHOUSE_DIAG_FILE", diag_file(cwd))
        // Short holds too: a commit's fsync cost shows on a slow runner.
        .env("BARNHOUSE_DIAG_MIN_MS", "20");
    cmd
}

/// Where every process of a test's workspace (`<tmp>/ws`, or its `api`
/// repository) records why it left paths queued.
fn diag_file(cwd: &Path) -> PathBuf {
    let root = if cwd.ends_with("api") {
        cwd.parent().unwrap()
    } else {
        cwd
    };
    root.parent().unwrap().join("diag.jsonl")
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

/// Owns a test's temporary directory and, when the test fails, prints the
/// diagnostic file (lock holders and waiters, why paths stayed queued) so a
/// CI log names who held a lock too long. At most the last 200 records.
struct Scratch {
    tmp: tempfile::TempDir,
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if !thread::panicking() {
            return;
        }
        let path = fs::canonicalize(self.tmp.path())
            .unwrap_or_else(|_| self.tmp.path().to_owned())
            .join("diag.jsonl");
        let records = fs::read_to_string(&path).unwrap_or_default();
        let lines: Vec<&str> = records.lines().collect();
        let shown = &lines[lines.len().saturating_sub(200)..];
        eprintln!(
            "--- diagnostic records ({} of {}) from {} ---\n{}\n--- end of diagnostic records ---",
            shown.len(),
            lines.len(),
            path.display(),
            shown.join("\n")
        );
    }
}

/// A workspace with one indexed repository and one source file per session.
fn workspace() -> (Scratch, PathBuf) {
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
    (Scratch { tmp }, root)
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
            "name": "barnhouse_search", "arguments": { "query": "before" } } }),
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

/// The queue must be empty, except for paths a process recorded leaving
/// behind because its time budget ran out (by design, as on a slow or
/// sleeping machine). Those must then drain with `index refresh`.
fn assert_queue_drained(root: &Path) {
    let db = database(root);
    let queued: Vec<String> = db
        .prepare("SELECT path FROM index_refresh_queue")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    if queued.is_empty() {
        return;
    }
    let records = fs::read_to_string(diag_file(root)).unwrap_or_default();
    let out_of_time: Vec<Value> = records
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .map(|r| r["fields"].clone())
        .filter(|f| {
            f["reason"]
                .as_str()
                .is_some_and(|r| r.starts_with("budget"))
        })
        .collect();
    let unexplained: Vec<&String> = queued
        .iter()
        .filter(|path| {
            !out_of_time.iter().any(|f| {
                f["paths"]
                    .as_str()
                    .is_some_and(|p| p.lines().any(|p| p == path.as_str()))
            })
        })
        .collect();
    assert!(
        unexplained.is_empty(),
        "queued with no budget exhaustion to explain it: {unexplained:?} (all queued: {queued:?})\n{records}"
    );
    // Visible with `--nocapture`, and with any later failure.
    eprintln!("left queued when out of time: {queued:?}\n{records}");
    barnhouse(root)
        .args(["index", "refresh", "-q"])
        .assert()
        .success();
    let status = json_out(barnhouse(root).args(["index", "status"]));
    assert_eq!(status[0]["queued"], 0, "{status}\n{records}");
}

fn assert_edits_searchable(root: &Path) {
    // Before the searches, whose pre-query sync would hide leftovers.
    assert_queue_drained(root);
    for i in 0..SESSIONS {
        let found = json_out(barnhouse(root).args(["search", &format!("editedBySession{i}")]));
        assert_eq!(
            found["items"][0]["path"],
            format!("src/mod{i}.ts"),
            "edit of session {i} lost: {found}\n{}",
            fs::read_to_string(diag_file(root)).unwrap_or_default()
        );
    }
    assert_queue_drained(root);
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

fn database(root: &Path) -> rusqlite::Connection {
    rusqlite::Connection::open_with_flags(
        root.join(".barnhouse/state/barnhouse.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap()
}

fn git_head(repo: &Path) -> String {
    let out = StdCommand::new("git")
        .arg("-C")
        .arg(repo)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// `(history_state.head_sha, current snapshot's commit)` of `api`.
fn history_and_snapshot_heads(root: &Path) -> (Option<String>, Option<String>) {
    let db = database(root);
    let history = db
        .query_row(
            "SELECT h.head_sha FROM history_state h
             JOIN repositories r ON r.id = h.repository_id WHERE r.name = 'api'",
            [],
            |r| r.get(0),
        )
        .ok();
    let snapshot = db
        .query_row(
            "SELECT s.commit_sha FROM repositories r
             JOIN index_snapshots s ON s.id = r.current_snapshot_id WHERE r.name = 'api'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    (history, snapshot)
}

/// `index --json`, run again while a refresh still holds the repository: it
/// gives up after 5 s, which a slow runner's refreshes can outlast.
fn index_when_free(root: &Path) -> Output {
    let mut attempts = 1;
    loop {
        let out = barnhouse(root).args(["index", "--json"]).output().unwrap();
        let busy =
            String::from_utf8_lossy(&out.stdout).contains("is already being indexed by another");
        if out.status.success() || !busy || attempts == 6 {
            return out;
        }
        attempts += 1;
    }
}

fn assert_ok_without_lock_errors(what: &str, out: &Output) {
    let (stdout, stderr) = (
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    assert!(
        out.status.success(),
        "{what} exited {:?}: {stdout} {stderr}",
        out.status.code()
    );
    for text in [&stdout, &stderr] {
        assert!(!text.contains("database is locked"), "{what}: {text}");
    }
}

/// With `[context] similar_commits = true`, a commit lands while hooks, MCP
/// servers (pre-query sync, packets querying history) and an index run:
/// several processes may re-read the history at once, and it must end at
/// the current snapshot's commit.
#[test]
fn commit_history_is_reread_while_hooks_mcp_servers_and_an_index_run() {
    let (_tmp, root) = workspace();
    let config = root.join(".barnhouse/config.toml");
    let text = fs::read_to_string(&config).unwrap();
    assert!(!text.contains("[context]"), "{text}");
    fs::write(
        &config,
        format!("{text}\n[context]\nsimilar_commits = true\n"),
    )
    .unwrap();
    barnhouse(&root).args(["index", "-q"]).assert().success();
    let repo = root.join("api");
    let first = git_head(&repo);
    assert_eq!(
        history_and_snapshot_heads(&root),
        (Some(first.clone()), Some(first.clone()))
    );

    // Everyone starts together; the index starts once HEAD has moved, so it
    // must re-read the history (unless a hook or MCP server already did).
    let start = Arc::new(Barrier::new(3));
    let (moved_tx, moved_rx) = std::sync::mpsc::channel();
    let committer = {
        let (start, repo) = (start.clone(), repo.clone());
        thread::spawn(move || {
            start.wait();
            fs::write(repo.join("src/extra.ts"), "export const extra = 1;\n").unwrap();
            git(&repo, &["add", "src/extra.ts"]);
            git(&repo, &["commit", "-q", "-m", "Add the extra module"]);
            moved_tx.send(()).unwrap();
        })
    };
    let index = {
        let (start, root) = (start.clone(), root.clone());
        thread::spawn(move || {
            start.wait();
            moved_rx.recv().unwrap();
            index_when_free(&root)
        })
    };
    let hooks = {
        let (start, root) = (start.clone(), root.clone());
        thread::spawn(move || {
            start.wait();
            all_at_once(&root, session_hooks)
        })
    };
    let mcp = all_at_once(&root, mcp_session);
    let hooks = hooks.join().unwrap();
    committer.join().unwrap();
    let index = index.join().unwrap();

    assert_ok_without_lock_errors("index", &index);
    assert_hooks_ok(&hooks);
    assert_mcp_ok(&mcp);
    for (i, responses) in mcp.iter().enumerate() {
        for r in responses {
            assert!(
                !r.to_string().contains("database is locked"),
                "server {i}: {r}"
            );
        }
    }
    let second = git_head(&repo);
    assert_ne!(first, second);
    assert_eq!(
        history_and_snapshot_heads(&root),
        (Some(second.clone()), Some(second)),
        "history must end at the current snapshot's commit"
    );
    let commits: i64 = database(&root)
        .query_row("SELECT commit_count FROM history_state", [], |r| r.get(0))
        .unwrap();
    assert_eq!(commits, 2);
    assert_sessions_recorded(&root);
    assert_edits_searchable(&root);
    barnhouse(&root).args(["doctor"]).assert().success();
}

/// Leave an edit of `api` queued, as a hook does when the index lock is
/// held (`index refresh` reports it deferred to the holder).
fn defer_an_edit(root: &Path) {
    let locks = root.join(".barnhouse/locks");
    fs::create_dir_all(&locks).unwrap();
    let held = fs::File::create(locks.join("index-api.lock")).unwrap();
    held.try_lock().unwrap();
    fs::write(root.join("api/src/mod0.ts"), "export const deferred = 1;\n").unwrap();
    let report = json_out(barnhouse(root).args(["index", "refresh", "api:src/mod0.ts"]));
    assert_eq!(report["repositories"][0]["outcome"], "deferred", "{report}");
}

/// A refresh that runs out of time records what it left, which is what lets
/// [`assert_queue_drained`] tell it from a lost hand-off.
#[test]
fn a_refresh_out_of_budget_records_what_it_left_queued() {
    let (_tmp, root) = workspace();
    fs::write(root.join("api/src/mod0.ts"), "export const late = 1;\n").unwrap();
    let report = json_out(barnhouse(&root).args([
        "index",
        "refresh",
        "api:src/mod0.ts",
        "--budget-ms",
        "0",
    ]));
    assert_eq!(report["repositories"][0]["outcome"], "pending", "{report}");
    let records = fs::read_to_string(diag_file(&root)).unwrap();
    assert!(records.contains("budget before lock"), "{records}");
    assert_queue_drained(&root);
}

/// `db maintain` holds the index locks, so edits deferred to it are its to
/// refresh once it releases them.
#[test]
fn db_maintain_refreshes_edits_deferred_to_it() {
    let (_tmp, root) = workspace();
    defer_an_edit(&root);
    barnhouse(&root)
        .args(["db", "maintain", "-q"])
        .assert()
        .success();
    let status = json_out(barnhouse(&root).args(["index", "status"]));
    assert_eq!(status[0]["queued"], 0, "{status}");
}

/// A queued edit of a repository since unregistered must not make every
/// later refresh fail.
#[test]
fn refresh_skips_queued_edits_of_removed_repositories() {
    let (_tmp, root) = workspace();
    defer_an_edit(&root);
    barnhouse(&root)
        .args(["repo", "remove", "api", "-q"])
        .assert()
        .success();
    barnhouse(&root)
        .args(["index", "refresh", "-q"])
        .assert()
        .success();
}

/// `barnhouse db maintain` (full-text optimize, then `VACUUM`) alongside
/// hooks, MCP servers and an index: it succeeds or reports the database in
/// use, the others are unaffected, and nothing is corrupted or lost.
#[test]
fn db_maintain_runs_alongside_hooks_mcp_servers_and_an_index() {
    let (_tmp, root) = workspace();
    let start = Arc::new(Barrier::new(3));
    let spawn = |args: &'static [&'static str]| {
        let (start, root) = (start.clone(), root.clone());
        thread::spawn(move || {
            start.wait();
            barnhouse(&root).args(args).output().unwrap()
        })
    };
    let index = spawn(&["index", "--full", "--json"]);
    let maintain = spawn(&["db", "maintain", "--json"]);
    let hooks = {
        let (start, root) = (start.clone(), root.clone());
        thread::spawn(move || {
            start.wait();
            all_at_once(&root, session_hooks)
        })
    };
    let mcp = all_at_once(&root, mcp_session);
    let hooks = hooks.join().unwrap();
    let index = index.join().unwrap();
    let maintain = maintain.join().unwrap();

    assert_ok_without_lock_errors("index", &index);
    assert_hooks_ok(&hooks);
    assert_mcp_ok(&mcp);
    if !maintain.status.success() {
        let v: Value = serde_json::from_slice(&maintain.stdout).unwrap_or_else(|e| {
            panic!(
                "maintain output not JSON ({e}): {} {}",
                String::from_utf8_lossy(&maintain.stdout),
                String::from_utf8_lossy(&maintain.stderr)
            )
        });
        let message = v["error"].to_string();
        assert!(
            v["error"]["kind"] == "busy" || message.contains("in use"),
            "maintain failed uncleanly: {v}"
        );
    }

    let check: String = database(&root)
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
    assert_sessions_recorded(&root);
    // Every session's edit is still found after the VACUUM.
    assert_edits_searchable(&root);
    barnhouse(&root).args(["doctor"]).assert().success();
}

/// Diagnostics are opt-in: without `BARNHOUSE_DIAG_FILE` no record or file
/// is written, whoever holds what.
#[test]
fn no_diagnostic_file_is_written_without_the_variable() {
    let (tmp, root) = workspace();
    let path = diag_file(&root);
    fs::remove_file(&path).ok();
    barnhouse(&root)
        .env_remove("BARNHOUSE_DIAG_FILE")
        .args(["index", "--full", "-q"])
        .assert()
        .success();
    all_at_once(&root, |root, i| {
        barnhouse(root)
            .env_remove("BARNHOUSE_DIAG_FILE")
            .args(["memory", "search", &format!("m{i}")])
            .assert()
            .success();
    });
    assert!(!path.exists(), "{}", path.display());
    drop(tmp);
}
