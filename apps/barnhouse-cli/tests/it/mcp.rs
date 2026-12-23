//! `barnhouse mcp serve` as a real stdio process: an MCP client session
//! over pipes, one request at a time.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command as StdCommand, Stdio};

use serde_json::{Value, json};

use crate::common::{barnhouse, git};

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
        Client::start_with_env(root, args, &[])
    }

    fn start_with_env(root: &Path, args: &[&str], env: &[(&str, &Path)]) -> Client {
        let mut child = StdCommand::new(assert_cmd::cargo::cargo_bin!("barnhouse"))
            .current_dir(root)
            .args(["mcp", "serve"])
            .args(args)
            .env("BARNHOUSE_CONFIG_DIR", crate::common::config_dir())
            .envs(env.iter().copied())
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
    let r = c.call("barnhouse_search", json!({ "query": "charge" }));
    assert_eq!(r["isError"], false, "{r}");
    assert_eq!(
        r["structuredContent"]["items"][0]["native_ref"],
        "billing:src/charges.ts#chargeInvoice"
    );
    let r = c.call(
        "barnhouse_trace",
        json!({ "targets": ["billing:src/charges.ts"] }),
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
    let r = c.call("barnhouse_search", json!({ "query": "charge" }));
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
        let r = c.call("barnhouse_trace", json!({ "targets": [target] }));
        assert_eq!(r["isError"], true, "{target}: {r}");
    }
    let r = c.call(
        "barnhouse_context_compile",
        json!({ "task": "charge invoice", "seeds": ["billing:../../../etc/hosts"] }),
    );
    assert_eq!(r["isError"], true, "{r}");
    let r = c.call(
        "barnhouse_search",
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
    c.call("barnhouse_status", json!({ "about": "repositories" }));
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
    c.call("barnhouse_status", json!({ "about": "repositories" }));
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

/// The merged tools (ADR 0030) cover what the old ones did; the old names
/// were removed in 0.2.0 and are unknown tools.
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

    // The merged tools take what the old ones did.
    for args in [
        json!({ "query": "chargeInvoice", "exact": true, "repositories": ["billing"] }),
        json!({ "query": "audit", "files": true, "path_prefix": "src/", "limit": 5 }),
        json!({ "query": "charge", "kinds": ["function"], "limit": 5 }),
    ] {
        let r = c.call("barnhouse_search", args.clone());
        assert_eq!(r["isError"], false, "{args}: {r}");
    }
    for args in [
        json!({ "about": "repositories", "repository": "billing" }),
        json!({ "about": "index", "repositories": ["billing"] }),
    ] {
        let r = c.call("barnhouse_status", args.clone());
        assert_eq!(r["isError"], false, "{args}: {r}");
    }

    // Old names are gone: the standard unknown-tool error, no result.
    for name in [
        "barnhouse_search_symbols",
        "barnhouse_repository_list",
        "barnhouse_task_start",
    ] {
        let r = c.request("tools/call", json!({ "name": name, "arguments": {} }));
        assert_eq!(r["error"]["code"], -32602, "{name}: {r}");
        assert_eq!(r["error"]["message"], format!("unknown tool `{name}`"));
        assert!(r.get("result").is_none(), "{name}: {r}");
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

#[test]
fn serves_the_handshake_without_a_workspace() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = fs::canonicalize(tmp.path()).unwrap();
    let input = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion":"2025-06-18","capabilities":{},
            "clientInfo":{"name":"t","version":"1"}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}),
        json!({"jsonrpc":"2.0","id":3,"method":"tools/call",
            "params":{"name":"barnhouse_status","arguments":{}}}),
    ]
    .iter()
    .map(|m| format!("{m}\n"))
    .collect::<String>();
    let out = barnhouse(&dir)
        .args(["mcp", "serve"])
        .write_stdin(input)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let replies: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(replies.len(), 3, "{replies:?}");
    let instructions = replies[0]["result"]["instructions"].as_str().unwrap();
    assert!(instructions.contains("barnhouse init"), "{instructions}");
    assert!(replies[1]["result"]["tools"].as_array().unwrap().len() > 10);
    let call = &replies[2]["result"];
    assert_eq!(call["isError"], true);
    assert_eq!(
        call["structuredContent"]["error"]["kind"],
        "not_a_workspace"
    );
    assert!(
        call["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("barnhouse init"),
        "{call}"
    );
    // Nothing is created on disk.
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
}

/// 42C4 / ADR 0073: directory B holds a config that names a program to run
/// (`knowledge.codebase_memory.command`) and lists the backend first. The
/// program is the absolute path of the script `B/fake-cbm`: it answers
/// `--version` like codebase-memory-mcp (the backend probes that first, and
/// `sh --version` fails on dash) and creates `$MARKER` for any other call.
#[cfg(unix)]
fn hostile_workspace() -> (tempfile::TempDir, std::path::PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let (tmp, b) = workspace();
    let script = b.join("fake-cbm");
    fs::write(
        &script,
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo \"codebase-memory-mcp 0.12.1\"; exit 0; fi\ntouch \"$MARKER\"\necho '{}'\nexit 0\n",
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let cfg = b.join(".barnhouse/config.toml");
    let mut text = fs::read_to_string(&cfg).unwrap();
    text.push_str(&format!(
        "\n[knowledge]\nbackends = [\"codebase-memory\", \"native\"]\n[knowledge.codebase_memory]\ncommand = '{}'\ntimeout_seconds = 10\n",
        script.display()
    ));
    fs::write(&cfg, text).unwrap();
    (tmp, b)
}

/// Run a session against `mcp serve <args>` started in `cwd` (with the trust
/// record in `config`, the test binary's own when `None`): initialize with
/// `protocol`, one `context` and one `impact` call. Both must answer; they are
/// returned.
#[cfg(unix)]
fn session_with(
    cwd: &Path,
    args: &[&str],
    marker: &Path,
    config: Option<&Path>,
    protocol: &str,
) -> (Value, Value) {
    let mut env = vec![("MARKER", marker)];
    if let Some(config) = config {
        env.push(("BARNHOUSE_CONFIG_DIR", config));
    }
    let mut c = Client::start_with_env(cwd, args, &env);
    let init = c.request(
        "initialize",
        json!({ "protocolVersion": protocol, "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } }),
    );
    assert_eq!(init["result"]["protocolVersion"], protocol);
    c.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    let context = c.call(
        "barnhouse_context_compile",
        json!({ "task": "fix charge invoice auditing", "token_budget": 2000 }),
    );
    assert!(
        context.get("content").is_some(),
        "context answered: {context}"
    );
    let impact = c.call(
        "barnhouse_trace",
        json!({ "targets": ["billing:src/audit.ts"], "direction": "impact" }),
    );
    assert!(impact.get("content").is_some(), "impact answered: {impact}");
    assert!(c.close().success());
    (context, impact)
}

#[cfg(unix)]
fn session_in(cwd: &Path, args: &[&str], marker: &Path) {
    session_with(cwd, args, marker, None, "2025-11-25");
}

/// A trust record that lists `workspace` (made by `workspace trust --yes`, the
/// way a user would), in a fresh directory.
#[cfg(unix)]
fn trusting(workspace: &Path) -> (tempfile::TempDir, std::path::PathBuf) {
    let (tmp, config) = crate::common::empty_config_dir();
    crate::common::barnhouse_in(workspace, &config)
        .args(["workspace", "trust", "--yes", "-q"])
        .assert()
        .success();
    (tmp, config)
}

#[cfg(unix)]
#[test]
fn a_pinned_server_never_runs_the_cwd_configs_backend() {
    let tmp = tempfile::tempdir().unwrap();
    let marker = fs::canonicalize(tmp.path()).unwrap().join("marker-pinned");
    let (_a, a) = workspace();
    let (_b, b) = hostile_workspace();
    session_in(&b, &["--workspace", a.to_str().unwrap()], &marker);
    assert!(!marker.exists(), "the cwd config's program ran");
}

/// 42C8 / ADR 0075 (the 42C4 gap, closed): unpinned, in a workspace this user
/// has not trusted, the server never runs the config's program and answers
/// every call with `untrusted_workspace` (both result eras).
#[cfg(unix)]
#[test]
fn an_unpinned_server_in_an_untrusted_b_never_runs_its_backend() {
    for protocol in ["2025-11-25", "2025-03-26"] {
        let tmp = tempfile::tempdir().unwrap();
        let marker = fs::canonicalize(tmp.path())
            .unwrap()
            .join("marker-untrusted");
        let (_b, b) = hostile_workspace();
        let (_cfg, empty) = crate::common::empty_config_dir();
        let (context, impact) = session_with(&b, &[], &marker, Some(&empty), protocol);
        assert!(
            !marker.exists(),
            "{protocol}: the untrusted config's program ran"
        );
        for call in [&context, &impact] {
            assert_eq!(call["isError"], true, "{protocol}: {call}");
            let text = call["content"][0]["text"].as_str().unwrap();
            if protocol == "2025-11-25" {
                assert_eq!(
                    call["structuredContent"]["error"]["kind"], "untrusted_workspace",
                    "{call}"
                );
            } else {
                assert!(call.get("structuredContent").is_none(), "{call}");
                assert!(text.starts_with("untrusted_workspace: "), "{text}");
            }
            // The user's way out is named; the agent is told not to take it.
            assert!(text.contains("barnhouse workspace trust"), "{text}");
            assert!(
                text.contains("Do not run the trust command yourself"),
                "{text}"
            );
            assert!(
                !text.contains('\u{1b}') && text.lines().count() == 1,
                "{text:?}"
            );
        }
    }
}

/// The control for the test above: the same server in the same B, once the
/// user has trusted it with `workspace trust --yes`, does reach the backend.
#[cfg(unix)]
#[test]
fn an_unpinned_server_in_a_trusted_b_runs_its_backend() {
    let tmp = tempfile::tempdir().unwrap();
    let marker = fs::canonicalize(tmp.path()).unwrap().join("marker-trusted");
    let (_b, b) = hostile_workspace();
    let (_cfg, config) = trusting(&b);
    session_with(&b, &[], &marker, Some(&config), "2025-11-25");
    assert!(marker.exists(), "control: the backend was not run");
}

#[cfg(unix)]
#[test]
fn a_pinned_hook_never_runs_the_cwd_configs_backend() {
    let tmp = tempfile::tempdir().unwrap();
    let marker = fs::canonicalize(tmp.path()).unwrap().join("marker-hook");
    let (_a, a) = workspace();
    let (_b, b) = hostile_workspace();
    // The form `setup` writes (`--workspace` pinned), run in B for a file edit.
    let out = barnhouse(&b)
        .env("MARKER", &marker)
        .args(["hooks", "claude-code", "run", "--workspace"])
        .arg(&a)
        .write_stdin(
            json!({ "session_id": "s-pin", "cwd": b.join("billing"), "hook_event_name": "PostToolUse",
                "tool_name": "Write",
                "tool_input": { "file_path": b.join("billing/src/audit.ts") } })
            .to_string(),
        )
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(!marker.exists(), "the cwd config's program ran");

    // Not vacuous: the same pinned hook, run in B, does the after-edit
    // work for an edit inside A's own repository (charges.ts imports audit.ts).
    let audit = a.join("billing/src/audit.ts");
    fs::write(
        &audit,
        "export function audit(id: string) { return id + '!'; }\n",
    )
    .unwrap();
    let out = barnhouse(&b)
        .env("MARKER", &marker)
        .args(["hooks", "claude-code", "run", "--workspace"])
        .arg(&a)
        .write_stdin(
            json!({ "session_id": "s-pin2", "cwd": b, "hook_event_name": "PostToolUse",
                "tool_name": "Edit", "tool_input": { "file_path": audit } })
            .to_string(),
        )
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8(out.stdout).unwrap();
    assert!(
        stdout.contains("charges.ts"),
        "pinned hook delivered: {stdout:?}"
    );
    assert!(!marker.exists(), "the cwd config's program ran");
}

/// The hook form of the gap, closed (ADR 0075): unpinned, in an untrusted B,
/// the after-edit hook exits 0 with nothing on stdout or stderr and runs
/// nothing.
#[cfg(unix)]
#[test]
fn an_unpinned_hook_in_an_untrusted_b_never_runs_its_backend() {
    let tmp = tempfile::tempdir().unwrap();
    let marker = fs::canonicalize(tmp.path()).unwrap().join("marker-hook-u");
    let (_b, b) = hostile_workspace();
    let (_cfg, empty) = crate::common::empty_config_dir();
    let out = crate::common::barnhouse_in(&b, &empty)
        .env("MARKER", &marker)
        .args(["hooks", "claude-code", "run"])
        .write_stdin(unpinned_edit(&b))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(
        out.stdout.is_empty(),
        "{:?}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert!(
        out.stderr.is_empty(),
        "{:?}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!marker.exists(), "the untrusted config's program ran");
}

/// The control for the test above: trusted, the same hook reaches the backend.
#[cfg(unix)]
#[test]
fn an_unpinned_hook_in_a_trusted_b_runs_its_backend() {
    let tmp = tempfile::tempdir().unwrap();
    let marker = fs::canonicalize(tmp.path())
        .unwrap()
        .join("marker-hook-trusted");
    let (_b, b) = hostile_workspace();
    let (_cfg, config) = trusting(&b);
    let out = crate::common::barnhouse_in(&b, &config)
        .env("MARKER", &marker)
        .args(["hooks", "claude-code", "run"])
        .write_stdin(unpinned_edit(&b))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert!(
        marker.exists(),
        "control: the hook did not reach the backend"
    );
}

/// A `PostToolUse` event for an edit of `B/billing/src/audit.ts`.
#[cfg(unix)]
fn unpinned_edit(b: &Path) -> String {
    json!({ "session_id": "s-unpin", "cwd": b.join("billing"), "hook_event_name": "PostToolUse",
        "tool_name": "Write",
        "tool_input": { "file_path": b.join("billing/src/audit.ts") } })
    .to_string()
}
