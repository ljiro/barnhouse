//! Contract tests for the `barnhouse` binary: exit codes, JSON envelope and
//! end-to-end M1 workflows. Each test uses an isolated temporary directory.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use std::fs;

use predicates::prelude::*;
use serde_json::Value;

use crate::common::barnhouse;

fn json_of(output: &[u8]) -> Value {
    serde_json::from_slice(output).unwrap_or_else(|e| {
        panic!(
            "stdout is not JSON ({e}): {}",
            String::from_utf8_lossy(output)
        )
    })
}

#[test]
fn version_and_help() {
    let tmp = tempfile::tempdir().unwrap();
    barnhouse(tmp.path())
        .arg("--version")
        .assert()
        .success()
        .stdout(predicate::str::starts_with("barnhouse "));
    barnhouse(tmp.path())
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("init").and(predicate::str::contains("doctor")));
}

#[test]
fn usage_error_exits_2() {
    let tmp = tempfile::tempdir().unwrap();
    barnhouse(tmp.path()).arg("frobnicate").assert().code(2);
}

#[test]
fn init_status_doctor_config_round_trip() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();

    let out = barnhouse(root)
        .args([
            "init",
            "--id",
            "main-workspace",
            "--name",
            "Main Software Workspace",
            "--json",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v = json_of(&out);
    assert_eq!(v["ok"], true);
    assert_eq!(v["schema_version"], 1);
    assert_eq!(v["data"]["workspace"]["id"], "main-workspace");
    assert_eq!(v["data"]["resumed"], false);

    assert!(root.join(".barnhouse/config.toml").is_file());
    assert!(root.join(".barnhouse/state/barnhouse.db").is_file());
    assert!(root.join(".barnhouse/cache").is_dir());
    assert!(root.join(".barnhouse/logs").is_dir());
    for d in ["architecture", "decisions", "contracts", "tasks"] {
        assert!(root.join(".barnhouse-context").join(d).is_dir(), "{d}");
    }

    // Status from a nested subdirectory discovers the workspace.
    let nested = root.join("some/sub/dir");
    fs::create_dir_all(&nested).unwrap();
    let out = barnhouse(&nested)
        .args(["workspace", "status", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v = json_of(&out);
    assert_eq!(v["data"]["workspace"]["name"], "Main Software Workspace");
    assert_eq!(v["data"]["event_count"], 1);
    assert_eq!(
        v["data"]["schema"]["current_version"],
        v["data"]["schema"]["latest_version"]
    );

    barnhouse(root)
        .args(["workspace", "status"])
        .assert()
        .success()
        .stdout(predicate::str::contains("main-workspace"));

    let out = barnhouse(root)
        .args(["doctor", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v = json_of(&out);
    assert_eq!(v["data"]["ok"], true);

    barnhouse(root)
        .args(["config", "show"])
        .assert()
        .success()
        .stdout(predicate::str::contains("id = \"main-workspace\""));
    let out = barnhouse(root)
        .args(["config", "show", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert_eq!(json_of(&out)["data"]["indexing"]["max_parallel_parsers"], 4);
}

#[test]
fn workspace_flag_and_env_select_workspace() {
    let tmp = tempfile::tempdir().unwrap();
    let ws = tmp.path().join("ws");
    let elsewhere = tmp.path().join("elsewhere");
    fs::create_dir_all(&ws).unwrap();
    fs::create_dir_all(&elsewhere).unwrap();
    barnhouse(&ws)
        .args(["init", "--id", "w"])
        .assert()
        .success();

    barnhouse(&elsewhere)
        .args(["--workspace"])
        .arg(&ws)
        .args(["workspace", "status"])
        .assert()
        .success();
    barnhouse(&elsewhere)
        .env("BARNHOUSE_WORKSPACE", &ws)
        .args(["doctor"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Healthy."));
}

#[test]
fn init_defaults_id_from_directory_name() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Dev Workspace");
    fs::create_dir(&root).unwrap();
    let out = barnhouse(tmp.path())
        .arg("init")
        .arg(&root)
        .arg("--json")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert_eq!(json_of(&out)["data"]["workspace"]["id"], "dev-workspace");
}

#[test]
fn reinit_exits_5_and_preserves_config() {
    let tmp = tempfile::tempdir().unwrap();
    barnhouse(tmp.path())
        .args(["init", "--id", "a"])
        .assert()
        .success();
    let before = fs::read(tmp.path().join(".barnhouse/config.toml")).unwrap();
    let out = barnhouse(tmp.path())
        .args(["init", "--id", "b", "--json"])
        .assert()
        .code(5)
        .get_output()
        .stdout
        .clone();
    let v = json_of(&out);
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["kind"], "already_exists");
    assert_eq!(
        fs::read(tmp.path().join(".barnhouse/config.toml")).unwrap(),
        before
    );
}

#[test]
fn invalid_id_exits_2() {
    let tmp = tempfile::tempdir().unwrap();
    barnhouse(tmp.path())
        .args(["init", "--id", "Not Valid"])
        .assert()
        .code(2)
        .stderr(predicate::str::contains("invalid workspace id"));
}

#[test]
fn outside_workspace_exits_4() {
    let tmp = tempfile::tempdir().unwrap();
    for args in [
        &["workspace", "status"][..],
        &["doctor"][..],
        &["config", "show"][..],
    ] {
        barnhouse(tmp.path())
            .args(args)
            .assert()
            .code(4)
            .stderr(predicate::str::contains("barnhouse init"));
    }
    let out = barnhouse(tmp.path())
        .args(["workspace", "status", "--json"])
        .assert()
        .code(4)
        .get_output()
        .stdout
        .clone();
    let v = json_of(&out);
    assert_eq!(v["error"]["kind"], "not_a_workspace");
    assert!(v["error"].get("hint").is_none(), "{v}");
    barnhouse(tmp.path())
        .args(["workspace", "status"])
        .assert()
        .code(4)
        .stderr(predicate::str::contains("hint:").not());
}

#[test]
fn invalid_config_exits_3_with_diagnostics() {
    let tmp = tempfile::tempdir().unwrap();
    barnhouse(tmp.path())
        .args(["init", "--id", "a"])
        .assert()
        .success();
    fs::write(
        tmp.path().join(".barnhouse/config.toml"),
        "version = 1\n[workspace]\nid = \"a\"\nname = \"A\"\n[context]\ndefault_token_budget = 50000\n",
    )
    .unwrap();

    let out = barnhouse(tmp.path())
        .args(["workspace", "status", "--json"])
        .assert()
        .code(3)
        .get_output()
        .stdout
        .clone();
    let v = json_of(&out);
    assert_eq!(v["error"]["kind"], "invalid_config");
    assert_eq!(
        v["error"]["diagnostics"][0]["key"],
        "context.default_token_budget"
    );
    assert!(
        v["error"]["hint"].as_str().unwrap().contains("doctor"),
        "{v}"
    );
    barnhouse(tmp.path())
        .args(["workspace", "status"])
        .assert()
        .code(3)
        .stderr(predicate::str::contains("\nhint: `barnhouse doctor`"));

    barnhouse(tmp.path())
        .arg("doctor")
        .assert()
        .code(7)
        .stdout(predicate::str::contains("FAIL"));
}

#[test]
fn newer_config_version_is_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    barnhouse(tmp.path())
        .args(["init", "--id", "a"])
        .assert()
        .success();
    fs::write(tmp.path().join(".barnhouse/config.toml"), "version = 3\n").unwrap();
    barnhouse(tmp.path())
        .args(["config", "show"])
        .assert()
        .code(3)
        .stderr(predicate::str::contains("upgrade Barnhouse"));
}

#[test]
fn doctor_detects_missing_database_without_recreating_it() {
    let tmp = tempfile::tempdir().unwrap();
    barnhouse(tmp.path())
        .args(["init", "--id", "a"])
        .assert()
        .success();
    let state = tmp.path().join(".barnhouse/state");
    for entry in fs::read_dir(&state).unwrap() {
        fs::remove_file(entry.unwrap().path()).unwrap();
    }
    barnhouse(tmp.path()).arg("doctor").assert().code(7);
    assert!(!state.join("barnhouse.db").exists());
    barnhouse(tmp.path())
        .args(["workspace", "status"])
        .assert()
        .code(6)
        .stderr(predicate::str::contains("database not found"));
}

#[test]
fn quiet_suppresses_human_output() {
    let tmp = tempfile::tempdir().unwrap();
    barnhouse(tmp.path())
        .args(["init", "--id", "a", "--quiet"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty());
}

#[test]
fn logs_go_to_stderr_not_stdout() {
    let tmp = tempfile::tempdir().unwrap();
    let assert = barnhouse(tmp.path())
        .args(["init", "--id", "a", "--json", "-vv"])
        .assert()
        .success();
    let output = assert.get_output();
    json_of(&output.stdout); // stdout must remain a single valid JSON document
    assert!(String::from_utf8_lossy(&output.stderr).contains("workspace initialized"));
}

#[test]
fn config_schema_is_printed() {
    let tmp = tempfile::tempdir().unwrap();
    let out = barnhouse(tmp.path())
        .args(["config", "schema"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v = json_of(&out);
    assert!(v["properties"]["workspace"].is_object());
}

#[test]
fn legacy_config_sections_warn_but_keep_working() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    barnhouse(root)
        .args(["init", "--id", "legacy", "-q"])
        .assert()
        .success();
    let cfg = root.join(".barnhouse/config.toml");
    let mut text = fs::read_to_string(&cfg).unwrap();
    assert!(
        !text.contains("[orchestration]"),
        "new configs omit deprecated sections"
    );
    // The removed keys load only in a version 1 file.
    text = text.replacen("version = 2", "version = 1", 1);
    text.push_str(
        "\n[context]\ndefault_token_budget = 8000\nmax_token_budget = 20000\ninclude_provenance = true\n\n[orchestration]\nmax_parallel_agents = 2\nrequire_plan_approval = true\nrequire_merge_approval = true\n",
    );
    fs::write(&cfg, &text).unwrap();

    let out = barnhouse(root)
        .args(["workspace", "status", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let warnings = json_of(&out)["data"]["warnings"].to_string();
    assert!(warnings.contains("orchestration"), "{warnings}");
    assert!(
        !warnings.contains("context"),
        "[context] is used now: {warnings}"
    );

    let out = barnhouse(root)
        .args(["doctor", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v = json_of(&out);
    let check = v["data"]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "config.deprecations")
        .unwrap()
        .clone();
    assert_eq!(check["status"], "warn");

    barnhouse(root)
        .args(["config", "show"])
        .assert()
        .success()
        .stdout(predicate::str::contains("[orchestration]"))
        .stderr(predicate::str::contains(
            "warning: config.toml orchestration",
        ));
    // The file is never rewritten.
    assert_eq!(fs::read_to_string(&cfg).unwrap(), text);
}

#[test]
fn doctor_reports_unindexed_repositories_and_the_mcp_handshake() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    barnhouse(root)
        .args(["init", "--id", "ws", "-q"])
        .assert()
        .success();
    let repo = root.join("app");
    fs::create_dir(&repo).unwrap();
    fs::write(repo.join("a.ts"), "export const a = 1;\n").unwrap();
    for args in [
        &["init", "-q"][..],
        &["add", "-A"],
        &[
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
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
    let check = |id: &str| {
        let out = barnhouse(root)
            .args(["doctor", "--json"])
            .assert()
            .get_output()
            .stdout
            .clone();
        json_of(&out)["data"]["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["id"] == id)
            .unwrap_or_else(|| panic!("no check {id}"))
            .clone()
    };
    let c = check("index.coverage");
    assert_eq!(c["status"], "warn");
    assert!(c["detail"].as_str().unwrap().contains("never indexed: app"));
    let h = check("mcp.handshake");
    assert_eq!(h["status"], "pass");
    assert!(h["detail"].as_str().unwrap().contains("tools"));

    barnhouse(root).args(["index", "-q"]).assert().success();
    assert_eq!(check("index.coverage")["status"], "pass");
}

#[test]
fn argument_errors_use_the_json_envelope_with_json() {
    let tmp = tempfile::tempdir().unwrap();
    let out = barnhouse(tmp.path())
        .args(["--json", "no-such-command"])
        .assert()
        .code(2)
        .get_output()
        .clone();
    let v = json_of(&out.stdout);
    assert_eq!(v["ok"], false);
    assert_eq!(v["error"]["kind"], "invalid_input");
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("no-such-command")
    );
    // Without --json, clap's text on stderr; --help and --version are unchanged.
    barnhouse(tmp.path())
        .arg("no-such-command")
        .assert()
        .code(2)
        .stdout("")
        .stderr(predicate::str::contains("no-such-command"));
    barnhouse(tmp.path())
        .args(["--json", "--version"])
        .assert()
        .success()
        .stdout(predicate::str::contains("barnhouse"));
}
