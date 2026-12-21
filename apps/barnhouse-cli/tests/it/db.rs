//! Contract tests for `barnhouse db backup` and `barnhouse db restore`.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;

use predicates::prelude::*;

use crate::common::{barnhouse, json};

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
    assert!(
        v["error"]["hint"]
            .as_str()
            .unwrap()
            .contains("index status"),
        "{v}"
    );

    // Human mode: the hint is the last stderr line; the exit code is unchanged.
    barnhouse(&root)
        .args(["db", "restore", "--yes"])
        .arg(&snap)
        .assert()
        .code(11)
        .stderr(predicate::str::is_match(r"(?s)^error: .*\nhint: [^\n]+\n$").unwrap());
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

fn write_backup(path: &Path, bytes: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![b'x'; bytes]).unwrap();
}

fn check<'a>(doctor: &'a serde_json::Value, id: &str) -> &'a serde_json::Value {
    doctor["data"]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .unwrap_or_else(|| panic!("no check {id}: {doctor}"))
}

#[test]
fn prune_backups_keeps_the_newest_two_and_doctor_reports_them() {
    let (_tmp, root) = workspace("prune");
    barnhouse(&root).args(["index", "-q"]).assert().success();
    let dir = root.join(".barnhouse/state/backups");
    let stamps = [
        "20261201T000000000Z",
        "20261202T000000000Z",
        "20261203T000000000Z",
        "20261204T000000000Z",
    ];
    for s in stamps {
        write_backup(&dir.join(format!("pre-restore-{s}.db")), 4_000_000);
    }
    let manual = dir.join("my-own-backup.db");
    write_backup(&manual, 10);
    let outside = root.join("manual.db");
    write_backup(&outside, 10);
    // A user backup made with the command is never listed.
    let user = root.join("snap.db");
    barnhouse(&root)
        .args(["db", "backup"])
        .arg(&user)
        .assert()
        .success();

    let doctor = json(barnhouse(&root).arg("doctor"), 0);
    let c = check(&doctor, "backups.size");
    assert_eq!(c["status"], "warn", "{c}");
    assert!(
        c["detail"].as_str().unwrap().contains("4 pre-restore"),
        "{c}"
    );
    assert!(
        c["detail"].as_str().unwrap().contains("--prune-backups"),
        "{c}"
    );
    for id in [
        "index.freshness",
        "git.available",
        "database.size",
        "index.coverage",
    ] {
        check(&doctor, id);
    }

    // Without the flag, `maintain` reports exactly what it did before.
    let plain = json(barnhouse(&root).args(["db", "maintain"]), 0);
    assert!(plain["data"].get("backups").is_none(), "{plain}");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 4 + 1);

    let dry = json(
        barnhouse(&root).args(["db", "maintain", "--dry-run", "--prune-backups"]),
        0,
    );
    assert_eq!(dry["data"]["backups"]["dry_run"], true);
    assert_eq!(
        dry["data"]["backups"]["deleted"].as_array().unwrap().len(),
        2
    );
    assert!(dir.join("pre-restore-20261201T000000000Z.db").exists());

    let done = json(
        barnhouse(&root).args(["db", "maintain", "--prune-backups"]),
        0,
    );
    let deleted: Vec<String> = done["data"]["backups"]["deleted"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            Path::new(p.as_str().unwrap())
                .file_name()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(
        deleted,
        [
            "pre-restore-20261201T000000000Z.db",
            "pre-restore-20261202T000000000Z.db"
        ]
    );
    assert!(done["data"]["released_snapshots"].is_u64(), "{done}");
    assert!(!dir.join("pre-restore-20261202T000000000Z.db").exists());
    assert!(dir.join("pre-restore-20261203T000000000Z.db").exists());
    assert!(dir.join("pre-restore-20261204T000000000Z.db").exists());
    assert!(manual.exists() && outside.exists() && user.exists());

    // `--prune-backups=1` keeps one.
    let one = json(
        barnhouse(&root).args(["db", "maintain", "--prune-backups=1"]),
        0,
    );
    assert_eq!(
        one["data"]["backups"]["deleted"].as_array().unwrap().len(),
        1
    );
    assert!(dir.join("pre-restore-20261204T000000000Z.db").exists());

    // The one kept backup is still larger than the database: still a warning.
    let doctor = json(barnhouse(&root).arg("doctor"), 0);
    assert_eq!(check(&doctor, "backups.size")["status"], "warn");
    fs::remove_file(dir.join("pre-restore-20261204T000000000Z.db")).unwrap();
    let doctor = json(barnhouse(&root).arg("doctor"), 0);
    assert_eq!(check(&doctor, "backups.size")["status"], "pass");

    // Human output names the files.
    write_backup(&dir.join("pre-restore-20261205T000000000Z.db"), 10);
    write_backup(&dir.join("pre-restore-20261206T000000000Z.db"), 10);
    barnhouse(&root)
        .args(["db", "maintain", "--prune-backups=1"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Deleted 1 automatic backups"));
}

#[cfg(unix)]
#[test]
fn a_failed_backup_deletion_is_printed_and_exits_nonzero() {
    use std::os::unix::fs::PermissionsExt;
    let (_tmp, root) = workspace("prune-fail");
    let base = root.join(".barnhouse/backups/config");
    for s in ["2026-12-01T00-00-00-000Z", "2026-12-02T00-00-00-000Z"] {
        write_backup(&base.join(s).join("config.toml"), 5);
    }
    let dir = root.join(".barnhouse/state/backups");
    for s in ["20261201T000000000Z", "20261202T000000000Z"] {
        write_backup(&dir.join(format!("pre-restore-{s}.db")), 5);
    }
    fs::set_permissions(&base, fs::Permissions::from_mode(0o555)).unwrap();
    let locked = fs::create_dir(base.join("probe")).is_err();
    let out = barnhouse(&root)
        .args(["db", "maintain", "--prune-backups=1"])
        .assert();
    fs::set_permissions(&base, fs::Permissions::from_mode(0o755)).unwrap();
    if !locked {
        return; // running as root
    }
    let out = out.code(8);
    let text = String::from_utf8_lossy(&out.get_output().stdout).into_owned();
    assert!(text.contains("Deleted 1 automatic backups"), "{text}");
    assert!(text.contains("FAILED"), "{text}");
    assert!(!dir.join("pre-restore-20261201T000000000Z.db").exists());
}
