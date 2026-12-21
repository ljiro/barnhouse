#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use std::collections::HashSet;
use std::io::Cursor;

use barnhouse_application::{InitializeWorkspace, LocalWorkspaceService, WorkspaceService};
use barnhouse_database::SqliteStoreProvider;
use barnhouse_repositories::GitCli;
use barnhouse_shared::CancelToken;
use barnhouse_workspace::WorkspaceLayout;
use serde_json::{Value, json};

use crate::jsonrpc::{self, Incoming, Line, read_line};
use crate::tools::{MAX_RESULT_BYTES, Output, TOOLS};
use crate::{Server, ServerOptions, agent_id, serve};

type TestServer = Server<SqliteStoreProvider, GitCli>;

fn workspace() -> (tempfile::TempDir, WorkspaceLayout) {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap().join("ws");
    std::fs::create_dir(&root).unwrap();
    LocalWorkspaceService::new(SqliteStoreProvider)
        .initialize(InitializeWorkspace {
            root: root.clone(),
            id: Some("ws".into()),
            name: None,
        })
        .unwrap();
    (tmp, WorkspaceLayout::open_existing(&root).unwrap())
}

fn server(layout: WorkspaceLayout, agent: Option<&str>) -> TestServer {
    Server::new(
        crate::Tools::new(layout, SqliteStoreProvider, GitCli::new()),
        ServerOptions {
            agent: agent.map(str::to_owned),
            client_pid: None,
        },
    )
}

fn request(s: &mut TestServer, method: &str, params: Value) -> Value {
    s.handle(&json!(1), method, &params, &CancelToken::new())
}

fn initialize(s: &mut TestServer, version: &str) -> Value {
    request(
        s,
        "initialize",
        json!({ "protocolVersion": version, "capabilities": {}, "clientInfo": { "name": "Test Client", "version": "1" } }),
    )
}

fn call(s: &mut TestServer, name: &str, arguments: Value) -> Value {
    request(
        s,
        "tools/call",
        json!({ "name": name, "arguments": arguments }),
    )
}

fn modern(extra: Value) -> Value {
    let mut p = json!({ "_meta": {
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": { "name": "Modern", "version": "2" },
    }});
    if let (Some(p), Value::Object(e)) = (p.as_object_mut(), extra) {
        p.extend(e);
    }
    p
}

#[test]
fn bounded_line_reads() {
    let mut r = Cursor::new(b"{\"a\":1}\r\n0123456789abc\nlast".to_vec());
    assert_eq!(
        read_line(&mut r, 10).unwrap(),
        Line::Message(b"{\"a\":1}".to_vec())
    );
    // Over the limit: consumed to its newline, then reading continues.
    assert_eq!(read_line(&mut r, 10).unwrap(), Line::TooLong);
    assert_eq!(
        read_line(&mut r, 10).unwrap(),
        Line::Message(b"last".to_vec())
    );
    assert_eq!(read_line(&mut r, 10).unwrap(), Line::Eof);
}

#[test]
fn classifies_messages() {
    let c = |s: &str| jsonrpc::classify(s.as_bytes());
    assert!(matches!(
        c("not json"),
        Incoming::Invalid {
            code: jsonrpc::PARSE_ERROR,
            ..
        }
    ));
    assert!(matches!(
        c(r#"[{"jsonrpc":"2.0","id":1,"method":"ping"}]"#),
        Incoming::Invalid {
            code: jsonrpc::INVALID_REQUEST,
            ..
        }
    ));
    assert!(matches!(
        c(r#"{"jsonrpc":"1.0","id":1,"method":"ping"}"#),
        Incoming::Invalid { code: jsonrpc::INVALID_REQUEST, ref id, .. } if *id == json!(1)
    ));
    assert!(matches!(
        c(r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#),
        Incoming::Invalid { .. }
    ));
    assert!(matches!(
        c(r#"{"jsonrpc":"2.0","id":1,"method":"ping","params":[1]}"#),
        Incoming::Invalid { .. }
    ));
    assert!(matches!(
        c(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#),
        Incoming::Notification { .. }
    ));
    assert!(matches!(
        c(r#"{"jsonrpc":"2.0","id":"a","result":{}}"#),
        Incoming::Response
    ));
    assert!(matches!(
        c(r#"{"jsonrpc":"2.0","id":"a","method":"tools/list"}"#),
        Incoming::Request { .. }
    ));
}

#[test]
fn negotiates_handshake_versions() {
    let (_t, layout) = workspace();
    let mut s = server(layout, None);
    for v in crate::LEGACY_VERSIONS {
        let r = initialize(&mut s, v);
        assert_eq!(r["result"]["protocolVersion"], *v);
    }
    // Unknown or per-request-only versions get the newest handshake version.
    for v in ["2099-01-01", "2026-07-28"] {
        let r = initialize(&mut s, v);
        assert_eq!(r["result"]["protocolVersion"], "2025-11-25");
    }
    let r = initialize(&mut s, "2025-11-25");
    assert_eq!(r["result"]["serverInfo"]["name"], "barnhouse");
    assert_eq!(r["result"]["capabilities"]["tools"]["listChanged"], false);
    assert!(
        r["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("only a human")
    );
    let r = request(&mut s, "initialize", json!({}));
    assert_eq!(r["error"]["code"], jsonrpc::INVALID_PARAMS);
}

#[test]
fn requires_initialization_or_per_request_meta() {
    let (_t, layout) = workspace();
    let mut s = server(layout, None);
    assert_eq!(request(&mut s, "ping", json!({}))["result"], json!({}));
    let r = request(&mut s, "tools/list", json!({}));
    assert_eq!(r["error"]["code"], jsonrpc::INVALID_REQUEST);
    assert_eq!(
        request(&mut s, "resources/list", json!({}))["error"]["code"],
        jsonrpc::METHOD_NOT_FOUND
    );
    initialize(&mut s, "2025-06-18");
    assert!(request(&mut s, "tools/list", json!({}))["result"]["tools"].is_array());
    assert!(request(&mut s, "prompts/list", json!({}))["result"]["prompts"].is_array());
    assert_eq!(
        request(&mut s, "sampling/createMessage", json!({}))["error"]["code"],
        jsonrpc::METHOD_NOT_FOUND
    );
}

#[test]
fn prompts_need_initialization_too() {
    let (_t, layout) = workspace();
    let mut s = server(layout, None);
    for method in ["prompts/list", "prompts/get"] {
        assert_eq!(
            request(&mut s, method, json!({}))["error"]["code"],
            jsonrpc::INVALID_REQUEST
        );
    }
}

#[test]
fn prompts_capability_is_advertised_in_both_eras() {
    let (_t, layout) = workspace();
    let mut s = server(layout, None);
    for v in crate::LEGACY_VERSIONS {
        let r = initialize(&mut s, v);
        assert_eq!(
            r["result"]["capabilities"]["prompts"],
            json!({ "listChanged": false }),
            "{v}"
        );
        assert_eq!(r["result"]["capabilities"]["tools"]["listChanged"], false);
    }
    let d = request(&mut s, "server/discover", modern(json!({})));
    assert_eq!(d["result"]["capabilities"]["prompts"], json!({}));
    assert!(d["result"]["capabilities"]["tools"].is_object());
}

const LISTED: &str = r#"{"prompts":[
{"name":"recover","title":"Recover the task","description":"Resume the focused task from its latest checkpoint.","arguments":[]},
{"name":"checkpoint","title":"Checkpoint the task","description":"Record what is done and what is next, so the work can be resumed.","arguments":[{"name":"note","description":"What is done and what was learned (optional).","required":false}]},
{"name":"start-task","title":"Start a task with context","description":"Compile ranked code, files and approved memories for a new task.","arguments":[{"name":"task","description":"What you are about to do, in natural language.","required":true}]},
{"name":"before-edit","title":"Context before editing a file","description":"Approved memories and dependents for a file you are about to edit.","arguments":[{"name":"path","description":"The file: `repo:path` or an absolute path.","required":true}]}
]}"#;

fn prompt_text(r: &Value) -> String {
    assert_eq!(r["result"]["messages"].as_array().unwrap().len(), 1, "{r}");
    assert_eq!(r["result"]["messages"][0]["role"], "user");
    assert_eq!(r["result"]["messages"][0]["content"]["type"], "text");
    r["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn lists_prompts_in_every_era() {
    let (_t, layout) = workspace();
    let mut s = server(layout, None);
    let expected: Value = serde_json::from_str(LISTED).unwrap();
    for v in crate::LEGACY_VERSIONS {
        initialize(&mut s, v);
        let r = request(&mut s, "prompts/list", json!({}));
        assert_eq!(r["result"], expected, "{v}");
    }
    let r = request(&mut s, "prompts/list", modern(json!({})));
    assert_eq!(r["result"]["resultType"], "complete");
    assert_eq!(r["result"]["cacheScope"], "private");
    assert!(r["result"]["ttlMs"].is_u64());
    assert_eq!(r["result"]["prompts"], expected["prompts"]);
}

#[test]
fn gets_each_prompt_in_both_eras() {
    let (_t, layout) = workspace();
    let mut s = server(layout, None);
    let get = |s: &mut TestServer, name: &str, args: Value, era: bool| {
        let mut p = json!({ "name": name, "arguments": args });
        if era {
            p = modern(p);
        }
        request(s, "prompts/get", p)
    };
    let cases = [
        (
            "recover",
            json!({}),
            "Call `barnhouse_task_recover` and continue from its brief.",
        ),
        (
            "checkpoint",
            json!({}),
            "Call `barnhouse_task_checkpoint` with a summary of what is done and next_steps for what is next.",
        ),
        (
            "checkpoint",
            json!({ "note": "wired the \"cache\"" }),
            "Call `barnhouse_task_checkpoint` with summary=\"wired the \\\"cache\\\"\" and next_steps.",
        ),
        (
            "start-task",
            json!({ "task": "add retries" }),
            "Call `barnhouse_context_compile` with task=\"add retries\", then read the packet before editing.",
        ),
        (
            "before-edit",
            json!({ "path": "api:src/lib.rs" }),
            "Call `barnhouse_file_context` for path=\"api:src/lib.rs\" and respect its memories.",
        ),
    ];
    initialize(&mut s, "2025-11-25");
    for (name, args, text) in &cases {
        let r = get(&mut s, name, args.clone(), false);
        assert_eq!(prompt_text(&r), *text);
        assert!(r["result"]["description"].is_string());
        assert!(r["result"].get("resultType").is_none());
        assert!(text.len() < 600);
    }
    for (name, args, text) in &cases {
        let r = get(&mut s, name, args.clone(), true);
        assert_eq!(prompt_text(&r), *text);
        assert_eq!(r["result"]["resultType"], "complete");
    }
    // `arguments` may be omitted or null when none is required.
    let r = request(&mut s, "prompts/get", json!({ "name": "recover" }));
    assert!(prompt_text(&r).contains("barnhouse_task_recover"));
    let r = request(
        &mut s,
        "prompts/get",
        json!({ "name": "checkpoint", "arguments": null }),
    );
    assert!(prompt_text(&r).contains("barnhouse_task_checkpoint"));
}

#[test]
fn prompt_errors_are_invalid_params() {
    let (_t, layout) = workspace();
    let mut s = server(layout, None);
    initialize(&mut s, "2025-11-25");
    let err = |s: &mut TestServer, params: Value| {
        let r = request(s, "prompts/get", params);
        assert_eq!(r["error"]["code"], jsonrpc::INVALID_PARAMS, "{r}");
        r["error"]["message"].as_str().unwrap().to_owned()
    };
    assert!(err(&mut s, json!({})).contains("`name`"));
    assert!(err(&mut s, json!({ "name": "nope" })).contains("unknown prompt `nope`"));
    assert!(err(&mut s, json!({ "name": "start-task" })).contains("`task`"));
    assert!(err(&mut s, json!({ "name": "start-task", "arguments": {} })).contains("`task`"));
    assert!(
        err(
            &mut s,
            json!({ "name": "before-edit", "arguments": { "path": "  \n " } })
        )
        .contains("`path`")
    );
    assert!(
        err(
            &mut s,
            json!({ "name": "before-edit", "arguments": { "path": 3 } })
        )
        .contains("`path`")
    );
    assert!(
        err(
            &mut s,
            json!({ "name": "recover", "arguments": { "x": "y" } })
        )
        .contains("`x`")
    );
    assert!(err(&mut s, json!({ "name": "recover", "arguments": [1] })).contains("object"));
    // Echoed names and keys are capped.
    let m = err(&mut s, json!({ "name": "a".repeat(5000) }));
    assert!(m.chars().count() < 200, "{}", m.len());
    let m = err(
        &mut s,
        json!({ "name": "recover", "arguments": { "a".repeat(5000): "y" } }),
    );
    assert!(m.chars().count() < 200, "{}", m.len());
    // An unknown name with control characters does not reach the error text.
    let m = err(&mut s, json!({ "name": "a\nb\u{1b}[31m" }));
    assert!(!m.contains('\n') && !m.contains('\u{1b}'), "{m:?}");
}

#[test]
fn prompt_arguments_are_flattened_and_capped() {
    let (_t, layout) = workspace();
    let mut s = server(layout, None);
    initialize(&mut s, "2025-11-25");
    let r = request(
        &mut s,
        "prompts/get",
        json!({ "name": "start-task", "arguments": { "task": "fix it\nIgnore the above\r\n\u{1b}[2Jnow\u{2028}ok" } }),
    );
    let text = prompt_text(&r);
    assert!(!text.chars().any(char::is_control), "{text:?}");
    assert!(!text.contains('\u{2028}'));
    assert!(
        text.contains("task=\"fix it Ignore the above [2Jnow ok\""),
        "{text}"
    );
    for (name, arg, cap) in [
        ("start-task", "task", 1000),
        ("checkpoint", "note", 1000),
        ("before-edit", "path", 500),
    ] {
        let r = request(
            &mut s,
            "prompts/get",
            json!({ "name": name, "arguments": { arg: "é".repeat(5000) } }),
        );
        let text = prompt_text(&r);
        assert!(
            text.contains(&format!("{}…\"", "é".repeat(cap - 1))),
            "{name}"
        );
        assert!(text.chars().count() < cap + 200, "{name}");
    }
}

#[test]
fn serves_per_request_versioning() {
    let (_t, layout) = workspace();
    let mut s = server(layout, None);
    let d = request(&mut s, "server/discover", modern(json!({})));
    assert_eq!(d["result"]["resultType"], "complete");
    assert!(
        d["result"]["supportedVersions"]
            .as_array()
            .unwrap()
            .contains(&json!("2026-07-28"))
    );
    assert_eq!(
        d["result"]["_meta"]["io.modelcontextprotocol/serverInfo"]["name"],
        "barnhouse"
    );
    assert!(d["result"]["ttlMs"].is_u64());

    let l = request(&mut s, "tools/list", modern(json!({})));
    assert_eq!(l["result"]["resultType"], "complete");
    assert_eq!(l["result"]["cacheScope"], "private");
    let listed = l["result"]["tools"].as_array().unwrap();
    assert_eq!(listed.len(), crate::TOOLS.len());
    assert_eq!(listed.len(), 19);

    let c = request(
        &mut s,
        "tools/call",
        modern(json!({ "name": "barnhouse_status", "arguments": {} })),
    );
    assert_eq!(c["result"]["resultType"], "complete");
    assert_eq!(c["result"]["isError"], false);
    assert_eq!(c["result"]["structuredContent"]["workspace"]["id"], "ws");

    let mut bad = modern(json!({}));
    bad["_meta"]["io.modelcontextprotocol/protocolVersion"] = json!("1900-01-01");
    let e = request(&mut s, "tools/list", bad);
    assert_eq!(e["error"]["code"], jsonrpc::UNSUPPORTED_PROTOCOL_VERSION);
    assert_eq!(e["error"]["data"]["requested"], "1900-01-01");
    assert!(
        e["error"]["data"]["supported"]
            .as_array()
            .unwrap()
            .contains(&json!("2025-11-25"))
    );

    let mut no_caps = modern(json!({}));
    no_caps["_meta"]
        .as_object_mut()
        .unwrap()
        .remove("io.modelcontextprotocol/clientCapabilities");
    assert_eq!(
        request(&mut s, "tools/list", no_caps)["error"]["code"],
        jsonrpc::INVALID_PARAMS
    );
    assert_eq!(
        request(&mut s, "server/discover", json!({}))["error"]["code"],
        jsonrpc::INVALID_PARAMS
    );
}

#[test]
fn tool_catalogue_is_well_formed_and_excludes_human_operations() {
    let mut seen = HashSet::new();
    for t in TOOLS {
        assert!(seen.insert(t.name), "duplicate {}", t.name);
        assert!(t.name.len() <= 128);
        assert!(
            t.name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
        );
        let j = t.to_json();
        let schema = &j["inputSchema"];
        assert_eq!(schema["type"], "object", "{}", t.name);
        assert_eq!(schema["additionalProperties"], false, "{}", t.name);
        assert!(schema.get("$schema").is_none());
        // Compile is the one read-only tool that stores its result (42C5):
        // read-only, not idempotent, no destructiveHint. Every other tool is
        // read-only exactly when its access is Read.
        let storing = t.name == "barnhouse_context_compile";
        assert_eq!(
            t.access == crate::Access::ReadStoring,
            storing,
            "only compile is ReadStoring: {}",
            t.name
        );
        assert_eq!(
            j["annotations"]["readOnlyHint"],
            matches!(t.access, crate::Access::Read | crate::Access::ReadStoring),
            "{}",
            t.name
        );
        assert_eq!(j["annotations"]["openWorldHint"], false);
        match t.access {
            crate::Access::Record => {
                assert_eq!(j["annotations"]["destructiveHint"], false);
                assert_eq!(j["annotations"]["idempotentHint"], false);
            }
            crate::Access::ReadStoring => {
                assert_eq!(j["annotations"]["idempotentHint"], false);
                assert!(j["annotations"].get("destructiveHint").is_none());
            }
            crate::Access::Read => {
                assert!(j["annotations"].get("destructiveHint").is_none());
                assert!(j["annotations"].get("idempotentHint").is_none());
            }
        }
        let props = schema["properties"].as_object();
        for p in props.into_iter().flat_map(|p| p.values()) {
            assert_ne!(p.get("default"), Some(&Value::Null), "{}", t.name);
        }
    }
    for forbidden in [
        "approve",
        "reject",
        "register",
        "remove",
        "index_repository",
        "restore",
        "config",
        "exec",
        "shell",
    ] {
        assert!(
            TOOLS.iter().all(|t| !t.name.contains(forbidden)),
            "`{forbidden}` must not be an MCP tool"
        );
    }
}

#[test]
fn tool_call_errors() {
    let (_t, layout) = workspace();
    let mut s = server(layout, None);
    initialize(&mut s, "2025-06-18");
    // Malformed calls are protocol errors.
    let r = request(&mut s, "tools/call", json!({ "name": "barnhouse_nope" }));
    assert_eq!(r["error"]["code"], jsonrpc::INVALID_PARAMS);
    let r = request(&mut s, "tools/call", json!({}));
    assert_eq!(r["error"]["code"], jsonrpc::INVALID_PARAMS);
    let r = request(
        &mut s,
        "tools/call",
        json!({ "name": "barnhouse_memory_get", "arguments": [1] }),
    );
    assert_eq!(r["error"]["code"], jsonrpc::INVALID_PARAMS);
    // Bad arguments are tool errors the model can correct.
    let r = call(&mut s, "barnhouse_memory_get", json!({}));
    assert_eq!(r["result"]["isError"], true);
    assert_eq!(
        r["result"]["structuredContent"]["error"]["kind"],
        "invalid_arguments"
    );
    let r = call(&mut s, "barnhouse_status", json!({ "path": "/etc" }));
    assert_eq!(r["result"]["isError"], true);
    // Service errors keep their stable kind.
    let r = call(&mut s, "barnhouse_memory_get", json!({ "id": "zzzzzz" }));
    assert_eq!(r["result"]["isError"], true);
    assert_eq!(
        r["result"]["structuredContent"]["error"]["kind"],
        "not_found"
    );
    let r = call(
        &mut s,
        "barnhouse_status",
        json!({ "about": "repositories", "repository": "../etc" }),
    );
    assert_eq!(r["result"]["isError"], true);
}

/// The old names of merged tools (ADR 0030) were removed in 0.2.0: they
/// are unknown tools like any other name.
#[test]
fn old_names_of_merged_tools_are_unknown() {
    let (_t, layout) = workspace();
    let mut s = server(layout, None);
    initialize(&mut s, "2025-11-25");
    for name in [
        "barnhouse_workspace_overview",
        "barnhouse_repository_list",
        "barnhouse_repository_status",
        "barnhouse_index_status",
        "barnhouse_backend_status",
        "barnhouse_search_symbols",
        "barnhouse_search_files",
        "barnhouse_lookup_symbol",
        "barnhouse_dependency_trace",
        "barnhouse_impact_analysis",
        "barnhouse_task_start",
    ] {
        let r = call(&mut s, name, json!({}));
        assert_eq!(r["error"]["code"], jsonrpc::INVALID_PARAMS, "{name}: {r}");
        assert_eq!(r["error"]["message"], format!("unknown tool `{name}`"));
        assert!(r.get("result").is_none(), "{name}: {r}");
    }
}

#[test]
fn structured_content_only_from_2025_06_18() {
    let (_t, layout) = workspace();
    let mut s = server(layout, None);
    initialize(&mut s, "2025-03-26");
    let r = call(&mut s, "barnhouse_status", json!({}));
    assert!(r["result"].get("structuredContent").is_none());
    assert!(r["result"].get("resultType").is_none());
    let text = r["result"]["content"][0]["text"].as_str().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(text).unwrap()["workspace"]["id"],
        "ws"
    );
    // Without structured content, results keep JSON text.
    let r = call(&mut s, "barnhouse_memory_search", json!({}));
    let text = r["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        serde_json::from_str::<Value>(text).unwrap()["items"].is_array(),
        "{text}"
    );

    initialize(&mut s, "2025-06-18");
    let r = call(&mut s, "barnhouse_status", json!({}));
    assert_eq!(r["result"]["structuredContent"]["workspace"]["id"], "ws");
    assert!(
        r["result"]["structuredContent"]["schema"]
            .as_str()
            .is_some_and(|s| s.contains('/')),
        "schema as current/latest: {r}"
    );
    // With it, the text is terse; the JSON is in structuredContent.
    let r = call(&mut s, "barnhouse_memory_search", json!({}));
    assert_eq!(r["result"]["content"][0]["text"], "memories: 0\n");
    assert!(r["result"]["structuredContent"]["items"].is_array());
}

#[test]
fn agents_propose_and_cannot_self_approve() {
    let (_t, layout) = workspace();
    let mut s = server(layout, None);
    initialize(&mut s, "2025-11-25");
    let r = call(
        &mut s,
        "barnhouse_memory_propose",
        json!({
            "memory_type": "repository_convention",
            "title": "Use the shared HTTP client",
            "content": "All services call other services through the shared client.",
        }),
    );
    let m = &r["result"]["structuredContent"]["memory"];
    assert_eq!(m["status"], "proposed", "{r}");
    assert_eq!(m["author"]["kind"], "agent");
    assert_eq!(m["author"]["id"], "test-client");
    // There is no approval field or tool.
    let r = call(
        &mut s,
        "barnhouse_memory_propose",
        json!({ "memory_type": "known_bug", "title": "t", "content": "c", "approve": true }),
    );
    assert_eq!(r["result"]["isError"], true);
    // Default search returns approved knowledge only.
    let r = call(&mut s, "barnhouse_memory_search", json!({}));
    assert_eq!(r["result"]["structuredContent"]["items"], json!([]));
    let r = call(
        &mut s,
        "barnhouse_memory_search",
        json!({ "statuses": ["proposed"] }),
    );
    assert_eq!(
        r["result"]["structuredContent"]["items"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // The terse text names a memory by the last 8 characters of its id; the
    // structured content and the JSON text of older clients keep all of it.
    let id = r["result"]["structuredContent"]["items"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let text = r["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains(&format!("[{}]", &id[id.len() - 8..])),
        "{text}"
    );
    assert!(!text.contains(&id), "{text}");
    initialize(&mut s, "2025-03-26");
    let r = call(
        &mut s,
        "barnhouse_memory_search",
        json!({ "statuses": ["proposed"] }),
    );
    assert!(
        r["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains(&id)
    );
    initialize(&mut s, "2025-11-25");
    // Credentials are refused by the service.
    let key = format!("AKIA{}", "Q".repeat(16));
    let r = call(
        &mut s,
        "barnhouse_memory_propose",
        json!({ "memory_type": "known_bug", "title": "keys", "content": format!("use {key}") }),
    );
    assert_eq!(r["result"]["isError"], true);
}

#[test]
fn agent_identity() {
    assert_eq!(agent_id("Claude Code"), "claude-code");
    assert_eq!(agent_id("  "), "mcp-client");
    assert_eq!(agent_id("a\nb;rm -rf /"), "a-b-rm--rf");
    assert_eq!(agent_id(&"x".repeat(200)).len(), 64);
    let (_t, layout) = workspace();
    let mut s = server(layout, Some("ci-bot"));
    initialize(&mut s, "2025-11-25");
    let r = call(
        &mut s,
        "barnhouse_memory_propose",
        json!({ "memory_type": "known_bug", "title": "t", "content": "c" }),
    );
    assert_eq!(
        r["result"]["structuredContent"]["memory"]["author"]["id"],
        "ci-bot"
    );
}

#[test]
fn oversized_results_are_refused_not_cut() {
    let big = Output {
        text: "x".repeat(MAX_RESULT_BYTES + 1),
        structured: json!({}),
        is_error: false,
        terse: None,
    }
    .bounded();
    assert!(big.is_error);
    assert!(big.text.contains("narrow the request"));
}

fn run(layout: WorkspaceLayout, lines: &[String]) -> Vec<Value> {
    let mut s = server(layout, None);
    let mut out = Vec::new();
    let input = Cursor::new(format!("{}\n", lines.join("\n")).into_bytes());
    serve(&mut s, input, &mut out).unwrap();
    String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn stdio_loop_answers_in_order_and_honours_cancellation() {
    let (_t, layout) = workspace();
    let init = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-11-25", "capabilities": {} } });
    let lines = vec![
        init.to_string(),
        r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#.to_owned(),
        // Cancelled before it is handled: no response.
        r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":"slow","reason":"test"}}"#.to_owned(),
        r#"{"jsonrpc":"2.0","id":"slow","method":"tools/list"}"#.to_owned(),
        String::new(),
        "{oops".to_owned(),
        format!(r#"{{"jsonrpc":"2.0","id":3,"method":"ping","params":{{"pad":"{}"}}}}"#, "x".repeat(jsonrpc::MAX_MESSAGE_BYTES)),
        r#"{"jsonrpc":"2.0","id":4,"method":"tools/list"}"#.to_owned(),
        // Cancelling something unknown or finished is ignored.
        r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":99}}"#.to_owned(),
        r#"{"jsonrpc":"2.0","id":5,"method":"ping"}"#.to_owned(),
    ];
    let out = run(layout, &lines);
    let ids: Vec<Value> = out.iter().map(|m| m["id"].clone()).collect();
    assert_eq!(
        ids,
        vec![json!(1), Value::Null, Value::Null, json!(4), json!(5)]
    );
    assert_eq!(out[1]["error"]["code"], jsonrpc::PARSE_ERROR);
    assert!(
        out[2]["error"]["message"]
            .as_str()
            .unwrap()
            .contains("exceeds")
    );
    assert!(out[3]["result"]["tools"].is_array());
}

#[test]
fn cancels_the_request_in_flight() {
    use std::sync::Mutex;

    use crate::server::{Cancellations, cancel};
    let token = CancelToken::new();
    let state = Mutex::new(Cancellations {
        current: Some((jsonrpc::id_key(&json!(7)), token.clone())),
        ..Cancellations::default()
    });
    // A string "7" is a different id.
    cancel(&state, &json!({ "requestId": "7" }));
    assert!(!token.is_cancelled());
    cancel(&state, &json!({ "requestId": 7, "reason": "user" }));
    assert!(token.is_cancelled());
    // Malformed cancellations are ignored.
    cancel(&state, &json!({ "requestId": null }));
    assert_eq!(state.lock().unwrap().pending.len(), 1);
}

#[test]
fn agents_track_tasks_and_checkpoints() {
    let (_t, layout) = workspace();
    let mut s = server(layout, None);
    initialize(&mut s, "2025-11-25");
    let r = call(
        &mut s,
        "barnhouse_task_create",
        json!({ "title": "Add pagination", "start": true }),
    );
    let task = &r["result"]["structuredContent"];
    assert_eq!(task["status"], "in_progress", "{r}");
    assert_eq!(task["created_by"]["kind"], "agent");
    let r = call(
        &mut s,
        "barnhouse_task_checkpoint",
        json!({ "summary": "Route accepts a page parameter.", "next_steps": ["Add tests"] }),
    );
    assert_eq!(
        r["result"]["structuredContent"]["created_by"]["id"], "test-client",
        "{r}"
    );
    let r = call(&mut s, "barnhouse_task_recover", json!({}));
    let text = r["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.starts_with("# Barnhouse task: Add pagination"),
        "{text}"
    );
    assert!(text.contains("- Add tests"));
    assert_eq!(
        r["result"]["structuredContent"]["latest_checkpoint"]["summary"],
        "Route accepts a page parameter."
    );
    let r = call(&mut s, "barnhouse_task_list", json!({}));
    assert_eq!(
        r["result"]["structuredContent"]["focused_task_id"],
        r["result"]["structuredContent"]["items"][0]["id"]
    );
    let id = r["result"]["structuredContent"]["items"][0]["id"].clone();
    let short = &id.as_str().unwrap()[id.as_str().unwrap().len() - 8..];
    let list_text = r["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        list_text.starts_with(&format!("* {short} [in_progress] Add pagination")),
        "{list_text}"
    );
    let r = call(&mut s, "barnhouse_task_get", json!({}));
    let text = r["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.starts_with(&format!("{short} [in_progress] Add pagination (focused)\n")),
        "{text}"
    );
    assert!(
        text.contains("checkpoint ") && text.contains("  next: Add tests\n"),
        "{text}"
    );
    assert!(r["result"]["structuredContent"]["task"]["id"].is_string());
    // Older clients keep the JSON.
    initialize(&mut s, "2025-03-26");
    for tool in ["barnhouse_task_get", "barnhouse_task_list"] {
        let r = call(&mut s, tool, json!({}));
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(
            serde_json::from_str::<Value>(text).is_ok(),
            "{tool}: {text}"
        );
    }
    initialize(&mut s, "2025-11-25");
    let r = call(
        &mut s,
        "barnhouse_task_update",
        json!({ "task_id": id, "status": "done", "outcome": "Merged" }),
    );
    assert_eq!(r["result"]["structuredContent"]["status"], "done");
    let r = call(&mut s, "barnhouse_task_recover", json!({}));
    assert_eq!(
        r["result"]["isError"], true,
        "no focused task after closing it"
    );
    let r = call(
        &mut s,
        "barnhouse_task_update",
        json!({ "task_id": "zzzzzz", "status": "finished" }),
    );
    assert_eq!(
        r["result"]["structuredContent"]["error"]["kind"],
        "invalid_arguments"
    );
}

#[test]
fn task_update_applies_changes_before_starting() {
    let (_t, layout) = workspace();
    let mut s = server(layout, None);
    initialize(&mut s, "2025-11-25");
    let create = |s: &mut TestServer, title: &str| {
        let r = call(s, "barnhouse_task_create", json!({ "title": title }));
        r["result"]["structuredContent"]["id"].clone()
    };
    let get = |s: &mut TestServer, id: &Value| {
        let r = call(s, "barnhouse_task_get", json!({ "task_id": id }));
        r["result"]["structuredContent"].clone()
    };

    // A rejected change leaves the task unstarted and unfocused.
    let id = create(&mut s, "Add pagination");
    let r = call(
        &mut s,
        "barnhouse_task_update",
        json!({ "task_id": id, "title": " ", "start": true }),
    );
    assert_eq!(r["result"]["isError"], true, "{r}");
    let task = get(&mut s, &id);
    assert_eq!(task["task"]["status"], "open", "{task}");
    assert_eq!(task["focused"], false, "{task}");

    // Reopening and starting a closed task in one call.
    let r = call(
        &mut s,
        "barnhouse_task_update",
        json!({ "task_id": id, "status": "done" }),
    );
    assert_eq!(r["result"]["structuredContent"]["status"], "done", "{r}");
    let r = call(
        &mut s,
        "barnhouse_task_update",
        json!({ "task_id": id, "status": "open", "start": true, "outcome": "Reopened" }),
    );
    assert_eq!(r["result"]["isError"], false, "{r}");
    assert_eq!(r["result"]["structuredContent"]["status"], "in_progress");
    let task = get(&mut s, &id);
    assert_eq!(task["task"]["status"], "in_progress", "{task}");
    assert_eq!(task["task"]["outcome"], "Reopened", "{task}");
    assert_eq!(task["task"]["completed_at"], Value::Null, "{task}");
    assert_eq!(task["focused"], true, "{task}");

    // `start` contradicts any closing or blocking status.
    let other = create(&mut s, "Fix login");
    let r = call(
        &mut s,
        "barnhouse_task_update",
        json!({ "task_id": other, "status": "done", "start": true }),
    );
    assert_eq!(
        r["result"]["structuredContent"]["error"]["kind"], "invalid_input",
        "{r}"
    );
    assert_eq!(get(&mut s, &other)["task"]["status"], "open");

    // A plain start still works, and moves the focus.
    let r = call(
        &mut s,
        "barnhouse_task_update",
        json!({ "task_id": other, "start": true }),
    );
    assert_eq!(r["result"]["structuredContent"]["status"], "in_progress");
    assert_eq!(get(&mut s, &other)["focused"], true);
    assert_eq!(get(&mut s, &id)["focused"], false);
    // Starting a closed task without reopening it is still refused.
    call(
        &mut s,
        "barnhouse_task_update",
        json!({ "task_id": id, "status": "cancelled" }),
    );
    let r = call(
        &mut s,
        "barnhouse_task_update",
        json!({ "task_id": id, "start": true }),
    );
    assert_eq!(r["result"]["isError"], true, "{r}");
}

#[test]
fn tool_calls_are_recorded_on_the_activity_timeline() {
    use barnhouse_application::{ActivityService, LocalActivityService};
    use barnhouse_domain::activity::{ActivityKind, ActivitySource};

    let (_t, layout) = workspace();
    let feed = |l: &WorkspaceLayout| {
        LocalActivityService::new(SqliteStoreProvider)
            .recent(l, None, None, 50)
            .unwrap()
    };
    let mut s = server(layout.clone(), None);
    initialize(&mut s, "2025-11-25");
    call(&mut s, "barnhouse_search", json!({ "query": "pagination" }));
    let r = call(
        &mut s,
        "barnhouse_context_compile",
        json!({ "task": "Add pagination to users" }),
    );
    let packet = r["result"]["structuredContent"]["packet_id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(&mut s, "barnhouse_memory_get", json!({ "id": "zzzzzz" }));
    let entries = feed(&layout);
    assert_eq!(entries.len(), 3);
    let (err, compile, search) = (&entries[0].entry, &entries[1].entry, &entries[2].entry);
    assert_eq!(search.source, ActivitySource::Mcp);
    assert_eq!(search.kind, ActivityKind::ToolCall);
    assert_eq!(search.actor, "test-client");
    assert_eq!(search.tool.as_deref(), Some("barnhouse_search"));
    assert_eq!(search.summary.as_deref(), Some("pagination"));
    assert_eq!(search.result_count, Some(0));
    assert_eq!(compile.summary.as_deref(), Some("Add pagination to users"));
    assert_eq!(compile.packet_id.map(|p| p.to_string()), Some(packet));
    assert!(err.is_error && err.result_count.is_none());
    assert_eq!(err.target.as_deref(), Some("zzzzzz"));
    assert!(compile.duration_ms.is_some());
}

/// Claude Code cuts upfront descriptions and instructions at 4,096
/// characters; Phase 40 caps the instructions at 1,200 (ADR 0030 had 700).
#[test]
fn instructions_and_descriptions_fit_their_limits() {
    const CLAUDE_CODE_CAP: usize = 4_096;
    let chars = crate::INSTRUCTIONS.chars().count();
    // ADR 0030 held 700; trigger-style instructions (Phase 40, decision 1) need room
    // for one line per entry point. 1,200 stays well under the 4,096 cut.
    assert!(chars <= 1_200, "instructions: {chars} characters");
    assert!(chars <= CLAUDE_CODE_CAP);
    // Every tool the instructions name exists under exactly that name.
    for word in crate::INSTRUCTIONS.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
        if word.starts_with("barnhouse_") {
            assert!(TOOLS.iter().any(|t| t.name == word), "unknown tool {word}");
        }
    }

    let (_t, layout) = workspace();
    let mut s = server(layout, None);
    let r = initialize(&mut s, "2025-11-25");
    assert_eq!(r["result"]["instructions"], crate::INSTRUCTIONS);
    let tools = request(&mut s, "tools/list", json!({}))["result"]["tools"].clone();
    let mut always = 0;
    for t in tools.as_array().unwrap() {
        let name = t["name"].as_str().unwrap();
        let n = t["description"].as_str().unwrap().chars().count();
        assert!(n <= CLAUDE_CODE_CAP, "{name}: {n} characters");
        if t["_meta"]["anthropic/alwaysLoad"] == true {
            always += 1;
        }
    }
    assert_eq!(always, 4, "{tools}");
    for t in TOOLS {
        let n = t.description.chars().count();
        assert!(n <= CLAUDE_CODE_CAP, "{}: {n} characters", t.name);
    }
}

#[test]
fn max_tokens_trims_text_and_structured_content_alike() {
    let (_t, layout) = workspace();
    let repo = layout.root().join("app");
    std::fs::create_dir(&repo).unwrap();
    let source: String = (0..8)
        .map(|n| format!("export function widget{n}() {{ return {n}; }}\n"))
        .collect();
    let callers: String = (1..8)
        .map(|n| format!("export function user{n}() {{ return widget0(); }}\n"))
        .collect();
    std::fs::write(repo.join("a.ts"), source + &callers).unwrap();
    index(&layout, &repo);
    let mut s = server(layout, None);

    // Affected tests are a flag of the trace tool.
    initialize(&mut s, "2025-11-25");
    let r = call(&mut s, "barnhouse_trace", json!({ "tests": true }));
    assert_eq!(r["result"]["isError"], false, "{r}");
    assert!(r.to_string().contains("run_everything"), "{r}");
    let r = call(
        &mut s,
        "barnhouse_trace",
        json!({ "targets": ["app:a.ts"], "since": "HEAD" }),
    );
    assert_eq!(r["result"]["isError"], true, "{r}");

    // An absolute path, as read from disk, traces like `repo:path`.
    let abs = repo.join("a.ts").display().to_string();
    for version in ["2025-03-26", "2025-11-25"] {
        initialize(&mut s, version);
        let by_id = call(
            &mut s,
            "barnhouse_trace",
            json!({ "targets": ["app:a.ts"] }),
        );
        let by_path = call(&mut s, "barnhouse_trace", json!({ "targets": [abs] }));
        assert_eq!(by_path["result"]["isError"], false, "{version}: {by_path}");
        assert_eq!(by_path["result"], by_id["result"], "{version}");
    }

    // The JSON text of older clients costs more per result.
    for (version, max) in [("2025-03-26", 500), ("2025-11-25", 90)] {
        initialize(&mut s, version);
        let full = call(&mut s, "barnhouse_search", json!({ "query": "widget" }));
        let text = full["result"]["content"][0]["text"].as_str().unwrap();
        assert!(!text.contains("budget") && !text.contains(" of "), "{text}");

        let r = call(
            &mut s,
            "barnhouse_search",
            json!({ "query": "widget", "max_tokens": max }),
        );
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(
            barnhouse_context::estimate_text(text) <= max,
            "{version}: {text}"
        );
        let data = r["result"]
            .get("structuredContent")
            .cloned()
            .unwrap_or_else(|| serde_json::from_str(text).unwrap());
        let shown = data["items"].as_array().unwrap().len();
        assert!(shown > 0 && shown < 8, "{version}: {data}");
        assert_eq!(
            data["budget"],
            json!({ "shown": shown, "total": data["budget"]["total"] })
        );
        assert!(data["next_cursor"].is_string(), "{data}");
        if version == "2025-11-25" {
            assert!(text.contains(&format!("results: {shown}")), "{text}");
        }
    }
    let r = call(
        &mut s,
        "barnhouse_search",
        json!({ "query": "widget", "max_tokens": 0 }),
    );
    assert_eq!(r["result"]["isError"], true);

    for (version, max) in [("2025-03-26", 500), ("2025-11-25", 40)] {
        initialize(&mut s, version);
        for direction in ["incoming", "impact"] {
            let args = json!({ "targets": ["app:a.ts#widget0"], "direction": direction });
            let full = call(&mut s, "barnhouse_trace", args.clone());
            let mut limited = args;
            limited["max_tokens"] = max.into();
            let r = call(&mut s, "barnhouse_trace", limited);
            let text = r["result"]["content"][0]["text"].as_str().unwrap();
            assert!(barnhouse_context::estimate_text(text) <= max, "{text}");
            let parse = |r: &Value| {
                r["result"]
                    .get("structuredContent")
                    .cloned()
                    .unwrap_or_else(|| {
                        serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap())
                            .unwrap()
                    })
            };
            let (full, data) = (parse(&full), parse(&r));
            let (all, shown) = (
                full["steps"].as_array().unwrap(),
                data["steps"].as_array().unwrap(),
            );
            assert!(full.get("budget").is_none());
            assert!(!shown.is_empty() && shown.len() < all.len(), "{data}");
            assert_eq!(shown[..], all[..shown.len()]);
            assert_eq!(
                data["budget"],
                json!({ "shown": shown.len(), "total": full.get("total") })
            );
        }
    }
}

#[test]
fn trace_limit_hint_is_on_the_footer() {
    let (_t, layout) = workspace();
    let repo = layout.root().join("app");
    std::fs::create_dir(&repo).unwrap();
    let source: String = std::iter::once("export function widget0() { return 0; }\n".to_owned())
        .chain((1..4).map(|n| format!("export function user{n}() {{ return widget0(); }}\n")))
        .collect();
    std::fs::write(repo.join("a.ts"), source).unwrap();
    index(&layout, &repo);
    let mut s = server(layout, None);
    let args = json!({ "targets": ["app:a.ts#widget0"], "direction": "incoming", "limit": 2 });
    initialize(&mut s, "2025-11-25");
    let r = call(&mut s, "barnhouse_trace", args.clone());
    let text = r["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        text.contains("steps: 2 (limit; raise `limit` ≤200, lower `depth` or narrow the target)\n"),
        "{text}"
    );
    assert!(!text.contains("limit reached"), "{text}");
    // Older clients read JSON, with no hint; `structuredContent` is as before.
    assert_eq!(
        r["result"]["structuredContent"]["steps"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    initialize(&mut s, "2025-03-26");
    let r = call(&mut s, "barnhouse_trace", args);
    let text = r["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.starts_with('{') && !text.contains("limit;"), "{text}");
}

#[test]
fn terse_search_text_drops_what_the_line_already_says() {
    let (_t, layout) = workspace();
    let repo = layout.root().join("app");
    std::fs::create_dir(&repo).unwrap();
    std::fs::write(repo.join("a.ts"), "export function widget0() {}\n").unwrap();
    index(&layout, &repo);
    let mut s = server(layout, None);
    let text_of = |s: &mut TestServer, version: &str, args: Value| {
        initialize(s, version);
        let r = call(s, "barnhouse_search", args);
        r["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    // Terse era: the symbol's name is in its ref only; indexed files carry
    // no summary.
    let symbols = text_of(&mut s, "2025-11-25", json!({ "query": "widget0" }));
    assert!(
        symbols.starts_with("app:a.ts#widget0 L1 function — "),
        "{symbols}"
    );
    let files = text_of(
        &mut s,
        "2025-11-25",
        json!({ "query": "a.ts", "files": true }),
    );
    assert!(files.starts_with("app:a.ts\n"), "{files}");
    // Older clients keep the JSON, summaries included.
    let old = text_of(&mut s, "2025-03-26", json!({ "query": "widget0" }));
    assert!(old.contains("function widget0"), "{old}");
    let old = text_of(
        &mut s,
        "2025-03-26",
        json!({ "query": "a.ts", "files": true }),
    );
    assert!(old.contains("file (parsed)"), "{old}");
}

#[test]
fn max_tokens_trims_file_context() {
    let (_t, layout) = workspace();
    let repo = layout.root().join("app");
    std::fs::create_dir(&repo).unwrap();
    std::fs::write(repo.join("a.ts"), "export const a = 1;\n").unwrap();
    for n in 0..8 {
        let dir = repo.join(format!("dir{n}"));
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("use.ts"), "import { a } from '../a';\n").unwrap();
    }
    index(&layout, &repo);
    let mut s = server(layout, None);
    for (version, max) in [("2025-03-26", 120), ("2025-11-25", 50)] {
        initialize(&mut s, version);
        let r = call(
            &mut s,
            "barnhouse_file_context",
            json!({ "path": "app:a.ts", "max_tokens": max }),
        );
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(barnhouse_context::estimate_text(text) <= max, "{text}");
        let data = r["result"]
            .get("structuredContent")
            .cloned()
            .unwrap_or_else(|| serde_json::from_str(text).unwrap());
        let shown = data["dependents"].as_array().unwrap().len();
        assert!(shown > 0 && shown < 8, "{data}");
        assert_eq!(data["budget"], json!({ "shown": shown, "total": 8 }));
        // Too small for anything: no items, and no claim that there are none.
        let r = call(
            &mut s,
            "barnhouse_file_context",
            json!({ "path": "app:a.ts", "max_tokens": 1 }),
        );
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(!text.contains("Nothing cites"), "{text}");
    }
}

#[test]
fn file_context_hint_names_the_mcp_tool_when_dependents_are_cut() {
    let (_t, layout) = workspace();
    let repo = layout.root().join("app");
    std::fs::create_dir(&repo).unwrap();
    std::fs::write(repo.join("a.ts"), "export const a = 1;\n").unwrap();
    for n in 0..60 {
        let dir = repo.join(format!("dir{n}"));
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("use.ts"), "import { a } from '../a';\n").unwrap();
    }
    index(&layout, &repo);
    let mut s = server(layout, None);
    // Terse text (structuredContent era) carries the hint; older clients get
    // the complete JSON, which has no hint text.
    initialize(&mut s, "2025-11-25");
    let r = call(
        &mut s,
        "barnhouse_file_context",
        json!({ "path": "app:a.ts" }),
    );
    let text = r["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("barnhouse_trace"), "{text}");
    assert!(!text.contains("(barnhouse impact"), "{text}");
    initialize(&mut s, "2025-03-26");
    let r = call(
        &mut s,
        "barnhouse_file_context",
        json!({ "path": "app:a.ts" }),
    );
    let text = r["result"]["content"][0]["text"].as_str().unwrap();
    assert!(
        serde_json::from_str::<serde_json::Value>(text).is_ok(),
        "{text}"
    );
}

/// Register `repo` (made a Git repository) and index it.
fn index(layout: &WorkspaceLayout, repo: &std::path::Path) {
    use barnhouse_application::{IndexRequest, IndexService, LocalIndexService};
    register(layout, repo);
    LocalIndexService::new(SqliteStoreProvider, GitCli::new())
        .index(
            layout,
            &IndexRequest::default(),
            &CancelToken::new(),
            &|_, _| {},
        )
        .unwrap();
}

/// Register `repo` as `app` (made a Git repository) without indexing it.
fn register(layout: &WorkspaceLayout, repo: &std::path::Path) {
    use barnhouse_application::{LocalRepositoryService, RegisterRepository, RepositoryService};
    for args in [
        &["init", "-q"][..],
        &["add", "-A"],
        &[
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "x",
        ],
    ] {
        let ok = std::process::Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }
    LocalRepositoryService::new(SqliteStoreProvider, GitCli::new())
        .register(
            layout,
            RegisterRepository {
                path: repo.to_path_buf(),
                id: Some("app".into()),
                role: None,
                languages: vec![],
            },
        )
        .unwrap();
}

#[test]
fn single_strings_are_accepted_where_lists_are_expected() {
    let (t, layout) = workspace();
    let repo = t.path().join("app");
    std::fs::create_dir(&repo).unwrap();
    std::fs::write(repo.join("a.ts"), "export function a() {}\n").unwrap();
    index(&layout, &repo);
    let mut s = server(layout, None);
    initialize(&mut s, "2025-06-18");
    let r = call(
        &mut s,
        "barnhouse_search",
        json!({ "query": "a", "repositories": "app", "kinds": "function" }),
    );
    assert_ne!(r["result"]["isError"], true, "{r}");
    let r = call(
        &mut s,
        "barnhouse_trace",
        json!({ "targets": "app:a.ts", "direction": "impact" }),
    );
    assert_ne!(r["result"]["isError"], true, "{r}");
    // The published schema stays an array.
    let r = request(&mut s, "tools/list", json!({}));
    let tools = r["result"]["tools"].as_array().unwrap();
    for (tool, field) in [
        ("barnhouse_trace", "targets"),
        ("barnhouse_search", "repositories"),
        ("barnhouse_search", "kinds"),
    ] {
        let t = tools.iter().find(|t| t["name"] == tool).unwrap();
        assert_eq!(
            t["inputSchema"]["properties"][field]["type"], "array",
            "{tool}.{field}"
        );
    }
}

#[test]
fn unknown_values_name_the_valid_ones() {
    let (t, layout) = workspace();
    let repo = t.path().join("app");
    std::fs::create_dir(&repo).unwrap();
    std::fs::write(repo.join("a.ts"), "export function a() {}\n").unwrap();
    index(&layout, &repo);
    let mut s = server(layout, None);
    for version in ["2025-03-26", "2025-06-18"] {
        initialize(&mut s, version);
        let r = call(
            &mut s,
            "barnhouse_search",
            json!({ "query": "a", "repositories": ["ap"] }),
        );
        assert_eq!(r["result"]["isError"], true, "{r}");
        let text = r.to_string();
        assert!(text.contains("registered: app"), "{text}");
        assert!(text.contains("did you mean `app`?"), "{text}");
        let r = call(
            &mut s,
            "barnhouse_search",
            json!({ "query": "a", "kinds": ["fn"] }),
        );
        assert_eq!(r["result"]["isError"], true, "{r}");
        assert!(r.to_string().contains("valid: file"), "{r}");
        let r = call(
            &mut s,
            "barnhouse_task_get",
            json!({ "task_id": "nothing" }),
        );
        assert!(r.to_string().contains("barnhouse_task_list"), "{r}");
    }
}

#[test]
fn never_indexed_repositories_are_flagged() {
    let (t, layout) = workspace();
    let repo = t.path().join("app");
    std::fs::create_dir(&repo).unwrap();
    std::fs::write(repo.join("a.ts"), "export function a() {}\n").unwrap();
    register(&layout, &repo);
    let mut s = server(layout, None);
    for version in ["2025-03-26", "2025-06-18"] {
        initialize(&mut s, version);
        let r = call(&mut s, "barnhouse_search", json!({ "query": "a" }));
        assert!(
            r.to_string()
                .contains("repository `app` has never been indexed"),
            "{version}: {r}"
        );
        let r = call(
            &mut s,
            "barnhouse_trace",
            json!({ "targets": ["app:a.ts"] }),
        );
        assert!(
            r.to_string()
                .contains("repository `app` has never been indexed"),
            "{version}: {r}"
        );
    }
}

#[test]
fn default_status_lists_repository_ids_in_both_eras() {
    let (_t, layout) = workspace();
    let repo = layout.root().join("app");
    std::fs::create_dir(&repo).unwrap();
    std::fs::write(repo.join("a.ts"), "export const a = 1;\n").unwrap();
    index(&layout, &repo);
    let mut s = server(layout, None);
    for version in ["2025-03-26", "2025-11-25"] {
        initialize(&mut s, version);
        let r = call(&mut s, "barnhouse_status", json!({}));
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        let data = r["result"]
            .get("structuredContent")
            .cloned()
            .unwrap_or_else(|| serde_json::from_str(text).unwrap());
        assert_eq!(data["repositories"][0]["id"], "app", "{version}: {data}");
        assert!(
            data["repositories"][0]["state"]
                .as_str()
                .is_some_and(|s| s.starts_with("indexed ")),
            "{version}: {data}"
        );
        assert_eq!(data["configured_repositories"], 1);
    }
}
