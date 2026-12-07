use std::fs;
use std::path::PathBuf;

use barnhouse_database::SqliteStoreProvider;
use serde_json::json;

use super::*;
use crate::workspace::{InitializeWorkspace, LocalWorkspaceService, WorkspaceService};

struct Fx {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
    layout: WorkspaceLayout,
}

fn fixture() -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(tmp.path()).unwrap();
    let root = base.join("ws");
    let home = base.join("home");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&home).unwrap();
    LocalWorkspaceService::new(SqliteStoreProvider)
        .initialize(InitializeWorkspace {
            root: root.clone(),
            id: Some("ws".into()),
            name: None,
        })
        .unwrap();
    let layout = WorkspaceLayout::open_existing(&root).unwrap();
    Fx {
        _tmp: tmp,
        root,
        home,
        layout,
    }
}

fn hooks(program: &str, ws: &str) -> Value {
    let h = json!({ "type": "command", "command": program,
                    "args": ["hooks", "claude-code", "run", "--workspace", ws], "timeout": 10 });
    json!({
        "SessionStart": [{ "hooks": [h.clone()] }],
        "PostToolUse": [{ "matcher": "Write|Edit", "hooks": [h] }],
    })
}

fn request(f: &Fx, agent: Agent, scope: Scope, remove: bool) -> SetupRequest {
    SetupRequest {
        agent,
        scope,
        program: PathBuf::from("/opt/bin/barnhouse"),
        home: f.home.clone(),
        remove,
        claude_hooks: hooks("/opt/bin/barnhouse", f.layout.root_str()),
    }
}

fn read(p: &std::path::Path) -> Value {
    serde_json::from_str(&fs::read_to_string(p).unwrap()).unwrap()
}

#[test]
fn claude_code_project_setup_keeps_other_settings_and_is_undone() {
    let f = fixture();
    let settings = f.root.join(".claude/settings.json");
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    // The user's own hook, an outdated Barnhouse hook (string form), other keys.
    let original = r#"{
  "permissions": { "allow": ["Bash(ls)"] },
  "hooks": {
    "PostToolUse": [
      { "matcher": "Bash", "hooks": [{ "type": "command", "command": "my-linter" }] },
      { "matcher": "Write", "hooks": [{ "type": "command", "command": "/old/barnhouse hooks claude-code run" }] }
    ]
  }
}
"#;
    fs::write(&settings, original).unwrap();
    fs::write(
        f.root.join(".mcp.json"),
        r#"{ "mcpServers": { "other": { "command": "x" } } }"#,
    )
    .unwrap();

    let p = plan(
        &f.layout,
        &request(&f, Agent::ClaudeCode, Scope::Project, false),
    )
    .unwrap();
    assert_eq!(p.files.len(), 2, "{p:#?}");
    assert!(p.files[0].diff.contains("- ") && p.files[0].diff.contains("+ "));
    assert!(p.notes.iter().any(|n| n.contains("approve `barnhouse`")));
    // Planning writes nothing.
    assert_eq!(fs::read_to_string(&settings).unwrap(), original);

    let applied = apply(&f.layout, &p).unwrap();
    let backup = applied[0].backup.as_ref().unwrap();
    assert_eq!(fs::read_to_string(backup).unwrap(), original);
    assert!(backup.starts_with(f.layout.state_dir()));

    let s = read(&settings);
    let keys: Vec<&String> = s.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["permissions", "hooks"], "key order kept");
    let post = s["hooks"]["PostToolUse"].as_array().unwrap();
    assert_eq!(post.len(), 2, "user hook kept, old Barnhouse hook replaced");
    assert_eq!(post[0]["hooks"][0]["command"], "my-linter");
    assert_eq!(post[1]["hooks"][0]["command"], "/opt/bin/barnhouse");
    assert!(s["hooks"]["SessionStart"].is_array());
    let mcp = read(&f.root.join(".mcp.json"));
    assert_eq!(mcp["mcpServers"]["other"]["command"], "x");
    assert_eq!(
        mcp["mcpServers"]["barnhouse"]["args"],
        json!(["mcp", "serve", "--workspace", f.layout.root_str()])
    );

    // Running it again changes nothing.
    let again = plan(
        &f.layout,
        &request(&f, Agent::ClaudeCode, Scope::Project, false),
    )
    .unwrap();
    assert!(again.files.is_empty(), "{again:#?}");
    assert!(
        integration_problems(
            &f.layout,
            &f.home,
            &request(&f, Agent::ClaudeCode, Scope::Project, false).claude_hooks
        )
        .iter()
        .all(|(_, m)| m.contains("does not exist"))
    );

    // Remove: only Barnhouse's entries go.
    let p = plan(
        &f.layout,
        &request(&f, Agent::ClaudeCode, Scope::Project, true),
    )
    .unwrap();
    apply(&f.layout, &p).unwrap();
    let s = read(&settings);
    assert_eq!(s["permissions"]["allow"][0], "Bash(ls)");
    assert_eq!(s["hooks"]["PostToolUse"].as_array().unwrap().len(), 1);
    assert!(s["hooks"].get("SessionStart").is_none());
    let mcp = read(&f.root.join(".mcp.json"));
    assert!(mcp["mcpServers"].get("barnhouse").is_none());
    assert_eq!(mcp["mcpServers"]["other"]["command"], "x");
}

#[test]
fn other_agents_and_scopes() {
    let f = fixture();
    // Local and user Claude Code MCP servers are left to `claude mcp`.
    let p = plan(
        &f.layout,
        &request(&f, Agent::ClaudeCode, Scope::User, false),
    )
    .unwrap();
    assert_eq!(p.files.len(), 1);
    assert_eq!(p.files[0].path, f.home.join(".claude/settings.json"));
    assert!(p.notes.iter().any(|n| n.starts_with("Add the MCP server with: claude mcp add --scope user barnhouse -- /opt/bin/barnhouse mcp serve")));

    let p = plan(
        &f.layout,
        &request(&f, Agent::Cursor, Scope::Project, false),
    )
    .unwrap();
    assert_eq!(p.files[0].path, f.root.join(".cursor/mcp.json"));
    let p = plan(&f.layout, &request(&f, Agent::Gemini, Scope::User, false)).unwrap();
    assert_eq!(p.files[0].path, f.home.join(".gemini/settings.json"));
    assert!(plan(&f.layout, &request(&f, Agent::Gemini, Scope::Local, false)).is_err());

    // Codex: TOML comments and other tables survive.
    let codex = f.home.join(".codex/config.toml");
    fs::create_dir_all(codex.parent().unwrap()).unwrap();
    fs::write(
        &codex,
        "# my settings\nmodel = \"o4\"\n\n[mcp_servers.other]\ncommand = \"x\"\n",
    )
    .unwrap();
    let p = plan(&f.layout, &request(&f, Agent::Codex, Scope::User, false)).unwrap();
    apply(&f.layout, &p).unwrap();
    let text = fs::read_to_string(&codex).unwrap();
    assert!(text.starts_with("# my settings\nmodel = \"o4\""), "{text}");
    let t: toml::Table = text.parse().unwrap();
    assert_eq!(
        t["mcp_servers"]["barnhouse"]["command"].as_str(),
        Some("/opt/bin/barnhouse")
    );
    assert_eq!(t["mcp_servers"]["other"]["command"].as_str(), Some("x"));
    let p = plan(&f.layout, &request(&f, Agent::Codex, Scope::User, true)).unwrap();
    apply(&f.layout, &p).unwrap();
    let t: toml::Table = fs::read_to_string(&codex).unwrap().parse().unwrap();
    assert!(t["mcp_servers"].get("barnhouse").is_none());

    // Removing from files that do not exist plans nothing.
    let p = plan(&f.layout, &request(&f, Agent::Cursor, Scope::User, true)).unwrap();
    assert!(p.files.is_empty());
}

#[test]
fn refuses_unparseable_files_escapes_and_concurrent_edits() {
    let f = fixture();
    let settings = f.root.join(".gemini/settings.json");
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    fs::write(&settings, "{ // comments are not JSON\n}").unwrap();
    let err = plan(
        &f.layout,
        &request(&f, Agent::Gemini, Scope::Project, false),
    )
    .unwrap_err();
    assert!(err.to_string().contains("not valid JSON"), "{err}");

    #[cfg(unix)]
    {
        let outside = f.home.join("elsewhere");
        fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, f.root.join(".cursor")).unwrap();
        let err = plan(
            &f.layout,
            &request(&f, Agent::Cursor, Scope::Project, false),
        )
        .unwrap_err();
        assert!(err.to_string().contains("outside the workspace"), "{err}");
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    }

    let p = plan(&f.layout, &request(&f, Agent::Codex, Scope::Project, false)).unwrap();
    let path = p.files[0].path.clone();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "model = \"x\"\n").unwrap();
    let err = apply(&f.layout, &p).unwrap_err();
    assert!(err.to_string().contains("changed since the plan"), "{err}");
    assert_eq!(fs::read_to_string(&path).unwrap(), "model = \"x\"\n");
}

#[test]
fn doctor_finds_stale_integrations() {
    let f = fixture();
    let p = plan(
        &f.layout,
        &request(&f, Agent::ClaudeCode, Scope::Project, false),
    )
    .unwrap();
    apply(&f.layout, &p).unwrap();
    // An absolute program that is missing. Built with serde_json so Windows
    // backslashes are escaped; a literal "/opt/..." path is not absolute on
    // Windows, so it would never be reported there.
    let missing = f.home.join("missing").join("barnhouse");
    fs::create_dir_all(f.root.join(".cursor")).unwrap();
    fs::write(
        f.root.join(".cursor/mcp.json"),
        json!({"mcpServers": {"barnhouse": {
            "command": missing.to_str().unwrap(),
            "args": ["mcp", "serve", "--workspace", "/somewhere/else"],
        }}})
        .to_string(),
    )
    .unwrap();
    // Newer hooks than the installed ones (e.g. after enabling prompt context).
    let mut newer = request(&f, Agent::ClaudeCode, Scope::Project, false).claude_hooks;
    newer["UserPromptSubmit"] = newer["SessionStart"].clone();
    let problems = integration_problems(&f.layout, &f.home, &newer);
    let text: Vec<String> = problems
        .iter()
        .map(|(p, m)| format!("{}: {m}", p.display()))
        .collect();
    let missing = missing.display().to_string();
    assert!(
        text.iter()
            .any(|t| t.contains(&format!("{missing} does not exist"))),
        "{text:?}"
    );
    assert!(
        text.iter()
            .any(|t| t.contains("serves workspace /somewhere/else")),
        "{text:?}"
    );
    assert!(
        text.iter().any(|t| t.contains("hooks are out of date")),
        "{text:?}"
    );
}

#[test]
fn diffs_show_changes_with_context() {
    let d = line_diff("a\nb\nc\nd\ne\nf\ng\n", "a\nb\nc\nX\ne\nf\ng\n");
    assert_eq!(d, "  …\n  b\n  c\n- d\n+ X\n  e\n  f\n  …\n");
    assert_eq!(line_diff("", "{}\n"), "+ {}\n");
}
