//! `barnhouse mcp serve` as a real stdio process: an MCP client session
//! over pipes, one request at a time.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command as StdCommand, Stdio};

use assert_cmd::Command;
use serde_json::{Value, json};

fn barnhouse(cwd: &Path) -> Command {
    let mut cmd = Command::new(assert_cmd::cargo::cargo_bin!("barnhouse"));
    cmd.current_dir(cwd)
        .env_remove("BARNHOUSE_WORKSPACE")
        .env_remove("BARNHOUSE_LOG");
    cmd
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

fn workspace() -> (tempfile::TempDir, std::path::PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap().join("ws");
    fs::create_dir(&root).unwrap();
    barnhouse(&root)
        .args(["init", "--id", "ws", "-q"])
        .assert()
        .success();
    let repo = root.join("billing");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(
        repo.join("src/charges.ts"),
        "import { audit } from './audit';\nexport function chargeInvoice(id: string) { audit(id); return id; }\n",
    )
    .unwrap();
    fs::write(
        repo.join("src/audit.ts"),
        "export function audit(id: string) { return id; }\n",
    )
    .unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    barnhouse(&root)
        .args(["repo", "add", "billing", "-q"])
        .assert()
        .success();
    barnhouse(&root).args(["index", "-q"]).assert().success();
    (tmp, root)
}

struct Client {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: BufReader<ChildStdout>,
    next: u64,
}

impl Client {
    fn start(root: &Path, args: &[&str]) -> Client {
        let mut child = StdCommand::new(assert_cmd::cargo::cargo_bin!("barnhouse"))
            .current_dir(root)
            .args(["mcp", "serve"])
            .args(args)
            .env_remove("BARNHOUSE_WORKSPACE")
            .env_remove("BARNHOUSE_LOG")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        Client {
            stdin: child.stdin.take(),
            stdout: BufReader::new(child.stdout.take().unwrap()),
            child,
            next: 0,
        }
    }

    fn send(&mut self, message: &Value) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{message}").unwrap();
        stdin.flush().unwrap();
    }

    /// Every stdout line must be one JSON-RPC message.
    fn receive(&mut self) -> Value {
        let mut line = String::new();
        self.stdout.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("not JSON ({e}): {line:?}"))
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next += 1;
        let id = self.next;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        let r = self.receive();
        assert_eq!(r["id"], id);
        r
    }

    fn call(&mut self, name: &str, arguments: Value) -> Value {
        let r = self.request(
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        );
        r["result"].clone()
    }

    fn close(mut self) -> std::process::ExitStatus {
        drop(self.stdin.take());
        self.child.wait().unwrap()
    }
}

fn snapshot(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push((p.display().to_string(), fs::read(&p).unwrap()));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn an_agent_session_over_stdio() {
    let (_tmp, root) = workspace();
    let repo_before = snapshot(&root.join("billing"));
    let config_before = fs::read(root.join(".barnhouse/config.toml")).unwrap();

    let mut c = Client::start(&root, &[]);
    let init = c.request(
        "initialize",
        json!({ "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "e2e-agent", "version": "1" } }),
    );
    assert_eq!(init["result"]["protocolVersion"], "2025-11-25");
    c.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));

    let list = c.request("tools/list", json!({}));
    let names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"barnhouse_context_compile"));
    assert!(!names.iter().any(|n| n.contains("approve")));

    // Knowledge, routed through the same services as the CLI.
    let r = c.call("barnhouse_search_symbols", json!({ "query": "charge" }));
    assert_eq!(r["isError"], false, "{r}");
    assert_eq!(
        r["structuredContent"]["items"][0]["native_ref"],
        "billing:src/charges.ts#chargeInvoice"
    );
    let r = c.call(
        "barnhouse_dependency_trace",
        json!({ "target": "billing:src/charges.ts" }),
    );
    assert_eq!(
        r["structuredContent"]["steps"][0]["to"]["path"], "src/audit.ts",
        "{r}"
    );
    // With structuredContent, the text is one line per step, not JSON.
    let text = r["content"][0]["text"].as_str().unwrap();
    assert!(
        text.starts_with("billing:src/charges.ts -> billing:src/audit.ts IMPORTS d1"),
        "{text}"
    );
    let r = c.call("barnhouse_search_symbols", json!({ "query": "charge" }));
    let text = r["content"][0]["text"].as_str().unwrap();
    assert!(
        text.starts_with("billing:src/charges.ts#chargeInvoice "),
        "{text}"
    );

    // Malicious input is refused, never resolved outside the repository.
    for target in [
        "billing:../../../etc/passwd",
        "billing:/etc/passwd",
        "billing:src/../../x",
    ] {
        let r = c.call("barnhouse_dependency_trace", json!({ "target": target }));
        assert_eq!(r["isError"], true, "{target}: {r}");
    }
    let r = c.call(
        "barnhouse_context_compile",
        json!({ "task": "charge invoice", "seeds": ["billing:../../../etc/hosts"] }),
    );
    assert_eq!(r["isError"], true, "{r}");
    let r = c.call(
        "barnhouse_search_symbols",
        json!({ "query": "$(touch pwned); `id`", "repositories": ["billing"] }),
    );
    assert_eq!(r["isError"], false);
    assert!(!root.join("pwned").exists() && !root.join("billing/pwned").exists());

    // Context packets: Markdown for the model, ids for follow-up calls.
    let r = c.call(
        "barnhouse_context_compile",
        json!({ "task": "fix charge invoice auditing", "token_budget": 2000 }),
    );
    assert_eq!(r["isError"], false, "{r}");
    assert!(
        r["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("# Context:")
    );
    let packet = r["structuredContent"]["packet_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let key = r["structuredContent"]["items"][0]["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let r = c.call(
        "barnhouse_context_feedback",
        json!({ "packet_id": packet, "item_key": key, "rating": "useful" }),
    );
    assert_eq!(r["structuredContent"]["actor"]["kind"], "agent", "{r}");
    let r = c.call("barnhouse_context_explain", json!({ "packet_id": packet }));
    assert_eq!(r["structuredContent"]["feedback"][0]["rating"], "useful");
    let r = c.call(
        "barnhouse_context_expand",
        json!({ "packet_id": packet, "extra_tokens": 1000 }),
    );
    assert_eq!(r["structuredContent"]["parent_id"], packet.as_str());

    // Memory: an agent proposes; only the human (CLI) approves.
    let r = c.call(
        "barnhouse_memory_propose",
        json!({
            "memory_type": "architecture_decision",
            "category": "observed",
            "title": "Charges are audited",
            "content": "chargeInvoice calls audit before returning.",
            "sources": ["billing:src/charges.ts#chargeInvoice"],
        }),
    );
    let m = &r["structuredContent"]["memory"];
    assert_eq!(m["status"], "proposed", "{r}");
    assert_eq!(m["author"]["id"], "e2e-agent");
    let id = m["id"].as_str().unwrap().to_owned();
    barnhouse(&root)
        .args(["memory", "approve", &id, "-q"])
        .assert()
        .success();
    let r = c.call(
        "barnhouse_memory_update",
        json!({ "id": id, "content": "chargeInvoice no longer audits." }),
    );
    assert_eq!(
        r["structuredContent"]["memory"]["status"], "proposed",
        "{r}"
    );
    // The approved decision is still the one in force.
    let r = c.call("barnhouse_memory_search", json!({ "query": "audited" }));
    let items = r["structuredContent"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], id.as_str());
    assert_eq!(items[0]["status"], "approved");

    assert!(c.close().success());
    // Nothing outside the database changed.
    assert_eq!(snapshot(&root.join("billing")), repo_before);
    assert_eq!(
        fs::read(root.join(".barnhouse/config.toml")).unwrap(),
        config_before
    );
}

#[test]
fn serves_per_request_versioning_and_an_agent_override() {
    let (_tmp, root) = workspace();
    let mut c = Client::start(&root, &["--agent", "Review Bot"]);
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    let d = c.request("server/discover", json!({ "_meta": meta }));
    assert_eq!(d["result"]["resultType"], "complete");
    let r = c.request(
        "tools/call",
        json!({ "_meta": meta, "name": "barnhouse_memory_propose", "arguments": {
            "memory_type": "known_bug", "title": "t", "content": "c" } }),
    );
    assert_eq!(
        r["result"]["structuredContent"]["memory"]["author"]["id"],
        "review-bot"
    );
    assert!(c.close().success());
}

#[test]
fn refuses_to_start_outside_a_workspace() {
    let tmp = tempfile::tempdir().unwrap();
    let out = barnhouse(tmp.path())
        .args(["--json", "mcp", "serve"])
        .assert()
        .code(4)
        .get_output()
        .clone();
    // Even with --json, stdout stays free of non-protocol output.
    assert!(out.stdout.is_empty());
}

/// The test process plays the agent client: it runs the SessionStart hook
/// and starts the MCP server, so both are its children.
#[cfg(unix)]
#[test]
fn tool_calls_are_attributed_to_the_hook_session() {
    let (_tmp, root) = workspace();
    let start = json!({ "session_id": "client-session-1", "cwd": root,
                        "hook_event_name": "SessionStart", "source": "startup" });
    barnhouse(&root)
        .args(["hooks", "claude-code", "run"])
        .write_stdin(start.to_string())
        .assert()
        .success()
        .stderr("");

    let mut c = Client::start(&root, &[]);
    c.request(
        "initialize",
        json!({ "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "claude-code", "version": "2" } }),
    );
    c.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    c.call("barnhouse_repository_list", json!({}));
    let proposed = c.call(
        "barnhouse_memory_propose",
        json!({ "memory_type": "implementation_learning", "title": "Charges are audited",
                "content": "chargeInvoice always calls audit.", "category": "learned" }),
    );
    assert_ne!(proposed["isError"], true, "{proposed}");
    assert!(c.close().success());

    let out = barnhouse(&root)
        .args(["activity", "--json", "--limit", "20"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: Value = serde_json::from_slice(&out).unwrap();
    let calls: Vec<&Value> = v["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["source"] == "mcp")
        .collect();
    assert_eq!(calls.len(), 2, "{v}");
    let sessions = barnhouse(&root)
        .args(["session", "list", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let s: Value = serde_json::from_slice(&sessions).unwrap();
    let session_id = s["data"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(s["data"][0]["external_id"], "client-session-1");
    assert!(
        calls.iter().all(|e| e["session_id"] == session_id.as_str()),
        "{calls:?}"
    );
    // The proposal names the agent's session.
    let m = barnhouse(&root)
        .args(["memory", "search", "--status", "proposed", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let m: Value = serde_json::from_slice(&m).unwrap();
    assert_eq!(
        m["data"]["items"][0]["author"]["session"],
        "client-session-1"
    );

    // After the session ends, new calls are not attributed to it.
    let end = json!({ "session_id": "client-session-1", "cwd": root,
                      "hook_event_name": "SessionEnd", "reason": "logout" });
    barnhouse(&root)
        .args(["hooks", "claude-code", "run"])
        .write_stdin(end.to_string())
        .assert()
        .success();
    let mut c = Client::start(&root, &[]);
    c.request(
        "initialize",
        json!({ "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "claude-code", "version": "2" } }),
    );
    c.call("barnhouse_repository_list", json!({}));
    assert!(c.close().success());
    let out = barnhouse(&root)
        .args(["activity", "--json", "--limit", "1"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: Value = serde_json::from_slice(&out).unwrap();
    assert!(v["data"][0]["session_id"].is_null(), "{v}");
}

/// The merged tools (ADR 0030) cover what the old ones did; old names still
/// work, unlisted, and say what replaces them.
#[test]
fn merged_tools_and_their_old_names() {
    let (_tmp, root) = workspace();
    let mut c = Client::start(&root, &[]);
    c.request(
        "initialize",
        json!({ "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "e2e", "version": "1" } }),
    );
    let tools = c.request("tools/list", json!({}))["result"]["tools"].clone();
    let names: Vec<&str> = tools
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"barnhouse_search") && !names.contains(&"barnhouse_lookup_symbol"));
    let always: Vec<&str> = tools
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["_meta"]["anthropic/alwaysLoad"] == true)
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        always,
        vec![
            "barnhouse_search",
            "barnhouse_trace",
            "barnhouse_file_context",
            "barnhouse_context_compile"
        ]
    );

    // Status, by topic.
    let r = c.call("barnhouse_status", json!({}));
    assert_eq!(r["structuredContent"]["workspace"]["id"], "ws", "{r}");
    let r = c.call("barnhouse_status", json!({ "about": "repositories" }));
    assert_eq!(
        r["structuredContent"]["repositories"][0]["id"], "billing",
        "{r}"
    );
    let r = c.call(
        "barnhouse_status",
        json!({ "about": "repositories", "repository": "billing" }),
    );
    assert_eq!(r["isError"], false, "{r}");
    let r = c.call("barnhouse_status", json!({ "about": "index" }));
    assert_eq!(
        r["structuredContent"]["repositories"][0]["repository_id"], "billing",
        "{r}"
    );
    let r = c.call("barnhouse_status", json!({ "about": "backends" }));
    assert!(r["structuredContent"]["backends"].is_array(), "{r}");

    // Search: symbols, files, exact.
    let r = c.call("barnhouse_search", json!({ "query": "charge" }));
    assert_eq!(
        r["structuredContent"]["items"][0]["native_ref"],
        "billing:src/charges.ts#chargeInvoice"
    );
    let r = c.call(
        "barnhouse_search",
        json!({ "query": "audit", "files": true }),
    );
    assert!(
        r["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("billing:src/audit.ts"),
        "{r}"
    );
    let r = c.call(
        "barnhouse_search",
        json!({ "query": "chargeInvoice", "exact": true }),
    );
    assert_eq!(
        r["structuredContent"]["items"][0]["path"], "src/charges.ts",
        "{r}"
    );
    let r = c.call(
        "barnhouse_search",
        json!({ "query": "x", "files": true, "kinds": ["function"] }),
    );
    assert_eq!(r["isError"], true);

    // Arguments a merged tool would ignore are refused, naming the conflict.
    for (tool, args, message) in [
        (
            "barnhouse_status",
            json!({ "repository": "billing" }),
            "`repository` applies to `about: repositories` only",
        ),
        (
            "barnhouse_status",
            json!({ "about": "index", "repository": "billing" }),
            "`repository` applies to `about: repositories` only",
        ),
        (
            "barnhouse_status",
            json!({ "about": "repositories", "repositories": ["billing"] }),
            "`repositories` applies to `about: index` only",
        ),
        (
            "barnhouse_status",
            json!({ "about": "backends", "repositories": ["billing"] }),
            "`repositories` applies to `about: index` only",
        ),
        (
            "barnhouse_search",
            json!({ "query": "chargeInvoice", "exact": true, "files": true }),
            "`files` does not apply",
        ),
        (
            "barnhouse_search",
            json!({ "query": "chargeInvoice", "exact": true, "kinds": ["function"] }),
            "`kinds` does not apply",
        ),
        (
            "barnhouse_search",
            json!({ "query": "chargeInvoice", "exact": true, "languages": ["typescript"] }),
            "`languages` does not apply",
        ),
        (
            "barnhouse_search",
            json!({ "query": "chargeInvoice", "exact": true, "path_prefix": "src/" }),
            "`path_prefix` does not apply",
        ),
        (
            "barnhouse_search",
            json!({ "query": "chargeInvoice", "exact": true, "limit": 5, "cursor": "x" }),
            "`limit`, `cursor` do not apply",
        ),
    ] {
        let r = c.call(tool, args.clone());
        assert_eq!(r["isError"], true, "{args}: {r}");
        assert_eq!(
            r["structuredContent"]["error"]["kind"], "invalid_input",
            "{r}"
        );
        let text = r["content"][0]["text"].as_str().unwrap();
        assert!(text.contains(message), "{args}: {text}");
    }
    // An explicit limit still applies to non-exact search.
    let r = c.call("barnhouse_search", json!({ "query": "charge", "limit": 1 }));
    assert_eq!(r["isError"], false, "{r}");
    assert_eq!(
        r["structuredContent"]["items"].as_array().unwrap().len(),
        1,
        "{r}"
    );

    // Trace and impact.
    let r = c.call(
        "barnhouse_trace",
        json!({ "targets": ["billing:src/charges.ts"] }),
    );
    assert_eq!(
        r["structuredContent"]["steps"][0]["to"]["path"], "src/audit.ts",
        "{r}"
    );
    let r = c.call(
        "barnhouse_trace",
        json!({ "targets": ["billing:src/audit.ts"], "direction": "impact" }),
    );
    assert_eq!(
        r["structuredContent"]["steps"][0]["from"]["path"], "src/charges.ts",
        "{r}"
    );
    let r = c.call(
        "barnhouse_trace",
        json!({ "targets": ["billing:src/audit.ts", "billing:src/charges.ts"] }),
    );
    assert_eq!(r["isError"], true, "several targets need impact");

    // Tasks: start through update.
    let t = c.call(
        "barnhouse_task_create",
        json!({ "title": "Charge in cents" }),
    );
    let id = t["structuredContent"]["id"].as_str().unwrap().to_owned();
    let r = c.call(
        "barnhouse_task_update",
        json!({ "task_id": id, "start": true }),
    );
    assert_eq!(r["structuredContent"]["status"], "in_progress", "{r}");

    // Old names: same result, a pointer to the new tool.
    let r = c.call("barnhouse_search_symbols", json!({ "query": "charge" }));
    assert_eq!(r["isError"], false);
    assert!(
        r["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("note: `barnhouse_search_symbols` is deprecated; use `barnhouse_search`"),
        "{r}"
    );
    assert_eq!(
        r["_meta"]["barnhouse/deprecated"],
        "`barnhouse_search_symbols` is deprecated; use `barnhouse_search`"
    );
    // Old names take their own arguments; the merged tools' checks don't apply.
    for (name, args) in [
        (
            "barnhouse_lookup_symbol",
            json!({ "qualified_name": "chargeInvoice", "repository": "billing" }),
        ),
        (
            "barnhouse_search_files",
            json!({ "query": "audit", "path_prefix": "src/", "limit": 5 }),
        ),
        (
            "barnhouse_search_symbols",
            json!({ "query": "charge", "kinds": ["function"], "limit": 5 }),
        ),
        (
            "barnhouse_repository_status",
            json!({ "repository": "billing" }),
        ),
        (
            "barnhouse_index_status",
            json!({ "repositories": ["billing"] }),
        ),
    ] {
        let r = c.call(name, args);
        assert_eq!(r["isError"], false, "{name}: {r}");
    }
    // Without terse text the text block stays JSON: the note is in `_meta` only.
    let r = c.call("barnhouse_repository_list", json!({}));
    assert_eq!(r["isError"], false, "{r}");
    let text = r["content"][0]["text"].as_str().unwrap();
    assert!(serde_json::from_str::<Value>(text).is_ok(), "{text}");
    assert!(!text.contains("note:"), "{text}");
    assert_eq!(
        r["_meta"]["barnhouse/deprecated"],
        "`barnhouse_repository_list` is deprecated; use `barnhouse_status`"
    );
    assert!(c.close().success());
}

/// Clients before `structuredContent` get JSON text, never a note line.
#[test]
fn old_names_keep_json_text_for_older_clients() {
    let (_tmp, root) = workspace();
    let mut c = Client::start(&root, &[]);
    c.request(
        "initialize",
        json!({ "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": { "name": "e2e", "version": "1" } }),
    );
    for (name, args) in [
        ("barnhouse_repository_list", json!({})),
        ("barnhouse_search_symbols", json!({ "query": "charge" })),
    ] {
        let r = c.call(name, args);
        assert_eq!(r["isError"], false, "{r}");
        assert!(r.get("structuredContent").is_none(), "{r}");
        let text = r["content"][0]["text"].as_str().unwrap();
        assert!(serde_json::from_str::<Value>(text).is_ok(), "{text}");
        assert!(!text.contains("note:"), "{text}");
        assert!(
            r["_meta"]["barnhouse/deprecated"]
                .as_str()
                .unwrap()
                .starts_with(&format!("`{name}` is deprecated")),
            "{r}"
        );
    }
    assert!(c.close().success());
}

/// Older clients read the slimmed JSON as text: the same value newer
/// clients get as `structuredContent` (ADR 0029).
#[test]
fn older_clients_get_the_slimmed_json_as_text() {
    let (_tmp, root) = workspace();
    let init = |c: &mut Client, version: &str| {
        c.request(
            "initialize",
            json!({ "protocolVersion": version, "capabilities": {}, "clientInfo": { "name": "e2e", "version": "1" } }),
        );
    };
    let mut old = Client::start(&root, &[]);
    init(&mut old, "2025-03-26");
    let mut new = Client::start(&root, &[]);
    init(&mut new, "2025-11-25");
    for (name, args, key) in [
        ("barnhouse_search", json!({ "query": "charge" }), "items"),
        (
            "barnhouse_trace",
            json!({ "targets": ["billing:src/charges.ts"] }),
            "steps",
        ),
        (
            "barnhouse_file_context",
            json!({ "path": "billing:src/audit.ts" }),
            "path",
        ),
    ] {
        let r = old.call(name, args.clone());
        assert_eq!(r["isError"], false, "{name}: {r}");
        assert!(r.get("structuredContent").is_none(), "{r}");
        let text = r["content"][0]["text"].as_str().unwrap();
        let json: Value =
            serde_json::from_str(text).unwrap_or_else(|e| panic!("{name}: {e}: {text}"));
        assert!(json.get(key).is_some(), "{name}: {json}");
        let modern = new.call(name, args);
        assert_eq!(modern["isError"], false, "{name}: {modern}");
        assert_ne!(
            modern["content"][0]["text"].as_str().unwrap(),
            text,
            "{name}: newer clients get terse text"
        );
        assert_eq!(json, modern["structuredContent"], "{name}");
    }
    assert!(old.close().success());
    assert!(new.close().success());
}
