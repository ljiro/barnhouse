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
    assert!(
        text.starts_with("#:schema ./config.schema.json\n# mine\nversion = 2 # format\n"),
        "{text}"
    );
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

// ---- 42U5: editor schema, `config path`, `config validate` ----

fn stdout_of(root: &Path, args: &[&str]) -> String {
    let out = barnhouse(root)
        .args(args)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    String::from_utf8(out).unwrap()
}

#[test]
fn init_writes_the_directive_and_the_matching_schema_file() {
    let tmp = tempfile::tempdir().unwrap();
    barnhouse(tmp.path())
        .args(["init", "--id", "w", "-q"])
        .assert()
        .success();
    let text = fs::read_to_string(config(tmp.path())).unwrap();
    assert_eq!(text.lines().next(), Some("#:schema ./config.schema.json"));
    assert!(text.contains("# Barnhouse workspace configuration."));
    let file = fs::read_to_string(tmp.path().join(".barnhouse/config.schema.json")).unwrap();
    assert_eq!(
        file,
        stdout_of(tmp.path(), &["config", "schema", "--config-version", "2"])
    );
    // `config show` is for reading: no directive.
    assert!(!stdout_of(tmp.path(), &["config", "show"]).contains("#:schema"));
    barnhouse(tmp.path())
        .args(["config", "validate"])
        .assert()
        .success();
}

#[test]
fn repo_add_keeps_the_directive_line() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    barnhouse(root)
        .args(["init", "--id", "w", "-q"])
        .assert()
        .success();
    let repo = root.join("app");
    fs::create_dir(&repo).unwrap();
    for args in [
        &["init", "-q"][..],
        &[
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "x",
        ],
    ] {
        let ok = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }
    barnhouse(root)
        .args(["repo", "add", "app", "-q"])
        .assert()
        .success();
    let text = fs::read_to_string(config(root)).unwrap();
    assert_eq!(text.lines().next(), Some("#:schema ./config.schema.json"));
    assert!(text.contains("[[repositories]]"), "{text}");
}

#[test]
fn migrate_writes_the_v2_schema_and_the_directive_once() {
    let tmp = workspace_with(V1);
    let schema = tmp.path().join(".barnhouse/config.schema.json");
    fs::remove_file(&schema).unwrap();
    barnhouse(tmp.path())
        .args(["config", "migrate", "--yes", "-q"])
        .assert()
        .success();
    assert_eq!(
        fs::read_to_string(&schema).unwrap(),
        stdout_of(tmp.path(), &["config", "schema", "--config-version", "2"])
    );
    let text = fs::read_to_string(config(tmp.path())).unwrap();
    assert_eq!(text.matches("#:schema").count(), 1);
    // A file that already has a directive keeps it (and only it).
    let own = "#:schema https://example.invalid/mine.json\nversion = 1\n[workspace]\nid = \"w\"\nname = \"W\"\n";
    let tmp = workspace_with(own);
    barnhouse(tmp.path())
        .args(["config", "migrate", "--yes", "-q"])
        .assert()
        .success();
    let text = fs::read_to_string(config(tmp.path())).unwrap();
    assert!(
        text.starts_with("#:schema https://example.invalid/mine.json\nversion = 2\n"),
        "{text}"
    );
    assert_eq!(text.matches("#:schema").count(), 1);
}

#[test]
fn schema_install_writes_the_file_and_never_touches_config_toml() {
    let tmp = workspace_with(V1);
    let schema = tmp.path().join(".barnhouse/config.schema.json");
    fs::remove_file(&schema).unwrap();
    barnhouse(tmp.path())
        .args(["config", "schema", "--install"])
        .assert()
        .success()
        .stdout(predicate::str::contains("#:schema ./config.schema.json"));
    assert_eq!(
        fs::read_to_string(&schema).unwrap(),
        stdout_of(tmp.path(), &["config", "schema", "--config-version", "2"])
    );
    assert_eq!(fs::read_to_string(config(tmp.path())).unwrap(), V1);
    barnhouse(tmp.path())
        .args(["config", "schema", "--install", "--config-version", "1"])
        .assert()
        .code(2);
}

#[cfg(unix)]
#[test]
fn schema_install_replaces_a_symlink_instead_of_following_it() {
    let tmp = workspace_with(V1);
    let victim = tmp.path().join("victim.txt");
    fs::write(&victim, "keep").unwrap();
    let schema = tmp.path().join(".barnhouse/config.schema.json");
    fs::remove_file(&schema).unwrap();
    std::os::unix::fs::symlink(&victim, &schema).unwrap();
    barnhouse(tmp.path())
        .args(["config", "schema", "--install", "-q"])
        .assert()
        .success();
    assert_eq!(fs::read_to_string(&victim).unwrap(), "keep");
    assert!(
        !fs::symlink_metadata(&schema)
            .unwrap()
            .file_type()
            .is_symlink()
    );
}

#[test]
fn no_other_command_changes_a_hand_written_config() {
    let text = "version = 2\n\n[workspace]\nid = \"w\"\nname = \"W\"\n";
    let tmp = workspace_with(text);
    for args in [
        &["config", "show"][..],
        &["config", "path"],
        &["config", "validate"],
        &["config", "schema"],
        &["config", "schema", "--install"],
        &["config", "migrate", "--yes"],
        &["doctor"],
        &["workspace", "status"],
    ] {
        let _ = barnhouse(tmp.path()).args(args).assert();
        assert_eq!(
            fs::read_to_string(config(tmp.path())).unwrap(),
            text,
            "{args:?}"
        );
    }
    // `init` on an initialized workspace refuses and leaves the file alone.
    barnhouse(tmp.path())
        .args(["init", "--id", "w"])
        .assert()
        .failure();
    assert_eq!(fs::read_to_string(config(tmp.path())).unwrap(), text);
}

#[test]
fn config_path_prints_the_absolute_path() {
    let tmp = workspace_with(V1);
    let want = fs::canonicalize(config(tmp.path())).unwrap();
    let plain = stdout_of(tmp.path(), &["config", "path"]);
    assert_eq!(plain.trim_end(), want.to_str().unwrap());
    assert!(Path::new(plain.trim_end()).is_absolute());
    let v: Value =
        serde_json::from_str(&stdout_of(tmp.path(), &["config", "path", "--json"])).unwrap();
    assert_eq!(v["data"]["path"], want.to_str().unwrap());
}

#[test]
fn validate_accepts_a_valid_file_and_rejects_an_invalid_one_with_all_diagnostics() {
    let tmp = workspace_with(V1);
    barnhouse(tmp.path())
        .args(["config", "validate"])
        .assert()
        .success()
        .stdout(predicate::str::contains("is valid (version 1)"));
    let v: Value =
        serde_json::from_str(&stdout_of(tmp.path(), &["config", "validate", "--json"])).unwrap();
    assert_eq!(v["data"]["valid"], true);

    // A FILE argument works outside any workspace and without a database.
    let other = tempfile::tempdir().unwrap();
    let bad = other.path().join("bad.toml");
    fs::write(
        &bad,
        "version = 2\n[workspace]\nid = \"BAD ID\"\nname = \"\"\n[storage]\ndatabase = \"../x.db\"\n",
    )
    .unwrap();
    barnhouse(other.path())
        .args(["config", "validate"])
        .arg(&bad)
        .assert()
        .code(3)
        .stderr(
            predicate::str::contains("workspace.id")
                .and(predicate::str::contains("storage.database")),
        );
    let out = barnhouse(other.path())
        .args(["config", "validate", "--json"])
        .arg(&bad)
        .assert()
        .code(3)
        .get_output()
        .stdout
        .clone();
    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["error"]["kind"], "invalid_config", "{v}");
    assert!(
        v["error"]["diagnostics"].as_array().unwrap().len() >= 2,
        "{v}"
    );
    // The file argument was not changed, and no database appeared.
    assert!(!other.path().join(".barnhouse").exists());

    let good = other.path().join("good.toml");
    fs::write(
        &good,
        "version = 2\n[workspace]\nid = \"w\"\nname = \"W\"\n",
    )
    .unwrap();
    barnhouse(other.path())
        .args(["config", "validate"])
        .arg(&good)
        .assert()
        .success();
}

// ---- 42U5 review fixes: bounded read, flattened output ----

#[test]
fn validate_of_a_missing_file_exits_with_the_io_code() {
    let tmp = tempfile::tempdir().unwrap();
    barnhouse(tmp.path())
        .args(["config", "validate", "nope.toml"])
        .assert()
        .code(8);
}

#[test]
fn validate_refuses_a_file_over_1_mib() {
    let tmp = tempfile::tempdir().unwrap();
    let big = tmp.path().join("big.toml");
    let mut text = String::from("version = 2\n");
    text.push_str(&"# padding padding padding\n".repeat(2 * 1024 * 1024 / 26));
    assert!(text.len() > 1024 * 1024 + 1);
    fs::write(&big, text).unwrap();
    barnhouse(tmp.path())
        .args(["config", "validate"])
        .arg(&big)
        .assert()
        .code(8)
        .stderr(predicate::str::contains("too large"));
}

#[cfg(unix)]
#[test]
fn validate_refuses_a_fifo_without_blocking() {
    let tmp = tempfile::tempdir().unwrap();
    let fifo = tmp.path().join("pipe.toml");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !made {
        eprintln!("skipped: mkfifo is not available");
        return;
    }
    barnhouse(tmp.path())
        .args(["config", "validate"])
        .arg(&fifo)
        .timeout(std::time::Duration::from_secs(20))
        .assert()
        .code(8)
        .stderr(predicate::str::contains("not a regular file"));
}

#[test]
fn validate_output_never_carries_an_escape_byte() {
    let tmp = tempfile::tempdir().unwrap();
    let bad = tmp.path().join("bad.toml");
    fs::write(&bad, "version = 2\na = \"\u{1b}]0;x\n").unwrap();
    let out = barnhouse(tmp.path())
        .args(["config", "validate"])
        .arg(&bad)
        .assert()
        .code(3)
        .get_output()
        .clone();
    assert!(!out.stdout.contains(&0x1b), "stdout has ESC");
    assert!(!out.stderr.contains(&0x1b), "stderr has ESC");
    // The same through invalid values and a hostile key in a diagnostic.
    let bad2 = tmp.path().join("bad2.toml");
    fs::write(
        &bad2,
        "version = 2\n[workspace]\nid = \"\u{1b}[31mX\"\nname = \"W\"\n",
    )
    .unwrap();
    let out = barnhouse(tmp.path())
        .args(["config", "validate"])
        .arg(&bad2)
        .assert()
        .code(3)
        .get_output()
        .clone();
    assert!(!out.stderr.contains(&0x1b) && !out.stdout.contains(&0x1b));
}
