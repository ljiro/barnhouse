//! Contract tests for `barnhouse repo ...` (M2).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;

use assert_cmd::Command;
use predicates::prelude::*;
use serde_json::Value;

fn barnhouse(cwd: &Path) -> Command {
    let mut cmd = Command::new(assert_cmd::cargo::cargo_bin!("barnhouse"));
    cmd.current_dir(cwd)
        .env_remove("BARNHOUSE_WORKSPACE")
        .env_remove("BARNHOUSE_LOG");
    cmd
}

fn json(cmd: &mut Command, code: i32) -> Value {
    let out = cmd
        .arg("--json")
        .assert()
        .code(code)
        .get_output()
        .stdout
        .clone();
    serde_json::from_slice(&out)
        .unwrap_or_else(|e| panic!("not JSON ({e}): {}", String::from_utf8_lossy(&out)))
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

fn make_repo(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q"]);
    fs::write(dir.join("index.ts"), "export const x = 1;\n").unwrap();
    git(dir, &["add", "."]);
    git(dir, &["commit", "-q", "-m", "init"]);
}

fn workspace() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap().join("ws");
    fs::create_dir(&root).unwrap();
    barnhouse(&root)
        .args(["init", "--id", "ws", "-q"])
        .assert()
        .success();
    (tmp, root)
}

const REPOS: [&str; 5] = [
    "frontend",
    "backend",
    "auth-service",
    "database",
    "shared-library",
];

#[test]
fn acceptance_register_five_repositories_and_inspect() {
    let (_tmp, root) = workspace();
    for name in REPOS {
        make_repo(&root.join(name));
        let v = json(
            barnhouse(&root).args(["repo", "add", name, "--language", "typescript"]),
            0,
        );
        assert_eq!(v["data"]["repository"]["id"], name);
        assert_eq!(v["data"]["repository"]["status"], "active");
        assert_eq!(v["data"]["repository"]["config_path"], format!("./{name}"));
    }

    let v = json(barnhouse(&root).args(["repo", "list"]), 0);
    let list = v["data"].as_array().unwrap();
    assert_eq!(list.len(), 5);
    assert!(list.iter().all(|r| r["git"]["branch"] == "main"));

    barnhouse(&root)
        .args(["repo", "list"])
        .assert()
        .success()
        .stdout(predicate::str::contains("auth-service").and(predicate::str::contains("clean")));

    let v = json(barnhouse(&root).args(["repo", "status", "backend"]), 0);
    assert_eq!(
        v["data"]["git"]["head_commit"].as_str().map(str::len),
        Some(40)
    );

    let v = json(barnhouse(&root).args(["workspace", "status"]), 0);
    assert_eq!(v["data"]["configured_repositories"], 5);

    let v = json(barnhouse(&root).arg("doctor"), 0);
    assert_eq!(v["data"]["ok"], true, "{v:#}");
    let ids: Vec<&str> = v["data"]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    for id in [
        "git.available",
        "repositories.overlap",
        "repositories.paths",
        "repositories.records",
    ] {
        assert!(ids.contains(&id), "{id} missing from {ids:?}");
    }
}

#[test]
fn repo_add_error_codes() {
    let (tmp, root) = workspace();
    make_repo(&root.join("a"));
    fs::create_dir(root.join("plain")).unwrap();

    barnhouse(&root)
        .args(["repo", "add", "a"])
        .assert()
        .success();
    let v = json(barnhouse(&root).args(["repo", "add", "a"]), 5);
    assert_eq!(v["error"]["kind"], "already_exists");
    let v = json(barnhouse(&root).args(["repo", "add", "plain"]), 2);
    assert_eq!(v["error"]["kind"], "invalid_input");
    barnhouse(&root)
        .args(["repo", "add", "a", "--id", "Bad Id"])
        .assert()
        .code(2);

    let v = json(barnhouse(&root).args(["repo", "status", "ghost"]), 9);
    assert_eq!(v["error"]["kind"], "not_found");
    barnhouse(&root)
        .args(["repo", "remove", "ghost"])
        .assert()
        .code(9);

    // Outside any workspace.
    barnhouse(tmp.path())
        .args(["repo", "list"])
        .assert()
        .code(4);
}

#[test]
fn repo_remove_preserves_files() {
    let (_tmp, root) = workspace();
    make_repo(&root.join("r"));
    fs::write(root.join("r/wip.ts"), "uncommitted").unwrap();
    barnhouse(&root)
        .args(["repo", "add", "r"])
        .assert()
        .success();
    barnhouse(&root)
        .args(["repo", "remove", "r"])
        .assert()
        .success()
        .stdout(predicate::str::contains("were not modified"));
    assert_eq!(
        fs::read_to_string(root.join("r/wip.ts")).unwrap(),
        "uncommitted"
    );
    assert!(root.join("r/.git").is_dir());
    let v = json(barnhouse(&root).args(["repo", "list"]), 0);
    assert_eq!(v["data"].as_array().unwrap().len(), 0);
}

#[test]
fn remote_credentials_are_never_printed() {
    let (_tmp, root) = workspace();
    make_repo(&root.join("r"));
    git(
        &root.join("r"),
        &[
            "remote",
            "add",
            "origin",
            "https://bob:hunter2@example.invalid/r.git",
        ],
    );
    for args in [
        &["repo", "add", "r"][..],
        &["repo", "status", "r"][..],
        &["repo", "list", "--json"][..],
    ] {
        let out = barnhouse(&root)
            .args(args)
            .assert()
            .success()
            .get_output()
            .clone();
        let all = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(!all.contains("hunter2"), "credential leaked by {args:?}");
        assert!(all.contains("https://example.invalid/r.git"), "{all}");
    }
    let db = fs::read(root.join(".barnhouse/state/barnhouse.db")).unwrap();
    assert!(!String::from_utf8_lossy(&db).contains("hunter2"));
}

#[test]
fn missing_repository_shows_problem_and_doctor_warns() {
    let (tmp, root) = workspace();
    make_repo(&root.join("r"));
    barnhouse(&root)
        .args(["repo", "add", "r"])
        .assert()
        .success();
    fs::rename(root.join("r"), tmp.path().join("moved")).unwrap();

    let v = json(barnhouse(&root).args(["repo", "list"]), 0);
    assert_eq!(v["data"][0]["status"], "missing");
    let v = json(barnhouse(&root).arg("doctor"), 0);
    let paths = v["data"]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "repositories.paths")
        .unwrap()
        .clone();
    assert_eq!(paths["status"], "warn");
}

#[test]
fn hand_edited_config_with_traversal_is_handled() {
    let (tmp, root) = workspace();
    // A sibling repository referenced with `..` is allowed (explicit user choice)...
    make_repo(&tmp.path().join("sibling"));
    let cfg = root.join(".barnhouse/config.toml");
    let mut text = fs::read_to_string(&cfg).unwrap();
    text.push_str("\n[[repositories]]\nid = \"sibling\"\npath = \"../sibling\"\n");
    fs::write(&cfg, text).unwrap();
    let v = json(barnhouse(&root).args(["repo", "status", "sibling"]), 0);
    assert_eq!(v["data"]["status"], "active");
    assert_eq!(
        v["data"]["path"],
        fs::canonicalize(tmp.path().join("sibling"))
            .unwrap()
            .to_str()
            .unwrap()
    );
}
