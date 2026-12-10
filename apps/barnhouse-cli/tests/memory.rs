//! Contract tests for `barnhouse memory ...`.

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
    let dir = root.join("auth-service");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("src/tokens.ts"),
        "export function issueToken(user: string) { return user; }\n",
    )
    .unwrap();
    git(&dir, &["init", "-q"]);
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "init"]);
    barnhouse(&root)
        .args(["repo", "add", "auth-service", "-q"])
        .assert()
        .success();
    barnhouse(&root).args(["index", "-q"]).assert().success();
    (tmp, root)
}

fn short(v: &Value) -> String {
    let id = v["id"].as_str().unwrap();
    id[id.len() - 8..].to_owned()
}

#[test]
fn propose_approve_search_and_persist_across_processes() {
    let (_tmp, root) = workspace();
    let v = json(
        barnhouse(&root).args([
            "memory",
            "propose",
            "--type",
            "technical_constraint",
            "--title",
            "Tokens are issued only by auth-service",
            "--content",
            "No other repository may mint tokens; call issueToken via the auth API.",
            "--category",
            "observed",
            "--source",
            "auth-service:src/tokens.ts#issueToken",
            "--note",
            "agreed in the security review",
            "--repo",
            "auth-service",
        ]),
        0,
    );
    let m = &v["data"]["memory"];
    assert_eq!(m["status"], "proposed");
    assert_eq!(m["verification"], "verified");
    assert_eq!(m["scope"]["kind"], "repository");
    assert_eq!(m["author"]["kind"], "human");
    assert_eq!(m["sources"].as_array().unwrap().len(), 2);
    let id = short(m);

    // Not visible to default searches until approved.
    let v = json(barnhouse(&root).args(["memory", "search", "tokens"]), 0);
    assert!(v["data"]["items"].as_array().unwrap().is_empty());
    json(
        barnhouse(&root).args(["memory", "approve", &id, "--reason", "matches policy"]),
        0,
    );

    // A later, independent process (e.g. a new agent session) retrieves it.
    let v = json(
        barnhouse(&root).args(["memory", "search", "token", "--repo", "auth-service"]),
        0,
    );
    let items = v["data"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["decision"]["reason"], "matches policy");

    barnhouse(&root)
        .args(["memory", "show", &id])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "Tokens are issued only by auth-service",
        ))
        .stdout(predicate::str::contains(
            "symbol  auth-service:src/tokens.ts#issueToken",
        ));
}

#[test]
fn updates_are_proposals_until_approved() {
    let (_tmp, root) = workspace();
    let v = json(
        barnhouse(&root).args([
            "memory",
            "propose",
            "--type",
            "repository_convention",
            "--title",
            "Commit style",
            "--content",
            "Use imperative commit subjects.",
            "--approve",
        ]),
        0,
    );
    assert_eq!(v["data"]["memory"]["status"], "approved");
    let lineage = v["data"]["memory"]["lineage_id"]
        .as_str()
        .unwrap()
        .to_owned();

    let v = json(
        barnhouse(&root).args([
            "memory",
            "update",
            &lineage,
            "--content",
            "Use imperative subjects under 72 characters.",
        ]),
        0,
    );
    assert_eq!(v["data"]["memory"]["version"], 2);
    let v2 = short(&v["data"]["memory"]);
    let v = json(barnhouse(&root).args(["memory", "search", "commit"]), 0);
    assert_eq!(
        v["data"]["items"][0]["version"], 1,
        "approved version unchanged"
    );

    json(barnhouse(&root).args(["memory", "approve", &v2]), 0);
    let v = json(
        barnhouse(&root).args(["memory", "search", "commit", "--all"]),
        0,
    );
    let statuses: Vec<&str> = v["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["status"].as_str().unwrap())
        .collect();
    assert_eq!(statuses.len(), 2);
    assert!(
        statuses.contains(&"approved") && statuses.contains(&"superseded"),
        "{statuses:?}"
    );

    // Deciding an already-decided version is a conflict.
    let v = json(barnhouse(&root).args(["memory", "approve", &v2]), 5);
    assert_eq!(v["error"]["kind"], "already_exists");
}

#[test]
fn reject_and_content_file() {
    let (tmp, root) = workspace();
    let file = tmp.path().join("note.md");
    fs::write(&file, "Retries above 3 overload billing.\n").unwrap();
    let v = json(
        barnhouse(&root)
            .args([
                "memory",
                "propose",
                "--type",
                "known_bug",
                "--title",
                "Retry storm",
            ])
            .arg("--content-file")
            .arg(&file),
        0,
    );
    assert_eq!(
        v["data"]["memory"]["content"],
        "Retries above 3 overload billing."
    );
    let id = short(&v["data"]["memory"]);
    json(
        barnhouse(&root).args(["memory", "reject", &id, "--reason", "duplicate"]),
        0,
    );
    let v = json(
        barnhouse(&root).args(["memory", "search", "--status", "rejected"]),
        0,
    );
    assert_eq!(v["data"]["items"].as_array().unwrap().len(), 1);
}

#[test]
fn verify_marks_changed_sources_stale() {
    let (_tmp, root) = workspace();
    json(
        barnhouse(&root).args([
            "memory",
            "propose",
            "--type",
            "implementation_learning",
            "--title",
            "issueToken echoes the user",
            "--content",
            "issueToken currently returns its input unchanged.",
            "--category",
            "observed",
            "--source",
            "auth-service:src/tokens.ts:1",
            "--approve",
        ]),
        0,
    );
    let v = json(barnhouse(&root).args(["memory", "verify"]), 0);
    assert_eq!(v["data"]["verified"], 1);
    fs::write(
        root.join("auth-service/src/tokens.ts"),
        "export function issueToken(user: string) { return sign(user); }\n",
    )
    .unwrap();
    barnhouse(&root).args(["index", "-q"]).assert().success();
    barnhouse(&root)
        .args(["memory", "verify"])
        .assert()
        .success()
        .stdout(predicate::str::contains("1 stale"))
        .stdout(predicate::str::contains(
            "auth-service:src/tokens.ts changed since it was cited",
        ));
    let v = json(barnhouse(&root).args(["memory", "search", "issueToken"]), 0);
    assert_eq!(v["data"]["items"][0]["verification"], "stale");
}

#[test]
fn error_codes() {
    let (tmp, root) = workspace();
    let base = ["memory", "propose", "--type", "known_bug", "--title", "T"];
    json(
        barnhouse(&root)
            .args(base)
            .args(["--content", "c", "--category", "guess"]),
        2,
    );
    json(
        barnhouse(&root).args([
            "memory",
            "propose",
            "--type",
            "rumour",
            "--title",
            "T",
            "--content",
            "c",
        ]),
        2,
    );
    json(barnhouse(&root).args(base), 2); // no content
    let v = json(
        barnhouse(&root).args(base).args([
            "--content",
            &["token=gh", "p_", "abcdefghijklmnopqrstuvwxyz0123456789"].concat(),
        ]),
        2,
    );
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("credentials")
    );
    json(
        barnhouse(&root)
            .args(base)
            .args(["--content", "c", "--category", "observed"]),
        2,
    );
    json(
        barnhouse(&root)
            .args(base)
            .args(["--content", "c", "--repo", "ghost"]),
        2,
    );
    json(
        barnhouse(&root).args(base).args([
            "--content",
            "c",
            "--source",
            "auth-service:../../etc/passwd",
        ]),
        2,
    );
    let v = json(barnhouse(&root).args(["memory", "show", "abcdef12"]), 9);
    assert_eq!(v["error"]["kind"], "not_found");
    barnhouse(&root)
        .args(["memory", "reject", "abcdef12"])
        .assert()
        .code(2); // --reason required
    barnhouse(tmp.path())
        .args(["memory", "search"])
        .assert()
        .code(4);
}

#[test]
fn export_check_and_import_between_workspaces() {
    let (_a_tmp, a) = workspace();
    json(
        barnhouse(&a).args([
            "memory",
            "propose",
            "--type",
            "technical_constraint",
            "--title",
            "Tokens are issued only by auth-service",
            "--content",
            "Call issueToken through the auth API.",
            "--source",
            "auth-service:src/tokens.ts#issueToken",
            "--repo",
            "auth-service",
            "--approve",
        ]),
        0,
    );
    // Default directory: the workspace's .barnhouse-context/memories.
    let v = json(barnhouse(&a).args(["memory", "export", "--check"]), 14);
    assert_eq!(v["data"]["created"].as_array().unwrap().len(), 1);
    let v = json(barnhouse(&a).args(["memory", "export"]), 0);
    let name = v["data"]["created"][0].as_str().unwrap().to_owned();
    let dir = a.join(".barnhouse-context/memories");
    assert!(dir.join(&name).is_file());
    barnhouse(&a)
        .args(["memory", "export", "--check"])
        .assert()
        .code(0)
        .stdout(predicate::str::contains("Up to date."));

    // Another workspace imports the files as proposals.
    let (_b_tmp, b) = workspace();
    let dir_arg = dir.to_str().unwrap();
    barnhouse(&b)
        .args(["memory", "import", "--dir", dir_arg, "--dry-run"])
        .assert()
        .success()
        .stdout(predicate::str::contains("1 would be proposed"));
    let v = json(
        barnhouse(&b).args(["memory", "import", "--dir", dir_arg]),
        0,
    );
    assert_eq!(v["data"]["items"][0]["outcome"], "proposed");
    let v = json(barnhouse(&b).args(["memory", "search", "tokens"]), 0);
    assert!(
        v["data"]["items"].as_array().unwrap().is_empty(),
        "not approved"
    );
    let v = json(
        barnhouse(&b).args(["memory", "search", "--status", "proposed"]),
        0,
    );
    assert_eq!(v["data"]["items"][0]["author"]["kind"], "barnhouse");

    // An invalid file is reported and fails the command; the rest still import.
    fs::write(dir.join("broken.md"), "+++\ntype = 1\n+++\n").unwrap();
    let v = json(
        barnhouse(&b).args(["memory", "import", "--dir", dir_arg]),
        2,
    );
    let outcomes: Vec<&str> = v["data"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["outcome"].as_str().unwrap())
        .collect();
    assert!(outcomes.contains(&"invalid") && outcomes.contains(&"already_proposed"));
}

#[test]
fn capture_docs_and_reviews_as_proposals() {
    let (_tmp, root) = workspace();
    let repo = root.join("auth-service");
    fs::write(
        repo.join("AGENTS.md"),
        "# Agents\n\n## Tokens\n\nNever log tokens, not even truncated ones; audit logs are exported.\n",
    )
    .unwrap();
    let v = json(
        barnhouse(&root).args(["memory", "capture", "docs", "--dry-run"]),
        0,
    );
    assert_eq!(v["data"]["items"][0]["outcome"], "proposed");
    let v = json(
        barnhouse(&root).args(["memory", "search", "--status", "proposed"]),
        0,
    );
    assert!(v["data"]["items"].as_array().unwrap().is_empty());
    barnhouse(&root)
        .args(["memory", "capture", "docs"])
        .assert()
        .success()
        .stdout(predicate::str::contains("1 proposed from 1 read"));

    // A fake `gh` answering the review-comments request.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let bin = _tmp.path().join("bin");
        fs::create_dir(&bin).unwrap();
        let gh = bin.join("gh");
        fs::write(
            &gh,
            "#!/bin/sh\ncat <<'JSON'\n[{\"html_url\":\"https://github.com/o/auth/pull/9#discussion_r1\",\"pull_request_url\":\"https://api.github.com/repos/o/auth/pulls/9\",\"path\":\"src/tokens.ts\",\"line\":1,\"body\":\"Tokens must expire within fifteen minutes; long-lived tokens failed the last security review.\",\"user\":{\"login\":\"reviewer\",\"type\":\"User\"}}]\nJSON\n",
        )
        .unwrap();
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
        let v = json(
            barnhouse(&root).env("PATH", &path).args([
                "memory",
                "capture",
                "reviews",
                "--repo",
                "auth-service",
            ]),
            0,
        );
        assert_eq!(v["data"]["items"][0]["outcome"], "proposed");
        let v = json(
            barnhouse(&root).args(["memory", "search", "--status", "proposed"]),
            0,
        );
        let items = v["data"]["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert!(!v.to_string().contains("reviewer"), "no reviewer identity");

        fs::write(&gh, "#!/bin/sh\necho 'gh: not logged in' >&2\nexit 4\n").unwrap();
        barnhouse(&root)
            .env("PATH", &path)
            .args(["memory", "capture", "reviews", "--repo", "auth-service"])
            .assert()
            .code(13)
            .stderr(predicate::str::contains("not logged in"));
    }
}

#[test]
fn check_reports_memories_on_changed_files() {
    let (_tmp, root) = workspace();
    json(
        barnhouse(&root).args([
            "memory",
            "propose",
            "--type",
            "technical_constraint",
            "--title",
            "Tokens are issued only by auth-service",
            "--content",
            "Call issueToken through the auth API.",
            "--category",
            "observed",
            "--source",
            "auth-service:src/tokens.ts",
            "--repo",
            "auth-service",
            "--approve",
        ]),
        0,
    );
    // Nothing changed: nothing to report.
    let v = json(barnhouse(&root).args(["check"]), 0);
    assert!(v["data"]["findings"].as_array().unwrap().is_empty());

    let file = root.join("auth-service/src/tokens.ts");
    fs::write(
        &file,
        "export function issueToken(u: string) { return u + '!'; }\n",
    )
    .unwrap();
    barnhouse(&root)
        .args(["check"])
        .assert()
        .code(0)
        .stdout(predicate::str::contains(
            "Tokens are issued only by auth-service",
        ))
        .stdout(predicate::str::contains("the cited file changed"))
        .stdout(predicate::str::contains("1 finding(s): 1 high"));
    let v = json(barnhouse(&root).args(["check", "--fail-on", "high"]), 15);
    assert_eq!(v["data"]["findings"][0]["severity"], "high");
    assert_eq!(v["data"]["findings"][0]["memory"]["cited"], "changed");
    barnhouse(&root)
        .args(["check", "--markdown", "--base", "main"])
        .assert()
        .code(0)
        .stdout(predicate::str::contains(
            "| high | `auth-service:src/tokens.ts` (modified) |",
        ));
    barnhouse(&root)
        .args(["check", "--base", "no-such-branch"])
        .assert()
        .code(10)
        .stdout(predicate::str::contains("not checked"));
    barnhouse(&root)
        .args(["check", "--fail-on", "urgent"])
        .assert()
        .code(2);
}

#[test]
fn changes_between_indexes() {
    let (_tmp, root) = workspace();
    barnhouse(&root)
        .args(["changes"])
        .assert()
        .success()
        .stdout(predicate::str::contains("no previous index"));
    fs::write(
        root.join("auth-service/src/tokens.ts"),
        "export function issueToken(user: string) { return user + '!'; }\n\
         export function revoke(t: string) { return t; }\n",
    )
    .unwrap();
    barnhouse(&root).args(["index", "-q"]).assert().success();
    barnhouse(&root)
        .args(["changes", "--dependents"])
        .assert()
        .success()
        .stdout(predicate::str::contains("1 file(s), 2 symbol(s) changed"))
        .stdout(predicate::str::contains("modified  src/tokens.ts"))
        .stdout(predicate::str::contains("added     revoke (function)"));
    let v = json(
        barnhouse(&root).args(["changes", "--repo", "auth-service"]),
        0,
    );
    assert_eq!(v["data"][0]["files"][0]["change"], "modified");
    assert_eq!(v["data"][0]["symbols"][0]["qualified_name"], "issueToken");
    barnhouse(&root)
        .args(["changes", "--repo", "nope"])
        .assert()
        .code(2);
}

#[test]
fn graph_text_dot_and_json() {
    let (_tmp, root) = workspace();
    barnhouse(&root)
        .args(["graph"])
        .assert()
        .success()
        .stdout(predicate::str::contains("1 repositories, 0 links"))
        .stdout(predicate::str::contains("auth-service (no links)"));
    barnhouse(&root)
        .args(["graph", "auth-service:src/tokens.ts#issueToken"])
        .assert()
        .success()
        .stdout(predicate::str::contains("Used by (0):"));
    barnhouse(&root)
        .args(["graph", "auth-service:src/tokens.ts", "--dot"])
        .assert()
        .success()
        .stdout(predicate::str::starts_with("digraph barnhouse {"));
    let v = json(
        barnhouse(&root).args(["graph", "auth-service:src/tokens.ts"]),
        0,
    );
    assert_eq!(v["data"]["center"], "auth-service:src/tokens.ts");
    barnhouse(&root)
        .args(["graph", "auth-service:src/tokens.ts", "--depth", "9"])
        .assert()
        .code(2);
}

#[test]
fn audit_reports_and_fails_only_with_strict() {
    let (_tmp, root) = workspace();
    let clean = json(barnhouse(&root).args(["memory", "audit", "--strict"]), 0);
    assert_eq!(clean["data"]["checked"], 0);
    for _ in 0..2 {
        barnhouse(&root)
            .args(["memory", "propose", "--type", "repository_convention"])
            .args(["--title", "Tokens are issued by auth-service"])
            .args(["--content", "Only auth-service issues user tokens."])
            .assert()
            .success();
    }
    let report = json(barnhouse(&root).args(["memory", "audit"]), 0);
    assert_eq!(report["data"]["checked"], 2);
    assert_eq!(report["data"]["total_pairs"], 1);
    // Usage findings are advisory and reported separately.
    assert_eq!(report["data"]["usage"], serde_json::json!([]));
    assert_eq!(report["data"]["usage_days"], 14);
    barnhouse(&root)
        .args(["memory", "audit", "--strict"])
        .assert()
        .code(7)
        .stdout(predicate::str::contains("possibly duplicate"));
}
