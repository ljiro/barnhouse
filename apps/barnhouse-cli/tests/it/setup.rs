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
        .env_remove("BARNHOUSE_WORKSPACE")
        .env_remove("BARNHOUSE_LOG");
    cmd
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
