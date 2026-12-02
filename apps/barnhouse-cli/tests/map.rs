//! `barnhouse map`: links between repositories from real indexed sources.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use std::fs;
use std::path::Path;
use std::process::Command as StdCommand;

use assert_cmd::Command;
use serde_json::Value;

fn barnhouse(cwd: &Path) -> Command {
    let mut cmd = Command::new(assert_cmd::cargo::cargo_bin!("barnhouse"));
    cmd.current_dir(cwd)
        .env_remove("BARNHOUSE_WORKSPACE")
        .env_remove("BARNHOUSE_LOG");
    cmd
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
    barnhouse(root)
        .args(["repo", "add", name, "-q"])
        .assert()
        .success();
}

#[test]
fn maps_package_and_http_links_between_repositories() {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap().join("ws");
    fs::create_dir(&root).unwrap();
    barnhouse(&root)
        .args(["init", "--id", "ws", "-q"])
        .assert()
        .success();
    repo(
        &root,
        "shared",
        &[
            (
                "package.json",
                r#"{ "name": "@acme/shared", "version": "1.0.0" }"#,
            ),
            ("src/index.ts", "export interface User { id: string }\n"),
        ],
    );
    repo(
        &root,
        "api",
        &[
            ("package.json", r#"{ "name": "@acme/api" }"#),
            (
                "src/routes.ts",
                "import { User } from '@acme/shared';\nimport express from 'express';\nconst app = express();\napp.get('/api/users/:id', (req, res) => res.json({}));\n",
            ),
        ],
    );
    repo(
        &root,
        "web",
        &[(
            "src/client.ts",
            "import type { User } from '@acme/shared';\nexport async function load(id: string) {\n  return fetch(`/api/users/${id}`);\n}\n",
        )],
    );
    repo(&root, "docs", &[("README.md", "# docs\n")]);
    barnhouse(&root).args(["index", "-q"]).assert().success();

    let out = barnhouse(&root)
        .args(["map", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let map: Value = serde_json::from_slice::<Value>(&out).unwrap()["data"].clone();
    let links: Vec<(String, String, String, String)> = map["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            (
                l["from"].as_str().unwrap().into(),
                l["to"].as_str().unwrap().into(),
                l["kind"].as_str().unwrap().into(),
                l["label"].as_str().unwrap().into(),
            )
        })
        .collect();
    let want = |f: &str, t: &str, k: &str, l: &str| {
        (f.to_owned(), t.to_owned(), k.to_owned(), l.to_owned())
    };
    assert!(
        links.contains(&want("api", "shared", "package_import", "@acme/shared")),
        "{links:?}"
    );
    assert!(
        links.contains(&want("web", "shared", "package_import", "@acme/shared")),
        "{links:?}"
    );
    assert!(
        links.contains(&want("web", "api", "http_call", "GET /api/users/{}")),
        "{links:?}"
    );
    assert_eq!(links.len(), 3, "{links:?}");
    let http = map["links"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["kind"] == "http_call")
        .unwrap();
    assert_eq!(http["evidence"][0]["path"], "src/client.ts");
    assert_eq!(http["evidence"][0]["target_path"], "src/routes.ts");
    assert_eq!(http["evidence_class"], "inferred");
    let shared = map["repositories"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "shared")
        .unwrap();
    assert_eq!(shared["packages"][0], "@acme/shared");

    let text = barnhouse(&root)
        .arg("map")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let text = String::from_utf8(text).unwrap();
    assert!(
        text.contains("web → api  http    GET /api/users/{}"),
        "{text}"
    );
}

#[test]
fn shell_reads_piped_commands_and_ui_needs_a_terminal() {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap().join("ws");
    fs::create_dir(&root).unwrap();
    barnhouse(&root)
        .args(["init", "--id", "ws", "-q"])
        .assert()
        .success();
    repo(
        &root,
        "api",
        &[(
            "src/routes.ts",
            "export function listUsers() { return []; }\n",
        )],
    );
    barnhouse(&root).args(["index", "-q"]).assert().success();
    let out = barnhouse(&root)
        .arg("shell")
        .write_stdin("/overview\nlistUsers\n/quit\n")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let out = String::from_utf8(out).unwrap();
    assert!(
        out.contains("Workspace ws") && out.contains("api:src/routes.ts"),
        "{out}"
    );
    assert!(!out.contains('\x1b'), "no colours when piped");
    barnhouse(&root).arg("ui").write_stdin("").assert().code(2);
}

#[test]
fn python_repositories_are_indexed_traced_and_mapped() {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap().join("ws");
    fs::create_dir(&root).unwrap();
    barnhouse(&root)
        .args(["init", "--id", "ws", "-q"])
        .assert()
        .success();
    repo(
        &root,
        "shared",
        &[
            ("src/acme_shared/__init__.py", ""),
            (
                "src/acme_shared/models.py",
                "class Invoice:\n    \"\"\"A customer invoice.\"\"\"\n",
            ),
        ],
    );
    repo(
        &root,
        "api",
        &[
            ("app/__init__.py", ""),
            (
                "app/store.py",
                "def find_invoice(invoice_id):\n    return None\n",
            ),
            (
                "app/service.py",
                "from .store import find_invoice\n\n\nclass InvoiceService:\n    def get(self, invoice_id):\n        return find_invoice(invoice_id)\n",
            ),
            (
                "app/routes.py",
                "from .service import InvoiceService\n\n\n@router.get(\"/api/invoices/{invoice_id}\")\ndef read_invoice(invoice_id: int):\n    return InvoiceService().get(invoice_id)\n",
            ),
        ],
    );
    repo(
        &root,
        "worker",
        &[
            ("jobs/__init__.py", ""),
            (
                "jobs/billing.py",
                "from acme_shared.models import Invoice\n\n\ndef run():\n    return Invoice()\n",
            ),
        ],
    );
    repo(
        &root,
        "web",
        &[(
            "src/invoices.ts",
            "export async function loadInvoice(id: string) {\n  return fetch(`/api/invoices/${id}`);\n}\n",
        )],
    );
    barnhouse(&root).args(["index", "-q"]).assert().success();

    let out = barnhouse(&root)
        .args(["search", "InvoiceService", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["data"]["items"][0]["path"], "app/service.py", "{v}");

    // Who calls find_invoice? The service method, and the route through it.
    let out = barnhouse(&root)
        .args([
            "trace",
            "api:app/store.py#find_invoice",
            "--direction",
            "incoming",
            "--json",
        ])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: Value = serde_json::from_slice(&out).unwrap();
    let froms: Vec<String> = v["data"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            format!(
                "{}#{}",
                s["from"]["path"].as_str().unwrap_or_default(),
                s["from"]["qualified_name"].as_str().unwrap_or_default()
            )
        })
        .collect();
    assert!(
        froms.contains(&"app/service.py#InvoiceService.get".to_owned()),
        "{v}"
    );
    assert!(
        froms.contains(&"app/routes.py#read_invoice".to_owned()),
        "{v}"
    );
    assert!(
        v["data"]["steps"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["relationship"] == "CALLS")
    );

    let out = barnhouse(&root)
        .args(["map", "--json"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let map: Value = serde_json::from_slice::<Value>(&out).unwrap()["data"].clone();
    let links: Vec<String> = map["links"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| {
            format!(
                "{}->{} {} {}",
                l["from"].as_str().unwrap(),
                l["to"].as_str().unwrap(),
                l["kind"].as_str().unwrap(),
                l["label"].as_str().unwrap()
            )
        })
        .collect();
    assert!(
        links.contains(&"web->api http_call GET /api/invoices/{}".to_owned()),
        "{links:?}"
    );
    assert!(
        links.contains(&"worker->shared package_import acme_shared".to_owned()),
        "{links:?}"
    );
}
