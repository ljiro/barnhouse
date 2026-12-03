//! Contract tests for `barnhouse db backup` and `barnhouse db restore`.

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

fn make_repo(dir: &Path) {
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("src/a.ts"), "export const a = 1;\n").unwrap();
    for args in [
        &["init", "-q"][..],
        &["add", "-A"][..],
        &["commit", "-q", "-m", "init"][..],
    ] {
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
        assert!(ok);
    }
}

fn workspace(id: &str) -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap().join("ws");
    fs::create_dir(&root).unwrap();
    barnhouse(&root)
        .args(["init", "--id", id, "-q"])
        .assert()
        .success();
    make_repo(&root.join("a"));
    barnhouse(&root)
        .args(["repo", "add", "a", "-q"])
        .assert()
        .success();
    (tmp, root)
}

fn events(root: &Path) -> u64 {
    json(barnhouse(root).args(["workspace", "status"]), 0)["data"]["event_count"]
        .as_u64()
        .unwrap()
}

#[test]
fn backup_writes_a_copy_and_never_overwrites() {
    let (tmp, root) = workspace("ws");
    let dest = tmp.path().join("backups/ws.db");
    fs::create_dir_all(dest.parent().unwrap()).unwrap();
    let v = json(barnhouse(&root).args(["db", "backup"]).arg(&dest), 0);
    assert!(v["data"]["size_bytes"].as_u64().unwrap() > 0);
    assert!(dest.is_file());
    let v = json(barnhouse(&root).args(["db", "backup"]).arg(&dest), 5);
    assert_eq!(v["error"]["kind"], "already_exists");

    // Relative destinations resolve against the current directory.
    barnhouse(&root)
        .args(["db", "backup", "../rel.db"])
        .assert()
        .success();
    assert!(tmp.path().join("rel.db").is_file());
}

#[test]
fn backup_refuses_to_write_inside_a_repository() {
    let (_tmp, root) = workspace("ws");
    barnhouse(&root)
        .args(["db", "backup", "a/barnhouse.db"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("inside repository `a`"));
    assert!(!root.join("a/barnhouse.db").exists());
}

#[test]
fn restore_requires_confirmation_and_round_trips() {
    let (tmp, root) = workspace("ws");
    let snap = tmp.path().join("snap.db");
    barnhouse(&root)
        .args(["db", "backup"])
        .arg(&snap)
        .assert()
        .success();
    let before = events(&root);

    make_repo(&root.join("b"));
    barnhouse(&root)
        .args(["repo", "add", "b", "-q"])
        .assert()
        .success();
    assert_eq!(events(&root), before + 1);

    barnhouse(&root)
        .args(["db", "restore"])
        .arg(&snap)
        .assert()
        .code(2)
        .stderr(predicate::str::contains("--yes"));

    let v = json(
        barnhouse(&root).args(["db", "restore", "--yes"]).arg(&snap),
        0,
    );
    let pre = PathBuf::from(v["data"]["pre_restore_backup"].as_str().unwrap());
    assert!(pre.is_file());
    assert!(pre.starts_with(root.join(".barnhouse/state/backups")));
    assert_eq!(
        events(&root),
        before,
        "database content is back to the backup"
    );

    // config.toml is the registration source of truth and is untouched; the
    // next repository command reconciles observed state.
    let v = json(barnhouse(&root).args(["repo", "list"]), 0);
    assert_eq!(v["data"].as_array().unwrap().len(), 2);
    let v = json(barnhouse(&root).arg("doctor"), 0);
    assert_eq!(v["data"]["ok"], true, "{v:#}");
}

#[test]
fn restore_refuses_other_workspaces_and_invalid_files() {
    let (_t1, root) = workspace("alpha");
    let (t2, other) = workspace("beta");
    let foreign = t2.path().join("beta.db");
    barnhouse(&other)
        .args(["db", "backup"])
        .arg(&foreign)
        .assert()
        .success();

    barnhouse(&root)
        .args(["db", "restore", "--yes"])
        .arg(&foreign)
        .assert()
        .code(2)
        .stderr(predicate::str::contains("not `alpha`"));

    let junk = t2.path().join("junk.db");
    fs::write(&junk, "nope").unwrap();
    barnhouse(&root)
        .args(["db", "restore", "--yes"])
        .arg(&junk)
        .assert()
        .code(6);
    barnhouse(&root)
        .args(["db", "restore", "--yes", "missing.db"])
        .assert()
        .code(6);
}

#[test]
fn restore_refuses_while_indexing() {
    let (tmp, root) = workspace("ws");
    let snap = tmp.path().join("snap.db");
    barnhouse(&root)
        .args(["db", "backup"])
        .arg(&snap)
        .assert()
        .success();
    barnhouse(&root).args(["index", "-q"]).assert().success();

    let lock = fs::OpenOptions::new()
        .write(true)
        .open(root.join(".barnhouse/locks/index-a.lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let v = json(
        barnhouse(&root).args(["db", "restore", "--yes"]).arg(&snap),
        11,
    );
    assert_eq!(v["error"]["kind"], "busy");
}

#[test]
fn maintain_releases_removed_repositories_and_doctor_reports_size() {
    let (_tmp, root) = workspace("maint");
    barnhouse(&root).args(["index", "-q"]).assert().success();
    let doctor = barnhouse(&root).args(["doctor"]).assert().success();
    let text = String::from_utf8_lossy(&doctor.get_output().stdout).into_owned();
    assert!(text.contains("database.size"), "{text}");
    assert!(!text.contains("db maintain"), "{text}");

    barnhouse(&root)
        .args(["repo", "remove", "a", "-q"])
        .assert()
        .success();
    let doctor = barnhouse(&root).args(["doctor"]).assert().success();
    let text = String::from_utf8_lossy(&doctor.get_output().stdout).into_owned();
    assert!(text.contains("run `barnhouse db maintain`"), "{text}");

    let dry = json(barnhouse(&root).args(["db", "maintain", "--dry-run"]), 0);
    assert_eq!(dry["data"]["dry_run"], true);
    assert_eq!(dry["data"]["released_snapshots"], 1);
    let files = dry["data"]["unreferenced_file_versions"].as_u64().unwrap();
    assert!(files >= 1);
    let done = json(barnhouse(&root).args(["db", "maintain"]), 0);
    assert_eq!(
        done["data"]["unreferenced_file_versions"].as_u64(),
        Some(files)
    );
    let again = json(barnhouse(&root).args(["db", "maintain"]), 0);
    assert_eq!(again["data"]["unreferenced_file_versions"], 0);
    barnhouse(&root).args(["doctor"]).assert().success();
}
