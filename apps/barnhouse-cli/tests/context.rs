//! Contract tests for `barnhouse context ...` and `barnhouse eval`.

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

const REPOS: &[(&str, &[(&str, &str)])] = &[
    (
        "frontend",
        &[(
            "src/api/invoices.ts",
            "export async function fetchInvoices(customerId: string) { return fetch(`/api/invoices?customer=${customerId}`); }\n",
        )],
    ),
    (
        "backend",
        &[
            (
                "src/invoices/controller.ts",
                "import { InvoiceService } from './service';\napp.get('/api/invoices', (req, res) => res.json({}));\n",
            ),
            (
                "src/invoices/service.ts",
                "import { chargeCustomer } from '@acme/billing';\nexport class InvoiceService {\n  listInvoices(customerId: string) { return []; }\n}\n",
            ),
        ],
    ),
    (
        "auth",
        &[(
            "src/session.ts",
            "export function verifySession(token: string) { return token.length > 0; }\n",
        )],
    ),
    (
        "billing",
        &[(
            "src/charge.ts",
            "export function chargeCustomer(customerId: string, cents: number) { return cents; }\n",
        )],
    ),
    (
        "shared-library",
        &[(
            "src/money.ts",
            "export type Cents = number;\nexport function formatCents(c: Cents) { return `${c / 100}`; }\n",
        )],
    ),
];

fn workspace() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap().join("ws");
    fs::create_dir(&root).unwrap();
    barnhouse(&root)
        .args(["init", "--id", "ws", "-q"])
        .assert()
        .success();
    for (name, files) in REPOS {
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

fn short(id: &str) -> String {
    id[id.len() - 8..].to_owned()
}

#[test]
fn acceptance_offline_cross_repository_context_and_memory() {
    let (_tmp, root) = workspace();
    let task = "Show invoice totals for a customer: listInvoices should include charged amounts";

    // 1. A cross-repository question yields a bounded, source-backed packet.
    let v = json(
        barnhouse(&root).args(["context", "compile", task, "--budget", "2000"]),
        0,
    );
    let p = &v["data"];
    assert!(p["estimated_tokens"].as_u64().unwrap() <= 2000);
    let items = p["items"].as_array().unwrap();
    let repos: std::collections::BTreeSet<&str> = items
        .iter()
        .filter_map(|i| i["evidence"]["repository_id"].as_str())
        .collect();
    assert!(
        repos.contains("backend") && repos.contains("frontend"),
        "{repos:?}"
    );
    assert!(items.iter().any(|i| {
        i["key"]
            .as_str()
            .unwrap()
            .ends_with("#InvoiceService.listInvoices")
    }));
    assert!(
        items
            .iter()
            .all(|i| !i["reasons"].as_array().unwrap().is_empty())
    );
    assert!(
        p["token_estimation"]
            .as_str()
            .unwrap()
            .contains("chars / 3.5) of the rendered Markdown")
    );
    let first = p["id"].as_str().unwrap().to_owned();

    // 2. Explain and feedback.
    barnhouse(&root)
        .args(["context", "explain", &short(&first)])
        .assert()
        .success()
        .stdout(predicate::str::contains("relevance").and(predicate::str::contains("why:")));
    let key = items[0]["key"].as_str().unwrap().to_owned();
    json(
        barnhouse(&root).args(["context", "feedback", &short(&first), &key, "useful"]),
        0,
    );

    // 3. Simulate a source change, re-index, and propose + approve a memory.
    fs::write(
        root.join("billing/src/charge.ts"),
        "export function chargeCustomer(customerId: string, cents: number) { return Math.round(cents); }\n",
    )
    .unwrap();
    barnhouse(&root).args(["index", "-q"]).assert().success();
    json(
        barnhouse(&root).args([
            "memory",
            "propose",
            "--type",
            "technical_constraint",
            "--title",
            "Invoice amounts are integer cents",
            "--content",
            "Invoice totals must be computed in integer cents via chargeCustomer; never floats.",
            "--category",
            "observed",
            "--source",
            "billing:src/charge.ts#chargeCustomer",
            "--approve",
        ]),
        0,
    );

    // 4. A new, independent process (a new agent session) receives the approved memory.
    let v = json(
        barnhouse(&root).args(["context", "compile", task, "--session", "session-2"]),
        0,
    );
    let memories: Vec<&Value> = v["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["kind"] == "memory")
        .collect();
    assert_eq!(memories.len(), 1, "{v:#}");
    assert_eq!(
        memories[0]["memory"]["title"],
        "Invoice amounts are integer cents"
    );
    assert_eq!(memories[0]["mandatory"], true);

    // Markdown output for agents.
    barnhouse(&root)
        .args(["context", "compile", task])
        .assert()
        .success()
        .stdout(
            predicate::str::contains("## Engineering memory")
                .and(predicate::str::contains("## Code")),
        )
        // One-line snippets inline under their file; a snippet holding a
        // backtick is fenced instead.
        .stdout(predicate::str::contains("### billing:src/charge.ts"))
        .stdout(predicate::str::contains(
            "`export function chargeCustomer(customerId: string, cents: number) { return Math.round(cents); }`",
        ))
        .stdout(predicate::str::contains("```ts\nexport async function fetchInvoices"));
}

/// `--no-store` gives the same packet without keeping it.
#[test]
fn unstored_packets_match_and_cannot_be_explained() {
    let (_tmp, root) = workspace();
    let task = [
        "context",
        "compile",
        "invoices customer charge",
        "--budget",
        "1000",
    ];
    let stored = json(barnhouse(&root).args(task), 0);
    let mut args = task.to_vec();
    args.push("--no-store");
    let unstored = json(barnhouse(&root).args(&args), 0);
    let keys = |v: &serde_json::Value| -> Vec<String> {
        v["data"]["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["key"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(keys(&stored), keys(&unstored));
    let id = unstored["data"]["id"].as_str().unwrap().to_owned();
    barnhouse(&root)
        .args(["context", "explain", &id])
        .assert()
        .failure();
}

#[test]
fn expand_adds_budget_and_links_parent() {
    let (_tmp, root) = workspace();
    let v = json(
        barnhouse(&root).args([
            "context",
            "compile",
            "invoices customer charge",
            "--budget",
            "300",
        ]),
        0,
    );
    let id = v["data"]["id"].as_str().unwrap().to_owned();
    let v = json(
        barnhouse(&root).args(["context", "expand", &short(&id), "--tokens", "1000"]),
        0,
    );
    assert_eq!(v["data"]["packet"]["parent_id"], id.as_str());
    assert_eq!(v["data"]["packet"]["token_budget"], 1300);
    assert!(v["data"]["added"].as_array().is_some());
}

#[test]
fn eval_reports_metrics_for_both_systems() {
    let (tmp, root) = workspace();
    let ds = tmp.path().join("dataset.json");
    fs::write(
        &ds,
        r#"{"version":1,"cases":[
            {"id":"invoices","task":"list invoices for a customer","relevant":["backend:src/invoices/service.ts","frontend:src/api/invoices.ts"]},
            {"id":"sessions","task":"verify a session token","relevant":["auth:src/session.ts"]}
        ]}"#,
    )
    .unwrap();
    let v = json(barnhouse(&root).arg("eval").arg(&ds), 0);
    assert_eq!(v["data"]["cases"].as_array().unwrap().len(), 2);
    for system in ["barnhouse", "baseline"] {
        let m = &v["data"][system];
        for k in ["precision_at_5", "recall_at_10", "mrr", "duplicate_rate"] {
            let x = m[k].as_f64().unwrap();
            assert!((0.0..=1.0).contains(&x), "{system}.{k} = {x}");
        }
    }
    barnhouse(&root)
        .arg("eval")
        .arg(&ds)
        .assert()
        .success()
        .stdout(predicate::str::contains("barnhouse").and(predicate::str::contains("baseline")))
        .stdout(predicate::str::contains(
            "Results describe this dataset and machine only.",
        ));
}

#[test]
fn error_codes() {
    let (tmp, root) = workspace();
    json(
        barnhouse(&root).args(["context", "compile", "invoices", "--budget", "10"]),
        2,
    );
    json(
        barnhouse(&root).args(["context", "compile", "invoices", "--repo", "ghost"]),
        2,
    );
    json(
        barnhouse(&root).args([
            "context",
            "compile",
            "invoices",
            "--no-code",
            "--no-memories",
        ]),
        2,
    );
    json(
        barnhouse(&root).args(["context", "compile", "x", "--seed", "backend#Nope"]),
        9,
    );
    json(barnhouse(&root).args(["context", "explain", "abcdef12"]), 9);
    let v = json(barnhouse(&root).args(["context", "compile", "invoices"]), 0);
    let id = short(v["data"]["id"].as_str().unwrap());
    json(
        barnhouse(&root).args(["context", "feedback", &id, "file:nope", "irrelevant"]),
        2,
    );
    json(
        barnhouse(&root).args(["context", "feedback", &id, "file:nope", "great"]),
        2,
    );
    let bad = tmp.path().join("bad.json");
    fs::write(&bad, "{\"version\":9,\"cases\":[]}").unwrap();
    json(barnhouse(&root).arg("eval").arg(&bad), 2);
    barnhouse(tmp.path())
        .args(["context", "compile", "x"])
        .assert()
        .code(4);
}
