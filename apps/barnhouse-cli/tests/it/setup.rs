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
