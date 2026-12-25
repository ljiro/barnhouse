//! Contract tests for `barnhouse setup`.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use std::fs;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;

fn barnhouse(cwd: &Path, home: &Path) -> Command {
    let mut cmd = Command::new(assert_cmd::cargo::cargo_bin!("barnhouse"));
    cmd.current_dir(cwd)
        .env("HOME", home)
        .env("BARNHOUSE_CONFIG_DIR", crate::common::config_dir())
        .env_remove("BARNHOUSE_WORKSPACE")
        .env_remove("BARNHOUSE_LOG");
    cmd
}

/// The workspace path as `setup` prints it in a command line: quoted when it
/// holds anything but plain path characters (Windows paths always do).
fn shell_quoted(p: &Path) -> String {
    let s = p.display().to_string();
    let plain = s.starts_with('/')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c));
    if plain {
        s
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

fn workspace() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(tmp.path()).unwrap();
    let (root, home) = (base.join("ws"), base.join("home"));
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&home).unwrap();
    barnhouse(&root, &home)
        .args(["init", "--id", "ws", "-q"])
        .assert()
        .success();
    (tmp, root, home)
}

#[test]
fn setup_shows_writes_and_removes() {
    let (_tmp, root, home) = workspace();
    // Dry run: the diff, nothing written.
    barnhouse(&root, &home)
        .args(["setup", "claude-code", "--dry-run"])
        .assert()
        .success()
        .stdout(predicate::str::contains(".mcp.json (MCP server, new file)"))
        .stdout(predicate::str::contains("+   \"hooks\": {"));
    assert!(!root.join(".mcp.json").exists());
    assert!(!root.join(".claude").exists());

    // No terminal and no --yes: refuse rather than guess.
    barnhouse(&root, &home)
        .args(["setup", "claude-code"])
        .write_stdin("y\n")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--yes"));
    assert!(!root.join(".mcp.json").exists());

    barnhouse(&root, &home)
        .args(["setup", "claude-code", "--yes"])
        .assert()
        .success()
        .stdout(predicate::str::contains("wrote"));
    let mcp: Value =
        serde_json::from_str(&fs::read_to_string(root.join(".mcp.json")).unwrap()).unwrap();
    assert_eq!(mcp["mcpServers"]["barnhouse"]["args"][0], "mcp");
    let settings: Value =
        serde_json::from_str(&fs::read_to_string(root.join(".claude/settings.json")).unwrap())
            .unwrap();
    assert!(settings["hooks"]["PreToolUse"].is_array());
    assert!(settings["hooks"].get("Stop").is_none(), "nudge is off");

    barnhouse(&root, &home)
        .args(["doctor"])
        .assert()
        .success()
        .stdout(predicate::str::contains("integrations.agents"));
    barnhouse(&root, &home)
        .args(["setup", "claude-code", "--dry-run"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Nothing to change."));

    // User scope for another agent goes to HOME.
    barnhouse(&root, &home)
        .args(["setup", "codex", "--scope", "user", "--yes"])
        .assert()
        .success();
    let codex = fs::read_to_string(home.join(".codex/config.toml")).unwrap();
    assert!(codex.contains("[mcp_servers.barnhouse]"), "{codex}");

    barnhouse(&root, &home)
        .args(["setup", "claude-code", "--remove", "--yes"])
        .assert()
        .success();
    let settings: Value =
        serde_json::from_str(&fs::read_to_string(root.join(".claude/settings.json")).unwrap())
            .unwrap();
    assert!(settings.get("hooks").is_none(), "{settings}");
    // Backups of the files that existed.
    let backups = root.join(".barnhouse/backups/setup");
    assert!(fs::read_dir(&backups).unwrap().count() >= 1);

    barnhouse(&root, &home)
        .args(["setup", "vim"])
        .assert()
        .code(2);
    barnhouse(&root, &home)
        .args(["setup", "cursor", "--scope", "local", "--dry-run"])
        .assert()
        .code(2);
}

#[test]
fn setup_instructions_show_write_and_remove_only_the_block() {
    let (_tmp, root, home) = workspace();
    let mine = "# My rules\n\nkeep this\n";
    fs::write(root.join("AGENTS.md"), mine).unwrap();

    // Dry run: the exact diff, nothing written.
    barnhouse(&root, &home)
        .args(["setup", "codex", "--instructions", "--dry-run"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "AGENTS.md (instructions, modified)",
        ))
        .stdout(predicate::str::contains("+ <!-- barnhouse:begin"))
        .stdout(predicate::str::contains("barnhouse_trace"));
    assert_eq!(fs::read_to_string(root.join("AGENTS.md")).unwrap(), mine);

    // Without a terminal and without --yes nothing is written.
    barnhouse(&root, &home)
        .args(["setup", "codex", "--instructions"])
        .write_stdin("y\n")
        .assert()
        .code(2);
    assert_eq!(fs::read_to_string(root.join("AGENTS.md")).unwrap(), mine);

    barnhouse(&root, &home)
        .args(["setup", "codex", "--instructions", "--yes"])
        .assert()
        .success()
        .stdout(predicate::str::contains("backup:"));
    let text = fs::read_to_string(root.join("AGENTS.md")).unwrap();
    assert!(text.starts_with(mine) && text.contains("<!-- barnhouse:end -->"));

    barnhouse(&root, &home)
        .args(["setup", "codex", "--instructions", "--dry-run"])
        .assert()
        .success()
        .stdout(predicate::str::contains("instructions already present"));

    // Nothing outside the real home was touched.
    assert!(!home.join(".codex").exists());

    barnhouse(&root, &home)
        .args(["setup", "codex", "--remove", "--yes"])
        .assert()
        .success();
    assert_eq!(fs::read_to_string(root.join("AGENTS.md")).unwrap(), mine);
}

/// Settings from before Phase 34b: one awaited `PostToolUse` group.
#[test]
fn older_claude_code_hooks_are_reported_updated_and_removed() {
    let (_tmp, root, home) = workspace();
    let path = root.join(".claude/settings.json");
    let run = |args: &[&str]| {
        barnhouse(&root, &home).args(args).assert().success();
    };
    let read = || -> Value { serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap() };
    let doctor = || {
        let out = barnhouse(&root, &home).arg("doctor").output().unwrap();
        String::from_utf8(out.stdout).unwrap()
    };
    run(&["setup", "claude-code", "--yes"]);
    let current = read();
    assert!(!doctor().contains("out of date"));

    let mut old = current.clone();
    let post = old["hooks"]["PostToolUse"].as_array_mut().unwrap();
    post.truncate(1);
    post[0]["matcher"] = "Write|Edit|MultiEdit|NotebookEdit|Read|Grep|Glob|Bash".into();
    fs::write(&path, old.to_string()).unwrap();
    assert!(doctor().contains("out of date"));

    run(&["setup", "claude-code", "--yes"]);
    assert_eq!(read()["hooks"], current["hooks"]);
    for settings in [old, current] {
        fs::write(&path, settings.to_string()).unwrap();
        run(&["setup", "claude-code", "--remove", "--yes"]);
        assert!(read().get("hooks").is_none());
    }
}

#[test]
fn setup_skill_writes_pinned_text_warns_in_doctor_and_is_removed() {
    let (_tmp, root, home) = workspace();
    let skill = root.join(".claude/skills/barnhouse/SKILL.md");
    // Dry run shows it; nothing is written.
    barnhouse(&root, &home)
        .args(["setup", "opencode", "--skill", "--dry-run"])
        .assert()
        .success()
        .stdout(predicate::str::contains("SKILL.md (skill, new file)"))
        .stdout(predicate::str::contains("unmeasured"));
    assert!(!skill.exists());

    barnhouse(&root, &home)
        .args(["setup", "claude-code", "--skill", "--yes"])
        .assert()
        .success();
    let text = fs::read_to_string(&skill).unwrap();
    assert!(text.starts_with("---\nname: barnhouse\n"));
    let ws = shell_quoted(&root);
    assert!(
        text.contains(&format!("--workspace {ws} context compile")),
        "{text}"
    );
    assert!(!text.contains("{{cli}}"));

    let doctor = || {
        let out = barnhouse(&root, &home).arg("doctor").output().unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    assert!(!doctor().contains("skill outdated"));
    // Editing it makes doctor warn, and setup refuses to overwrite it.
    fs::write(&skill, format!("{text}\nmy note\n")).unwrap();
    assert!(doctor().contains("skill outdated"));
    barnhouse(&root, &home)
        .args(["setup", "claude-code", "--skill", "--yes"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("--force"));
    barnhouse(&root, &home)
        .args(["setup", "claude-code", "--skill", "--force", "--yes"])
        .assert()
        .success();
    assert_eq!(fs::read_to_string(&skill).unwrap(), text);

    barnhouse(&root, &home)
        .args(["setup", "claude-code", "--skill", "--remove", "--yes"])
        .assert()
        .success();
    assert!(!skill.exists());
}

#[test]
fn setup_skill_user_scope_and_unsupported_agents() {
    let (_tmp, root, home) = workspace();
    barnhouse(&root, &home)
        .args([
            "setup",
            "claude-code",
            "--scope",
            "user",
            "--skill",
            "--yes",
        ])
        .assert()
        .success();
    let text = fs::read_to_string(home.join(".claude/skills/barnhouse/SKILL.md")).unwrap();
    assert!(
        text.contains(&format!("--workspace {}", shell_quoted(&root))),
        "{text}"
    );
    for agent in ["cursor", "codex", "gemini"] {
        barnhouse(&root, &home)
            .args(["setup", agent, "--skill", "--dry-run"])
            .assert()
            .failure()
            .stderr(predicate::str::contains(
                "--skill is for claude-code and opencode",
            ));
    }
    // --force needs --skill.
    barnhouse(&root, &home)
        .args(["setup", "claude-code", "--force", "--dry-run"])
        .assert()
        .failure();
}

// ---- 42C8b: `--per-project` (opt-in unpinned user scope, ADR 0075) ----

/// `barnhouse` with its own trust record `cfg`.
fn barnhouse_cfg(cwd: &Path, home: &Path, cfg: &Path) -> Command {
    let mut cmd = barnhouse(cwd, home);
    cmd.env("BARNHOUSE_CONFIG_DIR", cfg);
    cmd
}

/// `setup` and `doctor` in `root`, named with `--workspace` the way a user
/// bootstraps before anything is trusted.
fn pinned(root: &Path, home: &Path, cfg: &Path) -> Command {
    let mut cmd = barnhouse_cfg(root, home, cfg);
    cmd.arg("--workspace").arg(root);
    cmd
}

/// The roots in the trust record `cfg`.
fn trusted_roots(cwd: &Path, home: &Path, cfg: &Path) -> Vec<String> {
    let out = barnhouse_cfg(cwd, home, cfg)
        .args(["workspace", "trusted", "--json"])
        .output()
        .unwrap();
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    v["data"]["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["root"].as_str().unwrap().to_owned())
        .collect()
}

/// A workspace that is NOT in the trust record `cfg` (it is in the test
/// binary's shared one, from `init`).
fn setup_fixture() -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
    let (tmp, root, home) = workspace();
    let cfg = tmp.path().join("cfg");
    (tmp, root, home, cfg)
}

#[test]
fn per_project_plan_shows_trust_before_confirmation_and_records_it_after() {
    let (_tmp, root, home, cfg) = setup_fixture();
    let settings = home.join(".gemini/settings.json");
    let args = ["setup", "gemini", "--scope", "user", "--per-project"];

    // The plan shows the trust line and the note; a dry run changes nothing.
    pinned(&root, &home, &cfg)
        .args(args)
        .arg("--dry-run")
        .assert()
        .success()
        .stdout(predicate::str::contains(format!(
            "note: trust: {}",
            root.display()
        )))
        .stdout(predicate::str::contains(
            "note: Projects without a trusted Barnhouse workspace get a server that explains how to trust one.",
        ))
        .stdout(predicate::str::contains("\"args\": ["))
        // The entry is unpinned (the review's own text mentions the flag).
        .stdout(predicate::str::contains("\"--workspace\"").not());
    assert!(!settings.exists());
    assert!(trusted_roots(&root, &home, &cfg).is_empty());

    // Without a terminal and without --yes: not confirmed, nothing written,
    // nothing trusted.
    pinned(&root, &home, &cfg)
        .args(args)
        .write_stdin("y\n")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--yes"));
    assert!(!settings.exists());
    assert!(trusted_roots(&root, &home, &cfg).is_empty());

    // A trust file this user cannot rely on refuses the whole setup: no entry
    // is written without the trust it names.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::create_dir_all(&cfg).unwrap();
        fs::set_permissions(&cfg, fs::Permissions::from_mode(0o700)).unwrap();
        let file = cfg.join("trusted-workspaces.toml");
        fs::write(&file, "version = 1\n").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o666)).unwrap();
        pinned(&root, &home, &cfg)
            .args(args)
            .arg("--yes")
            .assert()
            .failure()
            .stderr(predicate::str::contains("trust file cannot be used"));
        assert!(!settings.exists());
        fs::remove_file(&file).unwrap();
    }

    // Confirmed: the entry is written without --workspace and the root is trusted.
    pinned(&root, &home, &cfg)
        .args(args)
        .arg("--yes")
        .assert()
        .success()
        .stdout(predicate::str::contains("wrote"))
        .stdout(predicate::str::contains("trusted"));
    let entry: Value = serde_json::from_str(&fs::read_to_string(&settings).unwrap()).unwrap();
    assert_eq!(
        entry["mcpServers"]["barnhouse"]["args"],
        serde_json::json!(["mcp", "serve"])
    );
    assert_eq!(
        trusted_roots(&root, &home, &cfg),
        [root.display().to_string()]
    );

    // Again: nothing to change, already trusted.
    pinned(&root, &home, &cfg)
        .args(args)
        .arg("--yes")
        .assert()
        .success()
        .stdout(predicate::str::contains("already trusted"));
}

#[test]
fn per_project_opencode_prints_the_unpinned_command_and_trusts_on_yes() {
    let (_tmp, root, home, cfg) = setup_fixture();
    let args = ["setup", "opencode", "--scope", "user", "--per-project"];
    let out = pinned(&root, &home, &cfg)
        .args(args)
        .arg("--dry-run")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{text}");
    let printed = text
        .lines()
        .find(|l| l.contains("opencode mcp add barnhouse --global --"))
        .unwrap_or_else(|| panic!("{text}"));
    assert!(printed.ends_with(" mcp serve"), "{printed}");
    assert!(text.contains(&format!("note: trust: {}", root.display())));
    assert!(trusted_roots(&root, &home, &cfg).is_empty());

    // Nothing to write, but the trust still needs a confirmation.
    pinned(&root, &home, &cfg)
        .args(args)
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--yes"));
    assert!(trusted_roots(&root, &home, &cfg).is_empty());
    pinned(&root, &home, &cfg)
        .args(args)
        .arg("--yes")
        .assert()
        .success();
    assert_eq!(
        trusted_roots(&root, &home, &cfg),
        [root.display().to_string()]
    );
    // User-scope OpenCode config is never written.
    assert!(!home.join(".config").exists());

    // Default stays pinned and trusts nothing.
    let (_tmp, root, home, cfg) = setup_fixture();
    pinned(&root, &home, &cfg)
        .args(["setup", "opencode", "--scope", "user", "--dry-run"])
        .assert()
        .success()
        .stdout(predicate::str::contains("mcp serve --workspace"))
        .stdout(predicate::str::contains("note: trust:").not());
}

#[test]
fn per_project_is_refused_by_the_cli_for_the_other_agents_and_scopes() {
    let (_tmp, root, home, cfg) = setup_fixture();
    for args in [
        &["claude-code", "--scope", "user"][..],
        &["cursor", "--scope", "user"],
        &["codex", "--scope", "user"],
        &["claude-code"],
        &["gemini"],
        &["opencode", "--scope", "project"],
    ] {
        let out = pinned(&root, &home, &cfg)
            .arg("setup")
            .args(args)
            .args(["--per-project", "--yes"])
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {err}");
        assert!(
            err.contains("ADR 0073") && err.contains("ADR 0075"),
            "{args:?}: {err}"
        );
    }
    assert!(trusted_roots(&root, &home, &cfg).is_empty());
    assert!(!home.join(".gemini").exists() && !home.join(".claude").exists());
    assert!(!home.join(".cursor").exists() && !home.join(".codex").exists());
    // Removing has nothing to unpin.
    pinned(&root, &home, &cfg)
        .args([
            "setup",
            "gemini",
            "--scope",
            "user",
            "--per-project",
            "--remove",
        ])
        .assert()
        .code(2);
}

#[test]
fn doctor_accepts_the_unpinned_entry_and_remove_takes_either_form() {
    let (_tmp, root, home, cfg) = setup_fixture();
    let settings = home.join(".gemini/settings.json");
    let gemini = |extra: &[&str]| {
        pinned(&root, &home, &cfg)
            .args(["setup", "gemini", "--scope", "user", "--yes"])
            .args(extra)
            .assert()
            .success();
    };
    gemini(&["--per-project"]);
    let out = pinned(&root, &home, &cfg).arg("doctor").output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        text.contains("agent configurations that mention Barnhouse are current"),
        "{text}"
    );
    assert!(text.contains("trusted on this computer"), "{text}");
    gemini(&["--remove"]);
    assert!(!fs::read_to_string(&settings).unwrap().contains("barnhouse"));

    // The pinned form is removed the same way.
    gemini(&[]);
    assert!(
        fs::read_to_string(&settings)
            .unwrap()
            .contains("--workspace")
    );
    gemini(&["--remove"]);
    assert!(!fs::read_to_string(&settings).unwrap().contains("barnhouse"));
}

/// Start the server exactly as Gemini would from `entry` (command and args from
/// the settings file), with `cwd` as its working directory and `cfg` as the
/// trust record; send one `barnhouse_search` call; return that call's result.
#[cfg(unix)]
fn serve_from_entry(entry: &Value, cwd: &Path, cfg: &Path) -> Value {
    use std::io::Write;
    use std::process::{Command as Std, Stdio};
    let e = &entry["mcpServers"]["barnhouse"];
    let args: Vec<&str> = e["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    let mut child = Std::new(e["command"].as_str().unwrap())
        .args(&args)
        .current_dir(cwd)
        .env("BARNHOUSE_CONFIG_DIR", cfg)
        .env_remove("BARNHOUSE_WORKSPACE")
        .env_remove("BARNHOUSE_LOG")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for m in [
        serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": { "name": "t", "version": "1" } } }),
        serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        serde_json::json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
            "name": "barnhouse_search", "arguments": { "query": "charge" } } }),
    ] {
        writeln!(stdin, "{m}").unwrap();
    }
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| serde_json::from_str::<Value>(l).unwrap())
        .find(|v| v["id"] == 2)
        .unwrap_or_else(|| panic!("no answer: {}", String::from_utf8_lossy(&out.stdout)))["result"]
        .clone()
}

/// End to end: the entry `setup --per-project` wrote starts, in a trusted
/// project (also from a subdirectory), a server that serves it; in a project
/// the user has not trusted it answers `untrusted_workspace`.
#[cfg(unix)]
#[test]
fn an_unpinned_gemini_entry_serves_a_trusted_project_and_explains_an_untrusted_one() {
    let (tmp, root, home, cfg) = setup_fixture();
    pinned(&root, &home, &cfg)
        .args([
            "setup",
            "gemini",
            "--scope",
            "user",
            "--per-project",
            "--yes",
        ])
        .assert()
        .success();
    let entry: Value =
        serde_json::from_str(&fs::read_to_string(home.join(".gemini/settings.json")).unwrap())
            .unwrap();
    assert!(!entry.to_string().contains("--workspace"));

    // Trusted: the workspace is found from the working directory and used.
    fs::create_dir_all(root.join("sub")).unwrap();
    for cwd in [root.clone(), root.join("sub")] {
        let r = serve_from_entry(&entry, &cwd, &cfg);
        assert_ne!(r["isError"], true, "{}: {r}", cwd.display());
        assert!(
            r["structuredContent"]["error"].is_null() && r.get("content").is_some(),
            "{r}"
        );
    }

    // Another project with a workspace of its own that this user never trusted
    // (made with a different trust record).
    let other = fs::canonicalize(tmp.path()).unwrap().join("other");
    fs::create_dir_all(&other).unwrap();
    let other_cfg = tmp.path().join("other-cfg");
    barnhouse_cfg(&other, &home, &other_cfg)
        .args(["init", "--id", "other", "-q"])
        .assert()
        .success();
    assert!(!trusted_roots(&root, &home, &cfg).contains(&other.display().to_string()));
    let r = serve_from_entry(&entry, &other, &cfg);
    assert_eq!(r["isError"], true, "{r}");
    assert_eq!(
        r["structuredContent"]["error"]["kind"],
        "untrusted_workspace"
    );
    let text = r["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("barnhouse workspace trust"), "{text}");
}

// ---- 42C8b round 2: the review, the JSON field, the hints ----

const GEMINI_PER_PROJECT: [&str; 5] = ["setup", "gemini", "--scope", "user", "--per-project"];

/// `workspace trust`'s review comes before the plan and the prompt's question,
/// in `--yes` output and in a dry run; a broken configuration stops setup
/// with nothing written or trusted.
#[test]
fn per_project_shows_the_trust_review_and_refuses_a_broken_config() {
    let (_tmp, root, home, cfg) = setup_fixture();
    let config = root.join(".barnhouse/config.toml");
    let good = fs::read_to_string(&config).unwrap();
    fs::write(
        &config,
        format!(
            "{good}\n[knowledge]\nbackends = [\"codebase-memory\", \"native\"]\n[knowledge.codebase_memory]\ncommand = \"x\"\n"
        ),
    )
    .unwrap();
    let settings = home.join(".gemini/settings.json");
    for extra in ["--dry-run", "--yes"] {
        let out = pinned(&root, &home, &cfg)
            .args(GEMINI_PER_PROJECT)
            .arg(extra)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(out.status.success(), "{extra}: {text}");
        let review = text
            .find("Runs programs  codebase-memory: x")
            .unwrap_or_else(|| panic!("{extra}: {text}"));
        assert!(text.contains("Workspace      "), "{text}");
        assert!(review < text.find("Set up gemini").unwrap(), "{text}");
        if extra == "--dry-run" {
            assert!(!settings.exists());
            assert!(trusted_roots(&root, &home, &cfg).is_empty());
        }
    }
    assert_eq!(
        trusted_roots(&root, &home, &cfg),
        [root.display().to_string()]
    );

    // A configuration that does not parse: nothing written, nothing trusted.
    let (_tmp, root, home, cfg) = setup_fixture();
    fs::write(root.join(".barnhouse/config.toml"), "this is = [not toml\n").unwrap();
    pinned(&root, &home, &cfg)
        .args(GEMINI_PER_PROJECT)
        .arg("--yes")
        .assert()
        .failure();
    assert!(!home.join(".gemini").exists());
    assert!(trusted_roots(&root, &home, &cfg).is_empty());
}

/// An already trusted workspace with nothing to write still reports `trusted`
/// in JSON; after `untrust` the same command needs (and records) trust again
/// even though it has no file to write.
#[test]
fn per_project_json_reports_trust_and_survives_untrust_then_rerun() {
    let (_tmp, root, home, cfg) = setup_fixture();
    let json = |extra: &[&str]| -> Value {
        let out = pinned(&root, &home, &cfg)
            .args(GEMINI_PER_PROJECT)
            .args(extra)
            .arg("--json")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let first = json(&["--yes"]);
    assert_eq!(first["data"]["trusted"]["added"], true, "{first}");
    assert_eq!(first["data"]["trusted"]["root"], root.display().to_string());
    // Nothing to write, already trusted.
    let again = json(&[]);
    assert_eq!(again["data"]["trusted"]["added"], false, "{again}");
    assert_eq!(again["data"]["files"], serde_json::json!([]));
    assert_eq!(again["data"]["trust"], root.display().to_string());
    // A dry run records and reports nothing.
    assert!(json(&["--dry-run"])["data"].get("trusted").is_none());

    // Untrust, rerun: no file to write, but trust is needed.
    barnhouse_cfg(&root, &home, &cfg)
        .args(["workspace", "untrust"])
        .arg(&root)
        .assert()
        .success();
    assert!(trusted_roots(&root, &home, &cfg).is_empty());
    pinned(&root, &home, &cfg)
        .args(GEMINI_PER_PROJECT)
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--yes"))
        .stderr(predicate::str::contains("record trust"));
    assert!(trusted_roots(&root, &home, &cfg).is_empty());
    let out = pinned(&root, &home, &cfg)
        .args(GEMINI_PER_PROJECT)
        .arg("--yes")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{text}");
    assert!(text.contains("Nothing to change."), "{text}");
    assert!(
        text.contains(&format!(
            "trusted {}. Undo with `barnhouse workspace untrust {}`.",
            root.display(),
            shell_quoted(&root)
        )),
        "{text}"
    );
    assert_eq!(
        trusted_roots(&root, &home, &cfg),
        [root.display().to_string()]
    );
}

/// The trust is recorded before the files are written; when writing fails,
/// the error says the workspace is now trusted and how to undo it.
#[cfg(unix)]
#[test]
fn a_failed_write_after_new_trust_says_the_workspace_is_trusted() {
    use std::os::unix::fs::PermissionsExt;
    let (_tmp, root, home, cfg) = setup_fixture();
    let dir = home.join(".gemini");
    fs::create_dir_all(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
    if fs::write(dir.join("probe"), "").is_ok() {
        eprintln!("skipped: permissions are not enforced (running as root?)");
        return;
    }
    let out = pinned(&root, &home, &cfg)
        .args(GEMINI_PER_PROJECT)
        .arg("--yes")
        .output()
        .unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(!out.status.success(), "{err}");
    assert!(
        err.contains("the workspace is now trusted; undo with `barnhouse workspace untrust"),
        "{err}"
    );
    assert!(!dir.join("settings.json").exists());
    assert_eq!(
        trusted_roots(&root, &home, &cfg),
        [root.display().to_string()]
    );
}
