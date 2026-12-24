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
        instructions: None,
        skill: None,
        force: false,
        per_project: false,
    }
}

const BODY: &str = "## Barnhouse\nUse `barnhouse_trace` for callers.\n";

fn with_rules(mut r: SetupRequest) -> SetupRequest {
    r.instructions = Some(BODY.to_owned());
    r
}

/// Plan, apply and return the planned files' paths.
fn run(f: &Fx, r: &SetupRequest) -> SetupPlan {
    let p = plan(&f.layout, r).unwrap();
    apply(&f.layout, &p).unwrap();
    p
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
            &request(&f, Agent::ClaudeCode, Scope::Project, false).claude_hooks,
            ""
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
    let problems = integration_problems(&f.layout, &f.home, &newer, "");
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

#[test]
fn instructions_go_to_each_agents_rules_file() {
    let f = fixture();
    let cases = [
        (Agent::ClaudeCode, Scope::Project, f.root.join("CLAUDE.md")),
        (
            Agent::ClaudeCode,
            Scope::Local,
            f.root.join("CLAUDE.local.md"),
        ),
        (
            Agent::ClaudeCode,
            Scope::User,
            f.home.join(".claude/CLAUDE.md"),
        ),
        (Agent::Codex, Scope::Project, f.root.join("AGENTS.md")),
        (Agent::Codex, Scope::User, f.home.join(".codex/AGENTS.md")),
        (Agent::Gemini, Scope::Project, f.root.join("GEMINI.md")),
        (Agent::Gemini, Scope::User, f.home.join(".gemini/GEMINI.md")),
        (
            Agent::Cursor,
            Scope::Project,
            f.root.join(".cursor/rules/barnhouse.mdc"),
        ),
    ];
    for (agent, scope, path) in cases {
        let r = with_rules(request(&f, agent, scope, false));
        let p = plan(&f.layout, &r).unwrap();
        let file = p
            .files
            .iter()
            .find(|x| x.purpose == "instructions")
            .unwrap_or_else(|| panic!("{agent:?} {scope:?}: {p:#?}"));
        assert_eq!(file.path, path);
        assert!(!path.exists(), "planning writes nothing");
        apply(&f.layout, &p).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.contains(BODY) && text.contains(INSTRUCTIONS_END),
            "{text}"
        );
        if agent == Agent::Cursor {
            assert!(text.starts_with("---\n") && text.contains("alwaysApply: true"));
        } else {
            assert!(text.starts_with("<!-- barnhouse:begin"), "{text}");
        }
    }
    // The block is not written without the opt-in.
    let f2 = fixture();
    plan(
        &f2.layout,
        &request(&f2, Agent::Codex, Scope::Project, false),
    )
    .unwrap();
    let p = run(&f2, &request(&f2, Agent::Codex, Scope::Project, false));
    assert!(p.files.iter().all(|x| x.purpose != "instructions"));
    assert!(!f2.root.join("AGENTS.md").exists());
}

#[test]
fn instructions_refuse_unsupported_scopes() {
    let f = fixture();
    for (agent, scope) in [
        (Agent::Cursor, Scope::User),
        (Agent::Codex, Scope::Local),
        (Agent::Gemini, Scope::Local),
    ] {
        assert!(plan(&f.layout, &with_rules(request(&f, agent, scope, false))).is_err());
    }
    // Removing without the opt-in still works for Cursor's user scope.
    plan(&f.layout, &request(&f, Agent::Cursor, Scope::User, true)).unwrap();
}

#[test]
fn instructions_keep_text_outside_the_markers_byte_for_byte() {
    let f = fixture();
    let path = f.root.join("AGENTS.md");
    // CRLF, no trailing newline, text before and after a stale block.
    let before = "# Mine\r\n\r\nrules \u{e9}\r\n";
    let after = "\r\n## After\r\nlast line, no newline";
    fs::write(&path, before).unwrap();
    let add = with_rules(request(&f, Agent::Codex, Scope::Project, false));

    run(&f, &add);
    let once = fs::read_to_string(&path).unwrap();
    assert!(once.starts_with(before), "{once:?}");
    assert!(
        once.contains(&format!("{INSTRUCTIONS_END}\r\n")),
        "CRLF kept"
    );

    // Idempotent: the second run has nothing to write and says so.
    let again = plan(&f.layout, &add).unwrap();
    assert!(again.files.iter().all(|x| x.purpose != "instructions"));
    assert!(again.notes.iter().any(|n| n.contains("already present")));

    // A changed block (and text around it) is replaced, the rest is kept.
    let stale = once.replace(BODY.lines().nth(1).unwrap(), "old text");
    fs::write(&path, format!("{stale}{after}")).unwrap();
    let p = run(&f, &add);
    assert!(
        p.files.iter().any(|x| x.diff.contains("- old text")),
        "{p:#?}"
    );
    let replaced = fs::read_to_string(&path).unwrap();
    assert_eq!(replaced, format!("{once}{after}"));

    // Removing leaves exactly what was there, minus the block.
    run(&f, &request(&f, Agent::Codex, Scope::Project, true));
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("{before}{after}")
    );
}

#[test]
fn instructions_add_then_remove_restores_the_file_and_deletes_what_setup_created() {
    let f = fixture();
    let path = f.root.join("CLAUDE.md");
    let original = "# Rules\n\nbe nice\n";
    fs::write(&path, original).unwrap();
    let add = with_rules(request(&f, Agent::ClaudeCode, Scope::Project, false));
    let p = run(&f, &add);
    let applied = p
        .files
        .iter()
        .find(|x| x.purpose == "instructions")
        .unwrap();
    assert!(applied.exists && !applied.delete);
    // Backed up under .barnhouse/backups/setup/.
    let backups = f.layout.state_dir().join("backups/setup");
    let backed: Vec<String> = walk(&backups)
        .into_iter()
        .filter_map(|p| fs::read_to_string(p).ok())
        .collect();
    assert!(backed.iter().any(|t| t == original));

    // Plain --remove (no --instructions) also strips the block.
    run(&f, &request(&f, Agent::ClaudeCode, Scope::Project, true));
    assert_eq!(fs::read_to_string(&path).unwrap(), original);

    // A file setup created holds only the block: removal deletes it.
    let mdc = f.root.join(".cursor/rules/barnhouse.mdc");
    run(
        &f,
        &with_rules(request(&f, Agent::Cursor, Scope::Project, false)),
    );
    assert!(mdc.is_file());
    let rm = plan(&f.layout, &request(&f, Agent::Cursor, Scope::Project, true)).unwrap();
    assert!(
        rm.files
            .iter()
            .any(|x| x.purpose == "instructions" && x.delete)
    );
    apply(&f.layout, &rm).unwrap();
    assert!(!mdc.exists());

    // Nothing to remove: a note with --instructions, silence without.
    let rm = request(&f, Agent::Gemini, Scope::Project, true);
    assert!(plan(&f.layout, &rm).unwrap().notes.is_empty());
    let rm = plan(&f.layout, &with_rules(rm)).unwrap();
    assert!(rm.files.is_empty());
    assert!(
        rm.notes
            .iter()
            .any(|n| n.contains("no Barnhouse instructions block"))
    );
}

fn walk(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}

#[test]
fn instructions_refuse_large_files_and_broken_markers() {
    let f = fixture();
    let path = f.root.join("GEMINI.md");
    fs::write(&path, vec![b'a'; (MAX_CONFIG_BYTES + 1) as usize]).unwrap();
    let add = with_rules(request(&f, Agent::Gemini, Scope::Project, false));
    let err = plan(&f.layout, &add).unwrap_err().to_string();
    assert!(err.contains("larger than"), "{err}");
    // --remove alone never fails on a rules file it cannot read.
    plan(&f.layout, &request(&f, Agent::Gemini, Scope::Project, true)).unwrap();

    for broken in [
        format!("{INSTRUCTIONS_BEGIN} -->\ntext\n"),
        format!("{INSTRUCTIONS_END}\n{INSTRUCTIONS_BEGIN} -->\n"),
        format!(
            "{INSTRUCTIONS_BEGIN} -->\n{INSTRUCTIONS_END}\n{INSTRUCTIONS_BEGIN} -->\n{INSTRUCTIONS_END}\n"
        ),
    ] {
        fs::write(&path, &broken).unwrap();
        let err = plan(&f.layout, &add).unwrap_err().to_string();
        assert!(err.contains("marker"), "{err}");
        assert_eq!(fs::read_to_string(&path).unwrap(), broken);
        // Plain removal leaves a file it cannot parse alone.
        assert!(
            plan(&f.layout, &request(&f, Agent::Gemini, Scope::Project, true))
                .unwrap()
                .files
                .is_empty()
        );
    }
}

#[test]
fn instructions_notes_warn_about_claude_agents_md_and_codex_override() {
    let f = fixture();
    fs::write(f.root.join("AGENTS.md"), "x\n").unwrap();
    let p = plan(
        &f.layout,
        &with_rules(request(&f, Agent::ClaudeCode, Scope::Project, false)),
    )
    .unwrap();
    assert!(
        p.notes.iter().any(|n| n.contains("stops it reading")),
        "{p:#?}"
    );
    fs::write(f.root.join("AGENTS.override.md"), "x\n").unwrap();
    let p = plan(
        &f.layout,
        &with_rules(request(&f, Agent::Codex, Scope::Project, false)),
    )
    .unwrap();
    assert!(p.notes.iter().any(|n| n.contains("AGENTS.override.md")));
}

#[test]
fn instructions_refuse_a_symlinked_directory_that_leaves_the_workspace() {
    #[cfg(unix)]
    {
        let f = fixture();
        let outside = f.home.join("elsewhere");
        fs::create_dir_all(&outside).unwrap();
        std::os::unix::fs::symlink(&outside, f.root.join(".cursor")).unwrap();
        let err = plan(
            &f.layout,
            &with_rules(request(&f, Agent::Cursor, Scope::Project, false)),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("outside the workspace"), "{err}");
    }
}

/// The temporary-file body of `apply` before 42Q6, kept to compare against
/// the shared helper.
fn write_old(path: &Path, after: &str) -> AppResult<()> {
    use std::io::Write as _;
    let dir = path.parent().unwrap();
    let tmp = dir.join(format!(".old.barnhouse-tmp-{}", std::process::id()));
    let write = || -> std::io::Result<()> {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        file.write_all(after.as_bytes())?;
        file.sync_all()?;
        if let Ok(meta) = fs::metadata(path) {
            fs::set_permissions(&tmp, meta.permissions())?;
        }
        fs::rename(&tmp, path)
    };
    write().map_err(|e| {
        let _ = fs::remove_file(&tmp);
        io_error(path, e)
    })
}

#[test]
fn apply_writes_what_the_old_body_wrote() {
    let f = fixture();
    let old = f.root.join("old");
    let new = f.root.join("new");
    fs::create_dir_all(&old).unwrap();
    fs::create_dir_all(&new).unwrap();
    for (i, text) in ["", "{}\n", "ünï\u{1F600}\n", &"y".repeat(50_000)]
        .iter()
        .enumerate()
    {
        let (a, b) = (old.join(format!("{i}.json")), new.join(format!("{i}.json")));
        if i % 2 == 0 {
            fs::write(&a, "before").unwrap();
            fs::write(&b, "before").unwrap();
        }
        write_old(&a, text).unwrap();
        barnhouse_workspace::write_atomic(&b, text.as_bytes()).unwrap();
        assert_eq!(fs::read(&a).unwrap(), fs::read(&b).unwrap());
    }
    // A missing directory fails with the same error kind and path.
    let e_old = write_old(&old.join("no/x.json"), "x").unwrap_err();
    let e_new = barnhouse_workspace::write_atomic(&new.join("no/x.json"), b"x")
        .map_err(|e| io_error(&new.join("no/x.json"), e))
        .unwrap_err();
    assert!(matches!(
        e_old,
        AppError::Workspace(WorkspaceError::Io { .. })
    ));
    assert!(matches!(
        e_new,
        AppError::Workspace(WorkspaceError::Io { .. })
    ));
}

#[cfg(unix)]
#[test]
fn apply_keeps_the_permissions_of_an_existing_file() {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture();
    let mcp = f.root.join(".mcp.json");
    fs::write(&mcp, r#"{ "mcpServers": { "other": { "command": "x" } } }"#).unwrap();
    fs::set_permissions(&mcp, fs::Permissions::from_mode(0o600)).unwrap();
    let p = plan(
        &f.layout,
        &request(&f, Agent::ClaudeCode, Scope::Project, false),
    )
    .unwrap();
    apply(&f.layout, &p).unwrap();
    assert!(fs::read_to_string(&mcp).unwrap().contains("barnhouse"));
    assert_eq!(
        fs::metadata(&mcp).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

// ---- OpenCode (42C1) ----

/// The fragment of https://opencode.ai/config.json (read 2026-12-20,
/// `Mcp.LocalConfigEncoded`) a local server entry must satisfy.
const OPENCODE_LOCAL_REQUIRED: [&str; 2] = ["type", "command"];
const OPENCODE_LOCAL_ALLOWED: [&str; 8] = [
    "type",
    "command",
    "cwd",
    "environment",
    "disabled",
    "codemode",
    "timeout",
    "protocol",
];

fn assert_valid_opencode_entry(cfg: &Value) {
    let e = &cfg["mcp"]["servers"][SERVER_NAME];
    let e = e.as_object().expect("entry is an object");
    for k in OPENCODE_LOCAL_REQUIRED {
        assert!(e.contains_key(k), "missing {k}");
    }
    for k in e.keys() {
        assert!(OPENCODE_LOCAL_ALLOWED.contains(&k.as_str()), "unknown {k}");
    }
    assert_eq!(e["type"], "local");
    let cmd = e["command"].as_array().unwrap();
    assert!(!cmd.is_empty() && cmd.iter().all(Value::is_string));
}

fn opencode_req(f: &Fx, scope: Scope, remove: bool) -> SetupRequest {
    request(f, Agent::OpenCode, scope, remove)
}

#[test]
fn opencode_agent_parses() {
    assert_eq!(Agent::parse("opencode"), Some(Agent::OpenCode));
    assert_eq!(Agent::OpenCode.as_str(), "opencode");
    assert!(Agent::ALL.contains(&Agent::OpenCode));
}

#[test]
fn opencode_project_setup_creates_missing_file_and_is_undone() {
    let f = fixture();
    let plan = plan(&f.layout, &opencode_req(&f, Scope::Project, false)).unwrap();
    assert_eq!(plan.files.len(), 1);
    assert!(!plan.files[0].exists);
    apply(&f.layout, &plan).unwrap();
    let text = fs::read_to_string(f.root.join("opencode.json")).unwrap();
    let cfg: Value = serde_json::from_str(&text).unwrap();
    assert_valid_opencode_entry(&cfg);
    assert_eq!(
        cfg["mcp"]["servers"][SERVER_NAME]["command"],
        json!([
            "/opt/bin/barnhouse",
            "mcp",
            "serve",
            "--workspace",
            f.layout.root_str()
        ])
    );
    // Idempotent.
    assert!(
        super::plan(&f.layout, &opencode_req(&f, Scope::Project, false))
            .unwrap()
            .files
            .is_empty()
    );
    let rm = super::plan(&f.layout, &opencode_req(&f, Scope::Project, true)).unwrap();
    apply(&f.layout, &rm).unwrap();
    let cfg: Value =
        serde_json::from_str(&fs::read_to_string(f.root.join("opencode.json")).unwrap()).unwrap();
    assert_eq!(cfg, json!({}));
}

#[test]
fn opencode_project_setup_keeps_other_servers_and_keys_in_order() {
    let f = fixture();
    let original = "{\n  \"$schema\": \"https://opencode.ai/config.json\",\n  \"model\": \"a/b\",\n  \"mcp\": {\n    \"servers\": {\n      \"other\": {\n        \"type\": \"remote\",\n        \"url\": \"https://x.example/mcp\"\n      }\n    }\n  },\n  \"share\": \"manual\"\n}\n";
    fs::write(f.root.join("opencode.json"), original).unwrap();
    let p = plan(&f.layout, &opencode_req(&f, Scope::Project, false)).unwrap();
    apply(&f.layout, &p).unwrap();
    let text = fs::read_to_string(f.root.join("opencode.json")).unwrap();
    let cfg: Value = serde_json::from_str(&text).unwrap();
    assert_valid_opencode_entry(&cfg);
    let keys: Vec<_> = cfg.as_object().unwrap().keys().cloned().collect();
    assert_eq!(keys, ["$schema", "model", "mcp", "share"]);
    let servers: Vec<_> = cfg["mcp"]["servers"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect();
    assert_eq!(servers, ["other", "barnhouse"]);
    // Everything but the barnhouse entry is byte for byte what was there.
    let rm = plan(&f.layout, &opencode_req(&f, Scope::Project, true)).unwrap();
    apply(&f.layout, &rm).unwrap();
    assert_eq!(
        fs::read_to_string(f.root.join("opencode.json")).unwrap(),
        original
    );
}

#[test]
fn opencode_replaces_a_stale_entry() {
    let f = fixture();
    fs::write(
        f.root.join("opencode.json"),
        r#"{"mcp":{"servers":{"barnhouse":{"type":"local","command":["old"],"disabled":true}}}}"#,
    )
    .unwrap();
    let p = plan(&f.layout, &opencode_req(&f, Scope::Project, false)).unwrap();
    apply(&f.layout, &p).unwrap();
    let cfg: Value =
        serde_json::from_str(&fs::read_to_string(f.root.join("opencode.json")).unwrap()).unwrap();
    assert_valid_opencode_entry(&cfg);
    assert_eq!(
        cfg["mcp"]["servers"][SERVER_NAME]["command"][0],
        "/opt/bin/barnhouse"
    );
    // User-added keys the V2 schema allows are kept; only type and command are ours.
    assert_eq!(cfg["mcp"]["servers"][SERVER_NAME]["disabled"], true);
}

#[test]
fn opencode_jsonc_is_never_rewritten_and_the_command_is_printed() {
    let f = fixture();
    let jsonc = "{\n  // my settings\n  \"model\": \"a/b\",\n}\n";
    fs::write(f.root.join("opencode.json"), jsonc).unwrap();
    let p = plan(&f.layout, &opencode_req(&f, Scope::Project, false)).unwrap();
    assert!(p.files.is_empty());
    let note = p
        .notes
        .iter()
        .find(|n| n.contains("opencode mcp add"))
        .unwrap();
    assert!(note.contains(&format!(
        "opencode mcp add barnhouse -- /opt/bin/barnhouse mcp serve --workspace {}",
        shell_quote(f.layout.root_str())
    )));
    assert_eq!(
        fs::read_to_string(f.root.join("opencode.json")).unwrap(),
        jsonc
    );
}

#[test]
fn opencode_other_config_files_and_v1_shape_print_the_command() {
    for (name, body) in [
        ("opencode.jsonc", "{}\n"),
        (".opencode/opencode.json", "{}\n"),
        (".opencode/opencode.jsonc", "{}\n"),
        (
            "opencode.json",
            r#"{"mcp":{"legacy":{"type":"local","command":["x"]}}}"#,
        ),
        ("opencode.json", "[1]"),
    ] {
        let f = fixture();
        let path = f.root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, body).unwrap();
        let p = plan(&f.layout, &opencode_req(&f, Scope::Project, false)).unwrap();
        assert!(p.files.is_empty(), "{name}");
        assert!(
            p.notes
                .iter()
                .any(|n| n.contains("opencode mcp add barnhouse --")),
            "{name}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), body, "{name}");
        // --remove tells the user what to delete instead.
        let rm = plan(&f.layout, &opencode_req(&f, Scope::Project, true)).unwrap();
        assert!(rm.files.is_empty());
        assert!(
            rm.notes.iter().any(|n| n.contains("mcp.servers.barnhouse")),
            "{name}"
        );
    }
}

#[test]
fn opencode_user_scope_prints_and_never_writes() {
    let f = fixture();
    let p = plan(&f.layout, &opencode_req(&f, Scope::User, false)).unwrap();
    assert!(p.files.is_empty());
    assert!(p.notes.iter().any(|n| {
        n.contains("opencode mcp add barnhouse --global -- /opt/bin/barnhouse mcp serve")
    }));
    assert!(!f.home.join(".config/opencode").exists());
    assert!(!f.root.join("opencode.json").exists());
    assert!(plan(&f.layout, &opencode_req(&f, Scope::Local, false)).is_err());
}

#[test]
fn opencode_dry_run_plan_has_a_diff_and_writes_nothing() {
    let f = fixture();
    let p = plan(&f.layout, &opencode_req(&f, Scope::Project, false)).unwrap();
    assert!(
        p.files[0]
            .diff
            .lines()
            .any(|l| l.starts_with("+ ") && l.contains("\"barnhouse\""))
    );
    assert!(!f.root.join("opencode.json").exists());
}

#[test]
fn opencode_instructions_block_goes_into_agents_md() {
    for (scope, rel) in [
        (Scope::Project, "ws/AGENTS.md"),
        (Scope::User, "home/.config/opencode/AGENTS.md"),
    ] {
        let f = fixture();
        let mut req = opencode_req(&f, scope, false);
        req.instructions = Some("Use Barnhouse.".into());
        let p = plan(&f.layout, &req).unwrap();
        apply(&f.layout, &p).unwrap();
        let path = f.root.parent().unwrap().join(rel);
        let text = fs::read_to_string(&path).unwrap();
        assert!(
            text.contains(INSTRUCTIONS_BEGIN)
                && text.contains("Use Barnhouse.")
                && text.contains(INSTRUCTIONS_END)
        );
        let mut rm = opencode_req(&f, scope, true);
        rm.instructions = Some("Use Barnhouse.".into());
        apply(&f.layout, &plan(&f.layout, &rm).unwrap()).unwrap();
        assert!(!path.exists());
    }
}

#[test]
fn doctor_flags_an_opencode_entry_for_another_workspace() {
    let f = fixture();
    fs::write(
        f.root.join("opencode.json"),
        r#"{"mcp":{"servers":{"barnhouse":{"type":"local","command":["barnhouse","mcp","serve","--workspace","/elsewhere"]}}}}"#,
    )
    .unwrap();
    let problems = integration_problems(&f.layout, &f.home, &json!({}), "");
    assert!(
        problems
            .iter()
            .any(|(p, m)| p.ends_with("opencode.json") && m.contains("/elsewhere"))
    );
}

#[test]
fn doctor_flattens_untrusted_values_from_agent_configs() {
    let f = fixture();
    fs::write(
        f.root.join("opencode.json"),
        r#"{"mcp":{"servers":{"barnhouse":{"type":"local","command":["/x\u001b[31m\ny\u2028z","--workspace","/w\u001b\n"]}}}}"#,
    )
    .unwrap();
    let problems = integration_problems(&f.layout, &f.home, &json!({}), "");
    assert!(!problems.is_empty());
    for (_, m) in &problems {
        assert!(
            !m.chars()
                .any(|c| (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}'),
            "{m:?}"
        );
        assert!(m.chars().count() < 400);
    }
}

#[test]
fn opencode_merge_keeps_user_keys_and_a_timeout_section_is_allowed() {
    let f = fixture();
    fs::write(
        f.root.join("opencode.json"),
        r#"{"mcp":{"timeout":{"startup":45000},"servers":{"barnhouse":{"cwd":".","codemode":false,"type":"local","command":["old"]}}}}"#,
    )
    .unwrap();
    let p = plan(&f.layout, &opencode_req(&f, Scope::Project, false)).unwrap();
    apply(&f.layout, &p).unwrap();
    let cfg: Value =
        serde_json::from_str(&fs::read_to_string(f.root.join("opencode.json")).unwrap()).unwrap();
    let e = &cfg["mcp"]["servers"][SERVER_NAME];
    assert_eq!(
        (e["cwd"].as_str(), e["codemode"].as_bool()),
        (Some("."), Some(false))
    );
    assert_eq!(e["command"][0], "/opt/bin/barnhouse");
    assert_eq!(cfg["mcp"]["timeout"]["startup"], 45000);
}

#[test]
fn opencode_remove_without_our_key_changes_nothing() {
    let f = fixture();
    let text = "{\"mcp\":{\"servers\":{}},  \"model\":\"a/b\"}";
    fs::write(f.root.join("opencode.json"), text).unwrap();
    let rm = plan(&f.layout, &opencode_req(&f, Scope::Project, true)).unwrap();
    assert!(rm.files.is_empty());
    assert_eq!(
        fs::read_to_string(f.root.join("opencode.json")).unwrap(),
        text
    );
}

#[test]
fn printed_commands_are_shell_quoted_and_control_characters_refused() {
    let f = fixture();
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap().join("a b;touch x");
    fs::create_dir_all(&root).unwrap();
    LocalWorkspaceService::new(SqliteStoreProvider)
        .initialize(InitializeWorkspace {
            root: root.clone(),
            id: Some("w".into()),
            name: None,
        })
        .unwrap();
    let layout = WorkspaceLayout::open_existing(&root).unwrap();
    fs::write(root.join("opencode.json"), "{ // c\n}").unwrap();
    for agent in [Agent::OpenCode, Agent::ClaudeCode] {
        let scope = if agent == Agent::OpenCode {
            Scope::Project
        } else {
            Scope::User
        };
        let mut req = request(&f, agent, scope, false);
        req.program = PathBuf::from("/opt/my bin/barnhouse's");
        let p = plan(&layout, &req).unwrap();
        let note = p.notes.iter().find(|n| n.contains("mcp add")).unwrap();
        assert!(note.contains(&format!("'{}'", root.display())), "{note}");
        assert!(note.contains("'/opt/my bin/barnhouse'\\''s'"), "{note}");
    }
    assert_eq!(shell_quote("plain/path-1.x"), "plain/path-1.x");
    assert_eq!(shell_quote("a'b"), "'a'\\''b'");
    for (raw, quoted) in [
        ("=x", "'=x'"),
        ("%1", "'%1'"),
        ("-x", "'-x'"),
        ("~x", "'~x'"),
        ("", "''"),
    ] {
        assert_eq!(shell_quote(raw), quoted);
    }
    for bad in [
        "/x\ny",
        "/x\u{1b}[31m",
        "/x\u{202e}y",
        "/x\u{2028}y",
        "/x\u{feff}y",
    ] {
        let mut req = opencode_req(&f, Scope::Project, false);
        req.program = PathBuf::from(bad);
        assert!(
            matches!(plan(&f.layout, &req), Err(AppError::InvalidInput(_))),
            "{bad:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn opencode_refuses_a_non_utf8_program_path() {
    use std::os::unix::ffi::OsStringExt;
    let f = fixture();
    let mut req = opencode_req(&f, Scope::Project, false);
    req.program = PathBuf::from(std::ffi::OsString::from_vec(b"/opt/bin/\xff".to_vec()));
    let err = plan(&f.layout, &req).unwrap_err();
    assert!(err.to_string().contains("UTF-8"), "{err}");
}

#[test]
fn opencode_instructions_warn_when_agents_md_would_hide_claude_md() {
    let f = fixture();
    fs::write(f.root.join("CLAUDE.md"), "# rules\n").unwrap();
    let mut req = opencode_req(&f, Scope::Project, false);
    req.instructions = Some("Use Barnhouse.".into());
    let p = plan(&f.layout, &req).unwrap();
    assert!(
        p.notes
            .iter()
            .any(|n| n.contains("OpenCode reads CLAUDE.md only when")),
        "{:?}",
        p.notes
    );
    fs::write(f.root.join("AGENTS.md"), "# a\n").unwrap();
    let p = plan(&f.layout, &req).unwrap();
    assert!(
        !p.notes
            .iter()
            .any(|n| n.contains("OpenCode reads CLAUDE.md"))
    );
}

#[cfg(unix)]
#[test]
fn every_agent_refuses_a_non_utf8_program_path() {
    use std::os::unix::ffi::OsStringExt;
    let f = fixture();
    for agent in Agent::ALL {
        let mut req = request(&f, agent, Scope::Project, false);
        req.program = PathBuf::from(std::ffi::OsString::from_vec(b"/opt/bin/\xff".to_vec()));
        assert!(
            matches!(plan(&f.layout, &req), Err(AppError::InvalidInput(_))),
            "{agent:?}"
        );
    }
}

// --- 42C4 (ADR 0073): user scope stays pinned too (every scope pins the workspace).

/// `args` of the barnhouse MCP entry in a JSON file under `mcpServers`.
fn mcp_args(path: &std::path::Path) -> Vec<String> {
    read(path)["mcpServers"][SERVER_NAME]["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

fn pinned(args: &[String], ws: &str) -> bool {
    args.windows(2).any(|w| w[0] == "--workspace" && w[1] == ws)
}

#[test]
fn project_scope_still_pins_every_client() {
    let f = fixture();
    let ws = f.layout.root_str();
    for (agent, rel) in [
        (Agent::Cursor, ".cursor/mcp.json"),
        (Agent::Gemini, ".gemini/settings.json"),
    ] {
        run(&f, &request(&f, agent, Scope::Project, false));
        assert!(pinned(&mcp_args(&f.root.join(rel)), ws), "{agent:?}");
    }
    run(&f, &request(&f, Agent::OpenCode, Scope::Project, false));
    let cfg = read(&f.root.join("opencode.json"));
    let cmd = cfg["mcp"]["servers"][SERVER_NAME]["command"]
        .as_array()
        .unwrap();
    assert_eq!(cmd[cmd.len() - 2], "--workspace");
    assert_eq!(cmd[cmd.len() - 1], ws);
    run(&f, &request(&f, Agent::Codex, Scope::Project, false));
    let text = fs::read_to_string(f.root.join(".codex/config.toml")).unwrap();
    assert!(text.contains("--workspace"), "{text}");
    // Claude Code: project hooks and the printed local command pin it too.
    run(&f, &request(&f, Agent::ClaudeCode, Scope::Project, false));
    let s = read(&f.root.join(".claude/settings.json"));
    assert!(s.to_string().contains("--workspace"), "{s}");
    let p = plan(
        &f.layout,
        &request(&f, Agent::ClaudeCode, Scope::Local, false),
    )
    .unwrap();
    assert!(
        p.notes
            .iter()
            .any(|n| n.contains("claude mcp add --scope local") && n.contains("--workspace")),
        "{:?}",
        p.notes
    );
}

#[test]
fn user_scope_pins_every_client() {
    let f = fixture();
    let ws = f.layout.root_str().to_owned();
    // Files setup writes.
    run(&f, &request(&f, Agent::Gemini, Scope::User, false));
    assert!(pinned(
        &mcp_args(&f.home.join(".gemini/settings.json")),
        &ws
    ));
    run(&f, &request(&f, Agent::Cursor, Scope::User, false));
    assert!(pinned(&mcp_args(&f.home.join(".cursor/mcp.json")), &ws));
    run(&f, &request(&f, Agent::Codex, Scope::User, false));
    let t: toml::Table = fs::read_to_string(f.home.join(".codex/config.toml"))
        .unwrap()
        .parse()
        .unwrap();
    let args: Vec<String> = t["mcp_servers"][SERVER_NAME]["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    assert!(pinned(&args, &ws), "{args:?}");
    // Claude Code: the hooks written to ~/.claude/settings.json ...
    run(&f, &request(&f, Agent::ClaudeCode, Scope::User, false));
    let s = read(&f.home.join(".claude/settings.json"));
    let hook_args: Vec<String> = s["hooks"]["SessionStart"][0]["hooks"][0]["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect();
    assert!(pinned(&hook_args, &ws), "{hook_args:?}");
    // ... and the printed commands (Claude Code, OpenCode).
    let p = plan(
        &f.layout,
        &request(&f, Agent::ClaudeCode, Scope::User, false),
    )
    .unwrap();
    assert!(
        p.notes
            .iter()
            .any(|n| n.starts_with("Add the MCP server with:")
                && n.contains(&format!("--workspace {}", shell_quote(&ws)))),
        "{:?}",
        p.notes
    );
    let p = plan(&f.layout, &opencode_req(&f, Scope::User, false)).unwrap();
    assert!(
        p.notes.iter().any(|n| n.contains(
            "opencode mcp add barnhouse --global -- /opt/bin/barnhouse mcp serve --workspace"
        ) && n.contains(&ws)),
        "{:?}",
        p.notes
    );
}

// ---- 42C2: the skill ----

const SKILL_TEMPLATE: &str = "---\nname: barnhouse\ndescription: test\n---\n<!-- barnhouse:skill -->\n# Barnhouse\nCLI: `{{cli}} impact a:b.rs`\n";

fn skill_req(f: &Fx, agent: Agent, scope: Scope, remove: bool) -> SetupRequest {
    let mut r = request(f, agent, scope, remove);
    r.skill = Some(SKILL_TEMPLATE.to_owned());
    r
}

fn skill_file(base: &Path) -> PathBuf {
    base.join(".claude/skills/barnhouse/SKILL.md")
}

#[test]
fn skill_is_written_pinned_and_marked_for_claude_code_and_opencode() {
    for agent in [Agent::ClaudeCode, Agent::OpenCode] {
        let f = fixture();
        let p = run(&f, &skill_req(&f, agent, Scope::Project, false));
        assert!(p.files.iter().any(|x| x.purpose == "skill"), "{p:#?}");
        let text = fs::read_to_string(skill_file(&f.root)).unwrap();
        let ws = f.layout.root_str();
        assert!(
            text.contains(&format!(
                "/opt/bin/barnhouse --workspace {} impact a:b.rs",
                shell_quote(ws)
            )),
            "{text}"
        );
        assert!(!text.contains("{{cli}}"));
        assert_eq!(text.matches("<!-- barnhouse:skill blake3=").count(), 1);
        assert!(text.starts_with("---\n"), "front matter stays first");
        assert_eq!(skill_owner(&text), SkillOwner::Ours);
    }
}

#[test]
fn skill_rewrite_is_idempotent_and_updates_an_unedited_older_one() {
    let f = fixture();
    let r = skill_req(&f, Agent::ClaudeCode, Scope::Project, false);
    run(&f, &r);
    let before = fs::read_to_string(skill_file(&f.root)).unwrap();
    let again = plan(&f.layout, &r).unwrap();
    assert!(again.files.is_empty(), "{again:#?}");
    assert!(again.notes.iter().any(|n| n.contains("already up to date")));
    // A newer template replaces our unedited file without --force.
    let mut newer = r.clone();
    newer.skill = Some(format!("{SKILL_TEMPLATE}Newer line.\n"));
    run(&f, &newer);
    let after = fs::read_to_string(skill_file(&f.root)).unwrap();
    assert_ne!(before, after);
    assert!(after.contains("Newer line."));
}

#[test]
fn skill_refuses_an_edited_or_foreign_file_until_force() {
    let f = fixture();
    let r = skill_req(&f, Agent::ClaudeCode, Scope::Project, false);
    run(&f, &r);
    let path = skill_file(&f.root);
    // Edited after Barnhouse wrote it.
    let edited = format!("{}\nmy own note\n", fs::read_to_string(&path).unwrap());
    fs::write(&path, &edited).unwrap();
    let err = plan(&f.layout, &r).unwrap_err().to_string();
    assert!(err.contains("edited") && err.contains("--force"), "{err}");
    assert_eq!(fs::read_to_string(&path).unwrap(), edited);
    // Not ours at all (no marker).
    fs::write(&path, "---\nname: barnhouse\n---\nmine\n").unwrap();
    let err = plan(&f.layout, &r).unwrap_err().to_string();
    assert!(err.contains("not written by Barnhouse"), "{err}");
    // --force writes it, with a backup of what was there.
    let mut forced = r.clone();
    forced.force = true;
    let p = plan(&f.layout, &forced).unwrap();
    let applied = apply(&f.layout, &p).unwrap();
    assert!(applied[0].backup.is_some());
    assert_eq!(
        fs::read_to_string(applied[0].backup.as_ref().unwrap()).unwrap(),
        "---\nname: barnhouse\n---\nmine\n"
    );
    assert_eq!(
        skill_owner(&fs::read_to_string(&path).unwrap()),
        SkillOwner::Ours
    );
}

#[test]
fn skill_remove_deletes_ours_and_its_empty_directory() {
    let f = fixture();
    run(&f, &skill_req(&f, Agent::OpenCode, Scope::Project, false));
    let p = run(&f, &skill_req(&f, Agent::OpenCode, Scope::Project, true));
    assert!(p.files.iter().any(|x| x.delete && x.purpose == "skill"));
    assert!(!skill_file(&f.root).exists());
    assert!(!f.root.join(".claude/skills/barnhouse").exists());
    // Removing again says so and changes nothing.
    let p = plan(
        &f.layout,
        &skill_req(&f, Agent::OpenCode, Scope::Project, true),
    )
    .unwrap();
    assert!(p.files.is_empty());
    assert!(p.notes.iter().any(|n| n.contains("no Barnhouse skill")));
}

#[test]
fn skill_remove_keeps_an_edited_file_unless_forced_and_plain_remove_is_quiet() {
    let f = fixture();
    run(&f, &skill_req(&f, Agent::ClaudeCode, Scope::Project, false));
    let path = skill_file(&f.root);
    let edited = format!("{}\nmine\n", fs::read_to_string(&path).unwrap());
    fs::write(&path, &edited).unwrap();
    // Explicit remove refuses.
    let err = plan(
        &f.layout,
        &skill_req(&f, Agent::ClaudeCode, Scope::Project, true),
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("--force"), "{err}");
    // A plain `setup --remove` leaves the edited skill alone and still succeeds.
    let p = plan(
        &f.layout,
        &request(&f, Agent::ClaudeCode, Scope::Project, true),
    )
    .unwrap();
    assert!(p.files.iter().all(|x| x.purpose != "skill"));
    // Even with force in the request, a plain remove never deletes a skill it was not asked about.
    let mut plain = request(&f, Agent::ClaudeCode, Scope::Project, true);
    plain.force = true;
    let p = plan(&f.layout, &plain).unwrap();
    assert!(p.files.iter().all(|x| x.purpose != "skill"));
    assert_eq!(fs::read_to_string(&path).unwrap(), edited);
    // --force --remove deletes it.
    let mut forced = skill_req(&f, Agent::ClaudeCode, Scope::Project, true);
    forced.force = true;
    run(&f, &forced);
    assert!(!path.exists());
}

#[test]
fn plain_remove_deletes_an_unedited_skill_of_ours() {
    let f = fixture();
    run(&f, &skill_req(&f, Agent::ClaudeCode, Scope::Project, false));
    run(&f, &request(&f, Agent::ClaudeCode, Scope::Project, true));
    assert!(!skill_file(&f.root).exists());
}

#[test]
fn user_scope_skill_goes_to_home_and_stays_pinned_to_the_workspace() {
    let f = fixture();
    run(&f, &skill_req(&f, Agent::ClaudeCode, Scope::User, false));
    let text = fs::read_to_string(skill_file(&f.home)).unwrap();
    assert!(
        text.contains(&format!(
            "--workspace {} impact",
            shell_quote(f.layout.root_str())
        )),
        "{text}"
    );
    assert!(!skill_file(&f.root).exists());
    // Every `barnhouse` command line in the file carries the pin (ADR 0073).
    for line in text.lines().filter(|l| l.contains("/opt/bin/barnhouse")) {
        assert!(line.contains("--workspace"), "{line}");
    }
}

#[test]
fn skill_is_refused_for_other_agents_and_for_local_scope() {
    let f = fixture();
    for agent in [Agent::Cursor, Agent::Codex, Agent::Gemini] {
        let err = plan(&f.layout, &skill_req(&f, agent, Scope::Project, false))
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("--skill is for claude-code and opencode")
                && err.contains("--instructions"),
            "{err}"
        );
    }
    let err = plan(
        &f.layout,
        &skill_req(&f, Agent::ClaudeCode, Scope::Local, false),
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("no local scope"), "{err}");
}

#[test]
fn skill_refuses_control_characters_in_the_pinned_paths() {
    let f = fixture();
    let mut r = skill_req(&f, Agent::ClaudeCode, Scope::Project, false);
    r.program = PathBuf::from("/opt/bin/bar\nnhouse");
    let err = plan(&f.layout, &r).unwrap_err().to_string();
    assert!(err.contains("control"), "{err}");
}

#[cfg(unix)]
#[test]
fn skill_refuses_a_symlinked_directory_that_leaves_the_workspace() {
    let f = fixture();
    let outside = f.home.join("elsewhere");
    fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, f.root.join(".claude")).unwrap();
    let err = plan(
        &f.layout,
        &skill_req(&f, Agent::ClaudeCode, Scope::Project, false),
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("outside the workspace"), "{err}");
}

fn skill_problems(f: &Fx, expected: &str) -> Vec<(PathBuf, String)> {
    integration_problems(&f.layout, &f.home, &json!({}), expected)
        .into_iter()
        .filter(|(_, m)| m.starts_with("skill"))
        .collect()
}

#[test]
fn doctor_warns_about_an_outdated_skill_and_ignores_foreign_ones() {
    let f = fixture();
    let r = skill_req(&f, Agent::ClaudeCode, Scope::Project, false);
    run(&f, &r);
    let want = render_skill(SKILL_TEMPLATE, &r.program, f.layout.root_str());
    assert!(skill_problems(&f, &want).is_empty());
    let newer = render_skill(
        &format!("{SKILL_TEMPLATE}New.\n"),
        &r.program,
        f.layout.root_str(),
    );
    let problems = skill_problems(&f, &newer);
    assert!(
        problems.iter().any(|(p, m)| p == &skill_file(&f.root)
            && m.starts_with("skill outdated: run `barnhouse setup")),
        "{problems:?}"
    );
    // A SKILL.md Barnhouse did not write is not our business.
    fs::write(skill_file(&f.root), "---\nname: barnhouse\n---\nmine\n").unwrap();
    assert!(skill_problems(&f, &newer).is_empty());
}

#[test]
fn skill_refuses_a_backtick_in_the_pinned_paths_and_keeps_odd_paths_in_one_span() {
    let f = fixture();
    let mut r = skill_req(&f, Agent::ClaudeCode, Scope::Project, false);
    r.program = PathBuf::from("/opt/bi`n/barnhouse");
    let err = plan(&f.layout, &r).unwrap_err().to_string();
    assert!(err.contains("backtick"), "{err}");
    // Without --skill a backtick is not this feature's concern.
    r.skill = None;
    assert!(plan(&f.layout, &r).is_ok());
    // A space and a single quote are quoted inside one code span.
    let mut r = skill_req(&f, Agent::ClaudeCode, Scope::Project, false);
    r.program = PathBuf::from("/opt/my bin/it's");
    let text = render_skill(SKILL_TEMPLATE, &r.program, "/w s");
    let line = text.lines().find(|l| l.starts_with("CLI:")).unwrap();
    assert_eq!(line.matches('`').count(), 2, "{line}");
    assert!(
        line.contains("'/opt/my bin/it'\\''s' --workspace '/w s' impact"),
        "{line}"
    );
}

#[test]
fn doctor_reads_a_skill_with_a_bound_and_skips_non_regular_files() {
    let f = fixture();
    let path = skill_file(&f.root);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    // 5 MiB with a marker: over the 4 MiB cap, so it is skipped, not read.
    let big = format!(
        "<!-- barnhouse:skill blake3=00 -->\n{}",
        "x".repeat(5 * 1024 * 1024)
    );
    fs::write(&path, big).unwrap();
    assert!(skill_problems(&f, "expected").is_empty());
    #[cfg(unix)]
    {
        fs::remove_file(&path).unwrap();
        let fifo = f.home.join("fifo");
        let status = std::process::Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap();
        assert!(status.success());
        std::os::unix::fs::symlink(&fifo, &path).unwrap();
        let started = std::time::Instant::now();
        assert!(skill_problems(&f, "expected").is_empty());
        assert!(started.elapsed().as_secs() < 5, "doctor blocked on a FIFO");
    }
}

#[test]
fn doctor_says_edited_skills_need_force_and_a_non_utf8_skill_says_to_move_it() {
    let f = fixture();
    let r = skill_req(&f, Agent::ClaudeCode, Scope::Project, false);
    run(&f, &r);
    let path = skill_file(&f.root);
    let want = render_skill(SKILL_TEMPLATE, &r.program, f.layout.root_str());
    let newer = render_skill(
        &format!("{SKILL_TEMPLATE}New.\n"),
        &r.program,
        f.layout.root_str(),
    );
    let unedited = skill_problems(&f, &newer);
    assert!(!unedited[0].1.contains("--force"), "{unedited:?}");
    fs::write(&path, format!("{want}\nmine\n")).unwrap();
    assert!(
        skill_problems(&f, &want)[0]
            .1
            .contains("edited files need --force")
    );
    fs::write(&path, [0xff, 0xfe, b'x']).unwrap();
    let err = plan(&f.layout, &r).unwrap_err().to_string();
    assert!(err.contains("move it aside"), "{err}");
}

// ---- 42C8b: opt-in per-project (unpinned) user scope ----

fn per_project(f: &Fx, agent: Agent, scope: Scope, remove: bool) -> SetupRequest {
    let mut r = request(f, agent, scope, remove);
    r.per_project = true;
    r
}

#[test]
fn user_scope_per_project_unpins_only_gemini_and_opencode() {
    // Gemini CLI: the user-scope entry loses `--workspace`; the default keeps it.
    let f = fixture();
    let pinned = plan(&f.layout, &request(&f, Agent::Gemini, Scope::User, false)).unwrap();
    assert!(pinned.trust.is_none());
    assert!(pinned.files[0].after.contains("--workspace"));
    assert!(!pinned.notes.iter().any(|n| n.starts_with("trust:")));

    let p = plan(
        &f.layout,
        &per_project(&f, Agent::Gemini, Scope::User, false),
    )
    .unwrap();
    assert_eq!(p.files.len(), 1);
    assert_eq!(p.files[0].path, f.home.join(".gemini/settings.json"));
    apply(&f.layout, &p).unwrap();
    let s = read(&f.home.join(".gemini/settings.json"));
    assert_eq!(
        s["mcpServers"][SERVER_NAME]["args"],
        json!(["mcp", "serve"]),
        "{s}"
    );
    assert_eq!(
        s["mcpServers"][SERVER_NAME]["command"],
        "/opt/bin/barnhouse"
    );
    // The plan names the workspace it will trust, and says what other projects get.
    assert_eq!(p.trust.as_deref(), Some(f.layout.root()));
    assert!(
        p.notes
            .iter()
            .any(|n| *n == format!("trust: {}", f.layout.root_str())),
        "{:?}",
        p.notes
    );
    assert!(p.notes.iter().any(|n| {
        n == "Projects without a trusted Barnhouse workspace get a server that explains how to trust one."
    }));
    // Idempotent.
    assert!(
        plan(
            &f.layout,
            &per_project(&f, Agent::Gemini, Scope::User, false)
        )
        .unwrap()
        .files
        .is_empty()
    );

    // OpenCode: only the printed command changes (user scope is never written).
    let p = plan(
        &f.layout,
        &per_project(&f, Agent::OpenCode, Scope::User, false),
    )
    .unwrap();
    assert!(p.files.is_empty());
    let printed = p
        .notes
        .iter()
        .find(|n| n.contains("opencode mcp add"))
        .unwrap();
    assert!(
        printed.ends_with("opencode mcp add barnhouse --global -- /opt/bin/barnhouse mcp serve"),
        "{printed}"
    );
    assert!(!printed.contains("--workspace"), "{printed}");
    assert_eq!(p.trust.as_deref(), Some(f.layout.root()));
    // The pinned default is unchanged.
    let p = plan(&f.layout, &request(&f, Agent::OpenCode, Scope::User, false)).unwrap();
    assert!(
        p.notes.iter().any(|n| n.contains("mcp serve --workspace")),
        "{:?}",
        p.notes
    );
    assert!(p.trust.is_none());
}

#[test]
fn per_project_is_refused_for_claude_code_cursor_codex_and_project_scope() {
    let f = fixture();
    for (agent, scope) in [
        (Agent::ClaudeCode, Scope::User),
        (Agent::ClaudeCode, Scope::Project),
        (Agent::ClaudeCode, Scope::Local),
        (Agent::Cursor, Scope::User),
        (Agent::Cursor, Scope::Project),
        (Agent::Codex, Scope::User),
        (Agent::Codex, Scope::Project),
        (Agent::Gemini, Scope::Project),
        (Agent::Gemini, Scope::Local),
        (Agent::OpenCode, Scope::Project),
        (Agent::OpenCode, Scope::Local),
    ] {
        let e = plan(&f.layout, &per_project(&f, agent, scope, false)).unwrap_err();
        assert!(
            matches!(e, AppError::InvalidInput(_)),
            "{agent:?} {scope:?}"
        );
        let text = e.to_string();
        assert!(
            text.contains("0073") && text.contains("0075"),
            "{agent:?} {scope:?}: {text}"
        );
    }
    // Nothing was written anywhere.
    assert!(!f.home.join(".gemini").exists() && !f.home.join(".cursor").exists());
}

#[test]
fn doctor_treats_the_unpinned_gemini_user_entry_as_current() {
    let f = fixture();
    run(&f, &per_project(&f, Agent::Gemini, Scope::User, false));
    let args =
        read(&f.home.join(".gemini/settings.json"))["mcpServers"][SERVER_NAME]["args"].clone();
    assert_eq!(args, json!(["mcp", "serve"]));
    // The program in the entry does not exist: that is still reported, but no
    // problem is about the missing pin.
    let problems = integration_problems(&f.layout, &f.home, &json!({}), "");
    assert!(
        problems
            .iter()
            .all(|(_, m)| !m.contains("serves workspace")),
        "{problems:?}"
    );
    // With an existing program the entry is wholly current.
    let program = f.root.join("barnhouse");
    fs::write(&program, "").unwrap();
    let mut r = per_project(&f, Agent::Gemini, Scope::User, false);
    r.program = program;
    run(&f, &r);
    assert!(integration_problems(&f.layout, &f.home, &json!({}), "").is_empty());
    // A pin to another workspace is still reported (project file, as before).
    let other = f.root.join(".gemini/settings.json");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(
        &other,
        json!({ "mcpServers": { SERVER_NAME: { "command": r.program,
            "args": ["mcp", "serve", "--workspace", "/elsewhere"] } } })
        .to_string(),
    )
    .unwrap();
    let problems = integration_problems(&f.layout, &f.home, &json!({}), "");
    assert!(
        problems.iter().any(|(_, m)| m.contains("serves workspace")),
        "{problems:?}"
    );
}

#[test]
fn remove_deletes_the_pinned_and_the_unpinned_gemini_entry() {
    for per_project_form in [false, true] {
        let f = fixture();
        let settings = f.home.join(".gemini/settings.json");
        fs::create_dir_all(settings.parent().unwrap()).unwrap();
        fs::write(&settings, r#"{ "theme": "x" }"#).unwrap();
        let mut add = request(&f, Agent::Gemini, Scope::User, false);
        add.per_project = per_project_form;
        run(&f, &add);
        assert!(read(&settings)["mcpServers"][SERVER_NAME].is_object());
        let rm = request(&f, Agent::Gemini, Scope::User, true);
        let p = run(&f, &rm);
        assert!(p.trust.is_none(), "removing never trusts");
        assert_eq!(
            read(&settings),
            json!({ "theme": "x" }),
            "{per_project_form}"
        );
    }
}

#[test]
fn the_trust_note_writes_out_invisible_characters_of_the_root() {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap().join("w\u{200B}s");
    let home = tmp.path().join("home");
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
    let f = Fx {
        _tmp: tmp,
        root,
        home,
        layout,
    };
    let p = plan(
        &f.layout,
        &per_project(&f, Agent::Gemini, Scope::User, false),
    )
    .unwrap();
    let note = p.notes.iter().find(|n| n.starts_with("trust: ")).unwrap();
    assert!(
        note.contains("w\\u{200B}s") && !note.contains('\u{200B}'),
        "{note}"
    );
    // The root to record stays the real path.
    assert_eq!(p.trust.as_deref(), Some(f.layout.root()));
}

#[test]
fn opencode_says_trust_is_recorded_even_if_the_command_is_never_run() {
    let f = fixture();
    let p = plan(
        &f.layout,
        &per_project(&f, Agent::OpenCode, Scope::User, false),
    )
    .unwrap();
    assert!(
        p.notes.iter().any(|n| n
            == "The workspace is trusted when you confirm, even if you never run the printed command."),
        "{:?}",
        p.notes
    );
    let p = plan(
        &f.layout,
        &per_project(&f, Agent::Gemini, Scope::User, false),
    )
    .unwrap();
    assert!(!p.notes.iter().any(|n| n.contains("never run the printed")));
}
