//! Contract tests for `barnhouse index` and `barnhouse index status`.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command as StdCommand, Stdio};
use std::time::{Duration, Instant};

use predicates::prelude::*;
#[cfg(unix)]
use serde_json::Value;

use crate::common::{barnhouse, git, json};

fn bin() -> PathBuf {
    assert_cmd::cargo::cargo_bin!("barnhouse").to_path_buf()
}

fn repo(root: &Path, name: &str, files: &[(&str, &str)]) {
    let dir = root.join(name);
    for (path, content) in files {
        let p = dir.join(path);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
    }
    git(&dir, &["init", "-q"]);
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "init"]);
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

fn five_repo_workspace() -> (tempfile::TempDir, PathBuf) {
    let (tmp, root) = workspace();
    repo(
        &root,
        "frontend",
        &[
            (
                "src/api/users.ts",
                "import type { User } from '@acme/shared';\nexport async function fetchUser(id: string): Promise<User> {\n  const res = await fetch(`/api/users/${id}`);\n  return res.json();\n}\n",
            ),
            (
                "src/App.tsx",
                "import { fetchUser } from './api/users';\nexport function App() { return <div />; }\n",
            ),
        ],
    );
    repo(
        &root,
        "backend",
        &[
            (
                "src/server.ts",
                "import express from 'express';\nimport { verify } from '@acme/auth';\nconst app = express();\napp.get('/api/users/:id', async (req, res) => { res.json({}); });\nexport default app;\n",
            ),
            (
                "src/users/service.ts",
                "export class UserService {\n  find(id: string) { return id; }\n}\n",
            ),
        ],
    );
    repo(
        &root,
        "auth-service",
        &[(
            "src/verify.ts",
            "export function verify(token: string): boolean { return token.length > 0; }\n",
        )],
    );
    repo(
        &root,
        "database",
        &[
            ("migrations/001.sql", "CREATE TABLE users (id TEXT);\n"),
            ("src/client.js", "module.exports = { connect() {} };\n"),
        ],
    );
    repo(
        &root,
        "shared-library",
        &[(
            "src/index.ts",
            "export interface User { id: string; name: string }\nexport type UserId = User['id'];\n",
        )],
    );
    for name in [
        "frontend",
        "backend",
        "auth-service",
        "database",
        "shared-library",
    ] {
        barnhouse(&root)
            .args(["repo", "add", name, "-q"])
            .assert()
            .success();
    }
    (tmp, root)
}

#[test]
fn acceptance_index_five_repositories() {
    let (_tmp, root) = five_repo_workspace();

    let v = json(barnhouse(&root).arg("index"), 0);
    let results = v["data"]["results"].as_array().unwrap();
    assert_eq!(results.len(), 5);
    for r in results {
        assert_eq!(r["outcome"], "completed", "{r:#}");
        assert!(r["snapshot"]["file_count"].as_u64().unwrap() >= 1);
    }
    let backend = results
        .iter()
        .find(|r| r["repository_id"] == "backend")
        .unwrap();
    assert!(backend["snapshot"]["symbol_count"].as_u64().unwrap() >= 3);

    let v = json(barnhouse(&root).args(["index", "status"]), 0);
    let statuses = v["data"].as_array().unwrap();
    assert!(
        statuses.iter().all(|s| s["freshness"]["state"] == "fresh"),
        "{v:#}"
    );
    let db = statuses
        .iter()
        .find(|s| s["repository_id"] == "database")
        .unwrap();
    let langs: Vec<&str> = db["coverage"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["language"].as_str().unwrap())
        .collect();
    assert!(
        langs.contains(&"sql") && langs.contains(&"javascript"),
        "{langs:?}"
    );

    // Incremental: nothing changed.
    let v = json(barnhouse(&root).arg("index"), 0);
    for r in v["data"]["results"].as_array().unwrap() {
        assert_eq!(r["counters"]["parsed"], 0, "{r:#}");
    }

    // Human output.
    barnhouse(&root)
        .args(["index", "status"])
        .assert()
        .success()
        .stdout(predicate::str::contains("typescript").and(predicate::str::contains("fresh")));

    let v = json(barnhouse(&root).arg("doctor"), 0);
    assert_eq!(v["data"]["ok"], true);
}

#[test]
fn selected_repositories_and_staleness() {
    let (_tmp, root) = five_repo_workspace();
    let v = json(barnhouse(&root).args(["index", "backend", "frontend"]), 0);
    assert_eq!(v["data"]["results"].as_array().unwrap().len(), 2);

    let v = json(
        barnhouse(&root).args(["index", "status", "auth-service"]),
        0,
    );
    assert_eq!(v["data"][0]["freshness"]["state"], "never_indexed");

    fs::write(root.join("backend/src/new.ts"), "export const x = 1;\n").unwrap();
    git(&root.join("backend"), &["add", "-A"]);
    git(&root.join("backend"), &["commit", "-q", "-m", "x"]);
    let v = json(barnhouse(&root).args(["index", "status", "backend"]), 0);
    assert_eq!(v["data"][0]["freshness"]["state"], "stale");

    let v = json(barnhouse(&root).args(["index", "backend", "--full"]), 0);
    let r = &v["data"]["results"][0];
    assert_eq!(r["counters"]["reused"], 0);
}

#[test]
fn index_error_codes() {
    let (tmp, root) = workspace();
    let v = json(barnhouse(&root).args(["index", "ghost"]), 9);
    assert_eq!(v["error"]["kind"], "not_found");
    barnhouse(tmp.path()).arg("index").assert().code(4);
    barnhouse(tmp.path())
        .args(["index", "status"])
        .assert()
        .code(4);
    // No repositories: succeeds with an empty report.
    barnhouse(&root)
        .arg("index")
        .assert()
        .success()
        .stdout(predicate::str::contains("No repositories registered"));
}

#[test]
fn skipped_repository_does_not_fail_the_run() {
    let (tmp, root) = five_repo_workspace();
    fs::rename(root.join("database"), tmp.path().join("moved")).unwrap();
    let v = json(barnhouse(&root).arg("index"), 0);
    let db = v["data"]["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["repository_id"] == "database")
        .unwrap()
        .clone();
    assert_eq!(db["outcome"], "skipped");
}

#[test]
fn quiet_and_json_keep_stdout_clean() {
    let (_tmp, root) = five_repo_workspace();
    barnhouse(&root)
        .args(["index", "-q"])
        .assert()
        .success()
        .stdout(predicate::str::is_empty());
}

/// The first index of a new workspace loads without the after-edit hook's
/// lookup indexes (41f) and builds them at the end; later runs keep them.
#[test]
fn first_index_leaves_the_hook_lookup_indexes_in_place() {
    let (_tmp, root) = five_repo_workspace();
    let names = |root: &Path| -> Vec<String> {
        let conn = rusqlite::Connection::open_with_flags(
            root.join(".barnhouse/state/barnhouse.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let mut stmt = conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'index'
                   AND name IN ('idx_symbol_calls_callee', 'idx_file_imports_stem')
                 ORDER BY name",
            )
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    };
    let both = ["idx_file_imports_stem", "idx_symbol_calls_callee"];
    assert_eq!(names(&root), both, "a new workspace has them");
    barnhouse(&root).args(["index", "-q"]).assert().success();
    assert_eq!(names(&root), both, "after the first index");
    barnhouse(&root).args(["index", "-q"]).assert().success();
    assert_eq!(names(&root), both, "after a second index");
}

#[cfg(unix)]
#[test]
fn ctrl_c_cancels_and_preserves_previous_snapshot() {
    let (_tmp, root) = workspace();
    let dir = root.join("big");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("src/seed.ts"), "export const seed = 0;\n").unwrap();
    git(&dir, &["init", "-q"]);
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "init"]);
    barnhouse(&root)
        .args(["repo", "add", "big", "-q"])
        .assert()
        .success();
    barnhouse(&root).args(["index", "-q"]).assert().success();
    let first =
        json(barnhouse(&root).args(["index", "status"]), 0)["data"][0]["current"]["id"].clone();

    // Enough work that the run is still in progress when interrupted.
    let body = "export class C { m() { return 1; } }\n".repeat(40);
    for i in 0..3000 {
        fs::write(dir.join(format!("src/f{i:04}.ts")), &body).unwrap();
    }
    let cfg = root.join(".barnhouse/config.toml");
    let text = fs::read_to_string(&cfg)
        .unwrap()
        .replace("max_parallel_parsers = 4", "max_parallel_parsers = 1");
    fs::write(&cfg, text).unwrap();

    let child = StdCommand::new(bin())
        .current_dir(&root)
        .env("BARNHOUSE_CONFIG_DIR", crate::common::config_dir())
        .args(["index", "--json"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();

    // Wait until a running snapshot with written files exists, then interrupt.
    let db = root.join(".barnhouse/state/barnhouse.db");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let conn =
            rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        let written: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM snapshot_files sf JOIN index_snapshots s ON s.id = sf.snapshot_id
                 WHERE s.status = 'running'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if written > 0 {
            break;
        }
        assert!(Instant::now() < deadline, "index never started writing");
        std::thread::sleep(Duration::from_millis(20));
    }
    let ok = StdCommand::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap()
        .success();
    assert!(ok);
    let out = child.wait_with_output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(130),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["data"]["cancelled"], true);
    assert_eq!(v["data"]["results"][0]["outcome"], "cancelled");

    let st = json(barnhouse(&root).args(["index", "status"]), 0);
    assert_eq!(
        st["data"][0]["current"]["id"], first,
        "previous snapshot stays current"
    );
    assert_eq!(st["data"][0]["latest_run"]["status"], "cancelled");

    // Resuming completes and reuses work done before the interrupt.
    let text = fs::read_to_string(&cfg)
        .unwrap()
        .replace("max_parallel_parsers = 1", "max_parallel_parsers = 4");
    fs::write(&cfg, text).unwrap();
    let v = json(barnhouse(&root).arg("index"), 0);
    let r = &v["data"]["results"][0];
    assert_eq!(r["outcome"], "completed");
    assert_eq!(r["snapshot"]["file_count"], 3001);
    assert!(r["counters"]["reused"].as_u64().unwrap() > 1, "{r:#}");
}

#[test]
fn refresh_reindexes_given_files_only() {
    let (_tmp, root) = workspace();
    repo(
        &root,
        "api",
        &[("src/a.ts", "export function alpha() {}\n")],
    );
    barnhouse(&root)
        .args(["repo", "add", "api", "-q"])
        .assert()
        .success();
    barnhouse(&root).args(["index", "-q"]).assert().success();
    fs::write(root.join("api/src/a.ts"), "export function omega() {}\n").unwrap();
    // A relative path is resolved against the current directory.
    let v = json(
        barnhouse(&root.join("api")).args(["index", "refresh", "src/a.ts", "/nowhere/b.ts"]),
        0,
    );
    let r = &v["data"]["repositories"][0];
    assert_eq!(r["repository_id"], "api");
    assert_eq!(r["outcome"], "refreshed");
    assert_eq!(r["refreshed"], serde_json::json!(["src/a.ts"]));
    assert_eq!(v["data"]["ignored"], 1);
    let found = json(barnhouse(&root).args(["search", "omega"]), 0);
    assert_eq!(found["data"]["items"][0]["path"], "src/a.ts");
    barnhouse(&root)
        .args(["index", "refresh"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Nothing to refresh."));
}

#[test]
fn watch_reindexes_changes_until_stopped() {
    use std::io::{BufRead, BufReader};
    let (_tmp, root) = workspace();
    repo(
        &root,
        "api",
        &[("src/a.ts", "export function alpha() {}\n")],
    );
    barnhouse(&root)
        .args(["repo", "add", "api", "-q"])
        .assert()
        .success();
    barnhouse(&root).args(["index", "-q"]).assert().success();
    let mut child = StdCommand::new(bin())
        .current_dir(&root)
        .env("BARNHOUSE_CONFIG_DIR", crate::common::config_dir())
        .env_remove("BARNHOUSE_WORKSPACE")
        .args(["watch", "--interval-ms", "200"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    std::thread::sleep(Duration::from_millis(300));
    fs::write(root.join("api/src/b.ts"), "export function beta() {}\n").unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut seen = None;
    while Instant::now() < deadline {
        if let Ok(line) = rx.recv_timeout(Duration::from_millis(100))
            && line.contains("api: 1 changed file(s) re-indexed")
        {
            seen = Some(line);
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    assert!(seen.is_some(), "watch did not report the change");
    let v = json(barnhouse(&root).args(["search", "beta"]), 0);
    assert_eq!(v["data"]["items"][0]["path"], "src/b.ts");
}
