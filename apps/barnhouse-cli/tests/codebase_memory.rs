//! End-to-end routing with the optional codebase-memory-mcp backend, using a
//! fake `codebase-memory-mcp` executable that replays fixed responses and
//! logs every tool it is asked to run.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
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

const ALLOWED: [&str; 4] = [
    "list_projects",
    "index_status",
    "search_graph",
    "trace_path",
];

/// A fake executable: argv is `cli --quiet --json <tool> --args-file <file>`.
fn fake_cbm(dir: &Path, pysvc_root: &Path) -> PathBuf {
    let root = pysvc_root.display();
    let projects = format!(
        r#"{{"content":[{{"type":"text","text":"-"}}],"structuredContent":{{"projects":[{{"name":"pysvc-proj","root_path":"{root}"}}],"total":1,"has_more":false}},"isError":false}}"#
    );
    let status = format!(
        r#"{{"content":[{{"type":"text","text":"-"}}],"structuredContent":{{"project":"pysvc-proj","nodes":3,"edges":1,"status":"ready","root_path":"{root}","freshness":{{"indexed_checkout_sha":"abc","verdict":"current","reasons":["indexed_checkout_current"]}}}},"isError":false}}"#
    );
    let search = r#"{"content":[{"type":"text","text":"-"}],"structuredContent":{"cols":["qn","label","file","lines","rank"],"rows":[["pysvc-proj.app.billing.charge_customer","Function","app/billing.py","1-2",-9.5]],"total":1,"has_more":false},"isError":false}"#;
    let lookup = r#"{"content":[{"type":"text","text":"-"}],"structuredContent":{"cols":["name","label","lines","in","out"],"groups":[{"qn_prefix":"pysvc-proj.app.billing","file":"app/billing.py","rows":[["charge_customer","Function","1-2",1,0]]}],"total":1,"has_more":false},"isError":false}"#;
    let trace = r#"{"content":[{"type":"text","text":"-"}],"structuredContent":{"function":"x","direction":"inbound","callers_total":1,"callers_total_relation":"eq","callers":{"cols":["name","hop","strategy","confidence"],"groups":[{"qn_prefix":"pysvc-proj.app.api","rows":[["post_charge",1,"lsp",0.9]]}]}},"isError":false}"#;
    let script = format!(
        r#"#!/bin/sh
d=$(dirname "$0")
if [ "$1" = "--version" ]; then echo "codebase-memory-mcp 0.12.1"; exit 0; fi
echo "$4" >> "$d/tools.log"
case "$4" in
  list_projects) echo '{projects}' ;;
  index_status) echo '{status}' ;;
  search_graph) if grep -q name_pattern "$6"; then echo '{lookup}'; else echo '{search}'; fi ;;
  trace_path) echo '{trace}' ;;
  *) echo "refused $4" >&2; exit 1 ;;
esac
"#
    );
    let path = dir.join("codebase-memory-mcp");
    fs::write(&path, script).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// `backend` (TypeScript, native only) and `pysvc` (Python, known to the
/// fake codebase-memory-mcp).
fn workspace() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(tmp.path()).unwrap();
    let root = base.join("ws");
    fs::create_dir(&root).unwrap();
    barnhouse(&root)
        .args(["init", "--id", "ws", "-q"])
        .assert()
        .success();
    for (name, path, content) in [
        (
            "backend",
            "src/charges.ts",
            "export function chargeInvoice(id: string) { return id; }\n",
        ),
        (
            "pysvc",
            "app/billing.py",
            "def charge_customer(customer_id, cents):\n    return cents\n",
        ),
    ] {
        let dir = root.join(name);
        let p = dir.join(path);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, content).unwrap();
        git(&dir, &["init", "-q"]);
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-q", "-m", "init"]);
        barnhouse(&root)
            .args(["repo", "add", name, "-q"])
            .assert()
            .success();
    }
    barnhouse(&root).args(["index", "-q"]).assert().success();
    let bin = base.join("bin");
    fs::create_dir(&bin).unwrap();
    let exe = fake_cbm(&bin, &root.join("pysvc"));
    (tmp, root, exe)
}

fn enable(root: &Path, command: &Path) {
    let cfg = root.join(".barnhouse/config.toml");
    let mut text = fs::read_to_string(&cfg).unwrap();
    text.push_str(&format!(
        "\n[knowledge]\nbackends = [\"codebase-memory\", \"native\"]\n\n[knowledge.codebase_memory]\ncommand = \"{}\"\ntimeout_seconds = 10\n",
        command.display()
    ));
    fs::write(cfg, text).unwrap();
}

#[test]
fn codebase_memory_serves_its_repositories_and_native_the_rest() {
    let (_tmp, root, exe) = workspace();
    enable(&root, &exe);

    // Backends: priority order, health and what each has indexed.
    let v = json(barnhouse(&root).arg("backends"), 0);
    let list = v["data"].as_array().unwrap();
    assert_eq!(list[0]["descriptor"]["id"], "codebase-memory");
    assert_eq!(list[0]["descriptor"]["version"], "0.12.1");
    assert_eq!(list[0]["health"]["state"], "available");
    assert_eq!(list[0]["repositories"][0]["repository"], "pysvc");
    assert_eq!(list[0]["repositories"][0]["external_ref"], "pysvc-proj");
    assert_eq!(list[1]["descriptor"]["id"], "native");
    let human = barnhouse(&root).arg("backends").assert().success();
    let text = String::from_utf8_lossy(&human.get_output().stdout).into_owned();
    assert!(text.contains("pysvc (pysvc-proj)"), "{text}");

    // Search: each repository goes to the backend that has it indexed.
    let v = json(barnhouse(&root).args(["search", "charge"]), 0);
    let items = v["data"]["items"].as_array().unwrap();
    let by_repo = |repo: &str| {
        items
            .iter()
            .find(|i| i["repository_id"] == repo)
            .unwrap_or_else(|| panic!("no {repo} hit in {items:?}"))
    };
    assert_eq!(by_repo("pysvc")["backend"], "codebase-memory");
    assert_eq!(
        by_repo("pysvc")["native_ref"],
        "pysvc:app/billing.py#charge_customer"
    );
    assert_eq!(by_repo("backend")["backend"], "native");

    // File targets fall through to native; symbol targets use the call graph.
    let v = json(
        barnhouse(&root).args(["trace", "backend:src/charges.ts"]),
        0,
    );
    assert_eq!(v["data"]["backend"], "native");
    let v = json(
        barnhouse(&root).args([
            "trace",
            "pysvc:app/billing.py#charge_customer",
            "--direction",
            "incoming",
        ]),
        0,
    );
    assert_eq!(v["data"]["backend"], "codebase-memory");
    let step = &v["data"]["steps"][0];
    assert_eq!(step["evidence"]["evidence"], "derived");
    assert_eq!(step["evidence"]["confidence"], 0.9);

    // Context packets combine both, with snippets read from the working tree.
    let v = json(
        barnhouse(&root).args(["context", "compile", "charge customer invoice"]),
        0,
    );
    let p = &v["data"];
    let backends: Vec<&str> = p["backends"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b.as_str().unwrap())
        .collect();
    assert!(
        backends.contains(&"codebase-memory") && backends.contains(&"native"),
        "{backends:?}"
    );
    let py = p["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["key"] == "symbol:pysvc:app/billing.py#charge_customer")
        .expect("python symbol in packet");
    assert!(
        py["snippet"]
            .as_str()
            .unwrap()
            .contains("def charge_customer"),
        "{py}"
    );

    // Evaluation can pin the order to compare backends.
    let ds = root.join("ds.json");
    fs::write(
        &ds,
        r#"{"version":1,"cases":[{"id":"c","task":"charge customer","repositories":[],"relevant":["pysvc:app/billing.py"]}]}"#,
    )
    .unwrap();
    let native = json(
        barnhouse(&root).args(["eval", ds.to_str().unwrap(), "--backends", "native"]),
        0,
    );
    assert_eq!(
        native["data"]["backend_order"],
        serde_json::json!(["native"])
    );
    assert_eq!(
        native["data"]["backends_used"],
        serde_json::json!(["native"])
    );
    let both = json(barnhouse(&root).args(["eval", ds.to_str().unwrap()]), 0);
    assert!(
        both["data"]["backends_used"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("codebase-memory"))
    );
    barnhouse(&root)
        .args(["eval", ds.to_str().unwrap(), "--backends", "graphdb"])
        .assert()
        .code(2);

    let doctor = json(barnhouse(&root).arg("doctor"), 0);
    let check = doctor["data"]["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "backend.codebase_memory")
        .unwrap()
        .clone();
    assert_eq!(check["status"], "pass", "{check}");
    assert!(check["detail"].as_str().unwrap().contains("pysvc"));

    // Only read-only tools were ever run.
    let log = fs::read_to_string(exe.parent().unwrap().join("tools.log")).unwrap();
    for tool in log.lines() {
        assert!(ALLOWED.contains(&tool), "unexpected tool `{tool}`");
    }
}

#[test]
fn a_missing_executable_leaves_native_working() {
    let (_tmp, root, _exe) = workspace();
    enable(&root, Path::new("/nonexistent/codebase-memory-mcp"));
    let v = json(barnhouse(&root).arg("backends"), 0);
    assert_eq!(v["data"][0]["health"]["state"], "unavailable");
    let v = json(barnhouse(&root).args(["search", "chargeInvoice"]), 0);
    assert_eq!(v["data"]["backend"], "native");
    assert_eq!(v["data"]["items"][0]["repository_id"], "backend");
    // Optional backend: a warning, not an unhealthy workspace.
    let doctor = json(barnhouse(&root).arg("doctor"), 0);
    assert!(
        doctor["data"]["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == "backend.codebase_memory" && c["status"] == "warn")
    );
}
