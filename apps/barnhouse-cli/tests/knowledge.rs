//! Contract tests for `barnhouse search`, `symbol`, `trace` and `impact`.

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

fn workspace() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap().join("ws");
    fs::create_dir(&root).unwrap();
    barnhouse(&root)
        .args(["init", "--id", "ws", "-q"])
        .assert()
        .success();
    let repos: &[(&str, &[(&str, &str)])] = &[
        (
            "frontend",
            &[(
                "src/api/users.ts",
                "export async function fetchUser(id: string) { return fetch(`/api/users/${id}`); }\n",
            )],
        ),
        (
            "backend",
            &[
                (
                    "src/users/model.ts",
                    "export interface UserRecord { id: string }\n",
                ),
                (
                    "src/users/service.ts",
                    "import { UserRecord } from './model';\nexport class UserService { find(id: string): UserRecord { return { id }; } }\n",
                ),
                (
                    "src/server.ts",
                    "import { UserService } from './users/service';\napp.get('/api/users/:id', (req, res) => res.json({}));\n",
                ),
            ],
        ),
        (
            "auth-service",
            &[(
                "src/verify.ts",
                "export function verifyToken(t: string) { return t.length > 0; }\n",
            )],
        ),
        (
            "billing",
            &[("src/invoice.ts", "export class Invoice { total = 0; }\n")],
        ),
        (
            "shared-library",
            &[("src/index.ts", "export type Id = string;\n")],
        ),
    ];
    for (name, files) in repos {
        let dir = root.join(name);
        for (path, content) in *files {
            let p = dir.join(path);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, content).unwrap();
        }
        git(&dir, &["init", "-q"]);
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "init"]);
        barnhouse(&root)
            .args(["repo", "add", name, "-q"])
            .assert()
            .success();
    }
    barnhouse(&root).args(["index", "-q"]).assert().success();
    (tmp, root)
}

#[test]
fn acceptance_cross_repository_search_trace_and_impact() {
    let (_tmp, root) = workspace();

    // A cross-repository engineering question: where are users handled?
    let v = json(barnhouse(&root).args(["search", "user"]), 0);
    let items = v["data"]["items"].as_array().unwrap();
    let repos: std::collections::BTreeSet<&str> = items
        .iter()
        .map(|i| i["repository_id"].as_str().unwrap())
        .collect();
    assert!(
        repos.contains("frontend") && repos.contains("backend"),
        "{repos:?}"
    );
    for i in items {
        assert_eq!(i["backend"], "native");
        assert!(i["source_state"]["snapshot_id"].is_string());
        assert_eq!(i["freshness"], "fresh");
    }

    // The backend endpoint is found and labelled as a heuristic inference.
    let v = json(
        barnhouse(&root).args(["search", "/api/users", "--kind", "api_endpoint"]),
        0,
    );
    assert_eq!(v["data"]["items"][0]["evidence"], "inferred");
    assert_eq!(v["data"]["items"][0]["repository_id"], "backend");

    let v = json(barnhouse(&root).args(["symbol", "UserService.find"]), 0);
    assert_eq!(v["data"]["items"][0]["path"], "src/users/service.ts");

    let v = json(
        barnhouse(&root).args(["trace", "backend:src/server.ts", "--depth", "2"]),
        0,
    );
    let steps = v["data"]["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 2, "{v:#}");
    assert_eq!(steps[1]["to"]["path"], "src/users/model.ts");
    assert!(!v["data"]["notes"].as_array().unwrap().is_empty());

    let v = json(barnhouse(&root).args(["impact", "UserRecord"]), 0);
    let from: Vec<&str> = v["data"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["from"]["path"].as_str().unwrap())
        .collect();
    assert_eq!(from, vec!["src/users/service.ts", "src/server.ts"]);
}

#[test]
fn human_output_is_readable() {
    let (_tmp, root) = workspace();
    barnhouse(&root)
        .args(["search", "verify"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "auth-service:src/verify.ts:1  function verifyToken",
        ));
    barnhouse(&root)
        .args(["trace", "backend:src/server.ts", "--depth", "2"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "backend:src/server.ts -> backend:src/users/service.ts  IMPORTS",
        ))
        .stdout(predicate::str::contains("note: files: imports"));
    barnhouse(&root)
        .args(["search", "nothing-matches-this"])
        .assert()
        .success()
        .stdout(predicate::str::contains("No results."));
}

#[test]
fn queries_refresh_after_new_commits_unless_disabled() {
    let (_tmp, root) = workspace();
    let billing = root.join("billing");
    fs::write(billing.join("src/tax.ts"), "export const taxRate = 0.2;\n").unwrap();
    git(&billing, &["add", "-A"]);
    git(&billing, &["commit", "-q", "-m", "tax"]);
    barnhouse(&root)
        .args(["search", "taxRate"])
        .assert()
        .success()
        .stdout(predicate::str::contains("src/tax.ts"))
        .stdout(predicate::str::contains("taxRate  [observed]\n"))
        .stdout(predicate::str::contains("warning:").not());

    let config = root.join(".barnhouse/config.toml");
    let text = fs::read_to_string(&config).unwrap();
    fs::write(
        &config,
        text.replace("auto_refresh = true", "auto_refresh = false"),
    )
    .unwrap();
    fs::write(billing.join("src/fee.ts"), "export const fee = 1;\n").unwrap();
    git(&billing, &["add", "-A"]);
    git(&billing, &["commit", "-q", "-m", "fee"]);
    barnhouse(&root)
        .args(["search", "Invoice"])
        .assert()
        .success()
        .stdout(predicate::str::contains("[observed, stale]"))
        .stdout(predicate::str::contains(
            "warning: `billing`: evidence is stale",
        ));
}

#[test]
fn file_search_kind_filter_and_paging() {
    let (_tmp, root) = workspace();
    // frontend:src/api/users.ts, backend:src/users/model.ts, backend:src/users/service.ts
    let v = json(barnhouse(&root).args(["search", "--files", "users"]), 0);
    assert_eq!(v["data"]["items"].as_array().unwrap().len(), 3);
    let v = json(
        barnhouse(&root).args(["search", "user", "--kind", "class"]),
        0,
    );
    assert_eq!(v["data"]["items"].as_array().unwrap().len(), 1);
    let v = json(barnhouse(&root).args(["search", "user", "--limit", "1"]), 0);
    let cursor = v["data"]["next_cursor"].as_str().unwrap().to_owned();
    let v2 = json(
        barnhouse(&root).args(["search", "user", "--limit", "1", "--cursor", &cursor]),
        0,
    );
    assert_ne!(v["data"]["items"][0], v2["data"]["items"][0]);
}

#[test]
fn error_codes() {
    let (tmp, root) = workspace();
    let v = json(
        barnhouse(&root).args(["search", "user", "--kind", "widget"]),
        2,
    );
    assert_eq!(v["error"]["kind"], "invalid_input");
    json(
        barnhouse(&root).args(["search", "user", "--limit", "500"]),
        2,
    );
    json(barnhouse(&root).args(["symbol", "Nope"]), 0);
    let v = json(barnhouse(&root).args(["trace", "Nope"]), 9);
    assert_eq!(v["error"]["kind"], "not_found");
    json(barnhouse(&root).args(["trace", "ghost:src/a.ts"]), 2);
    json(
        barnhouse(&root).args(["trace", "backend:src/server.ts", "--depth", "0"]),
        2,
    );
    barnhouse(&root).arg("search").assert().code(2);
    barnhouse(tmp.path())
        .args(["search", "user"])
        .assert()
        .code(4);
}

#[test]
fn impact_tests_lists_affected_tests_or_says_run_everything() {
    let (_tmp, root) = workspace();
    let backend = root.join("backend");
    fs::write(
        backend.join("src/users/service.test.ts"),
        "import { UserService } from './service';\nnew UserService();\n",
    )
    .unwrap();
    git(&backend, &["add", "-A"]);
    git(&backend, &["commit", "-q", "-m", "test"]);

    fs::write(
        backend.join("src/users/model.ts"),
        "export interface UserRecord { id: string; name: string }\n",
    )
    .unwrap();
    let v = json(barnhouse(&root).args(["impact", "--tests", "backend"]), 0);
    let r = &v["data"]["repositories"][0];
    assert_eq!(r["run_everything"], serde_json::json!([]), "{v:#}");
    assert_eq!(r["tests"], serde_json::json!(["src/users/service.test.ts"]));

    // Committed changes count with `--since`.
    git(&backend, &["commit", "-qam", "model"]);
    barnhouse(&root)
        .args(["impact", "--tests", "--since", "HEAD~1", "backend"])
        .assert()
        .success()
        .stdout(predicate::str::contains("src/users/service.test.ts"));

    fs::remove_file(backend.join("src/server.ts")).unwrap();
    barnhouse(&root)
        .args(["impact", "--tests", "backend"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "run everything, because src/server.ts was deleted or renamed",
        ));
    barnhouse(&root)
        .args(["impact", "--tests", "--since", "--output=x"])
        .assert()
        .failure();
}
