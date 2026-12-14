//! `barnhouse config migrate` and the version 2 format (ADR 0065).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use std::fs;
use std::path::{Path, PathBuf};

use predicates::prelude::*;
use serde_json::Value;

use crate::common::barnhouse;

const V1: &str = "# mine\nversion = 1 # format\n\n[workspace]\nid = \"w\"\nname = \"W\"\n\n\
[indexing]\nwatch_files = true # off in practice\nmax_parallel_parsers = 2\n\n\
[orchestration]\nmax_parallel_agents = 3\n";

fn config(root: &Path) -> PathBuf {
    root.join(".barnhouse/config.toml")
}

fn workspace_with(text: &str) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    barnhouse(tmp.path())
        .args(["init", "--id", "w", "-q"])
        .assert()
        .success();
    fs::write(config(tmp.path()), text).unwrap();
    tmp
}

fn effective(root: &Path) -> Value {
    let out = barnhouse(root)
        .args(["config", "show", "--json", "-q"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    serde_json::from_slice(&out).unwrap()
}

#[test]
fn init_writes_version_2_without_removed_keys() {
    let tmp = tempfile::tempdir().unwrap();
    barnhouse(tmp.path())
        .args(["init", "--id", "w", "-q"])
        .assert()
        .success();
    let text = fs::read_to_string(config(tmp.path())).unwrap();
    assert!(text.contains("version = 2"), "{text}");
    assert!(!text.contains("watch_files") && !text.contains("incremental"));
    barnhouse(tmp.path())
        .args(["config", "migrate"])
        .assert()
        .success()
        .stdout(predicate::str::contains("already version 2"));
}

#[test]
fn dry_run_shows_the_diff_and_writes_nothing() {
    let tmp = workspace_with(V1);
    barnhouse(tmp.path())
        .args(["config", "migrate", "--dry-run"])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("- version = 1")
                .and(predicate::str::contains("+ version = 2")),
        )
        .stdout(predicate::str::contains(
            "Removes: orchestration, indexing.watch_files",
        ));
    assert_eq!(fs::read_to_string(config(tmp.path())).unwrap(), V1);
    assert!(!tmp.path().join(".barnhouse/backups/config").exists());
}

#[test]
fn without_a_terminal_it_asks_for_yes() {
    let tmp = workspace_with(V1);
    barnhouse(tmp.path())
        .args(["config", "migrate"])
        .write_stdin("")
        .assert()
        .failure()
        .stderr(predicate::str::contains("--yes"));
    assert_eq!(fs::read_to_string(config(tmp.path())).unwrap(), V1);
}

#[test]
fn yes_backs_up_then_writes_and_the_result_loads() {
    let tmp = workspace_with(V1);
    let mut before = effective(tmp.path());
    barnhouse(tmp.path())
        .args(["config", "migrate", "--yes"])
        .assert()
        .success()
        .stdout(predicate::str::contains("backup:"));
    let text = fs::read_to_string(config(tmp.path())).unwrap();
    assert!(text.starts_with("# mine\nversion = 2 # format\n"), "{text}");
    assert!(text.contains("max_parallel_parsers = 2"));
    assert!(!text.contains("watch_files") && !text.contains("orchestration"));
    // One backup, byte-identical to the old file.
    let dir = tmp.path().join(".barnhouse/backups/config");
    let stamps: Vec<_> = fs::read_dir(&dir).unwrap().collect();
    assert_eq!(stamps.len(), 1);
    let saved = stamps[0].as_ref().unwrap().path().join("config.toml");
    assert_eq!(fs::read_to_string(saved).unwrap(), V1);
    // Same effective settings (version and the removed keys aside).
    let mut after = effective(tmp.path());
    for v in [&mut before, &mut after] {
        let data = &mut v["data"];
        data["version"] = Value::Null;
        data["orchestration"] = Value::Null;
        data["indexing"]["watch_files"] = Value::Null;
        data["indexing"]["incremental"] = Value::Null;
    }
    assert_eq!(before["data"], after["data"]);
    // Idempotent.
    barnhouse(tmp.path())
        .args(["config", "migrate", "--yes"])
        .assert()
        .success()
        .stdout(predicate::str::contains("already version 2"));
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    assert_eq!(fs::read_to_string(config(tmp.path())).unwrap(), text);
}

#[test]
fn version_2_with_a_removed_key_points_to_migrate() {
    let tmp = workspace_with(&V1.replace("version = 1", "version = 2"));
    barnhouse(tmp.path())
        .args(["config", "show"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "removed in config version 2; run `barnhouse config migrate`",
        ));
}

#[test]
fn a_broken_file_is_refused_and_left_alone() {
    for bad in [
        "version = 1\n[workspace\n",
        "version = 1\n[workspace]\nid = \"BAD ID\"\nname = \"W\"\n",
    ] {
        let tmp = workspace_with(bad);
        barnhouse(tmp.path())
            .args(["config", "migrate", "--yes"])
            .assert()
            .failure();
        assert_eq!(fs::read_to_string(config(tmp.path())).unwrap(), bad);
        assert!(!tmp.path().join(".barnhouse/backups/config").exists());
    }
}

#[test]
fn doctor_hints_at_migrate_for_a_version_1_file_with_removed_keys() {
    let tmp = workspace_with(V1);
    barnhouse(tmp.path())
        .arg("doctor")
        .assert()
        .stdout(predicate::str::contains("config migrate"));
    // Doctor never rewrites it.
    assert_eq!(fs::read_to_string(config(tmp.path())).unwrap(), V1);
}

#[test]
fn schema_follows_the_version_in_use_or_the_argument() {
    let tmp = workspace_with(V1);
    let schema = |args: &[&str]| -> Value {
        let out = barnhouse(tmp.path())
            .args(["config", "schema"])
            .args(args)
            .assert()
            .success()
            .get_output()
            .stdout
            .clone();
        serde_json::from_slice(&out).unwrap()
    };
    assert!(schema(&[])["properties"]["orchestration"].is_object());
    assert!(schema(&["--config-version", "2"])["properties"]["orchestration"].is_null());
    barnhouse(tmp.path())
        .args(["config", "schema", "--config-version", "7"])
        .assert()
        .failure();
}
