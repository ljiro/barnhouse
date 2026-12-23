//! A read-only command on a database older than the binary says what to do (exit 6) instead of
//! failing with a raw "no such column", and never touches the file. A command that writes
//! migrates it (with a backup); `doctor` still reports instead of failing.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use std::fs;
use std::path::{Path, PathBuf};

use predicates::prelude::*;
use rusqlite::Connection;

use crate::common::{barnhouse, git, json};

const FIXTURE: &str = "../../fixtures/databases/schema-v15-sample.db";

/// A workspace (id `fixture`, one registered repository) whose database is a copy of the
/// schema-15 fixture made by v0.1.0.
fn old_workspace() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap().join("ws");
    fs::create_dir(&root).unwrap();
    barnhouse(&root)
        .args(["init", "--id", "fixture", "-q"])
        .assert()
        .success();
    let repo = root.join("a");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/a.ts"), "export const a = 1;\n").unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    barnhouse(&root)
        .args(["repo", "add", "a", "-q"])
        .assert()
        .success();

    let db = root.join(".barnhouse/state/barnhouse.db");
    for suffix in ["-wal", "-shm"] {
        let mut side = db.clone().into_os_string();
        side.push(suffix);
        let _ = fs::remove_file(side);
    }
    fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE), &db).unwrap();
    (tmp, root, db)
}

fn schema_version(db: &Path) -> u32 {
    Connection::open(db)
        .unwrap()
        .query_row("SELECT MAX(version) FROM schema_migrations", [], |r| {
            r.get(0)
        })
        .unwrap()
}

fn files_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Every command that opens the database read-only (`OpenMode::ReadOnly`) and whose first
/// query is not on an old-schema-safe table.
const READ_ONLY_COMMANDS: &[&[&str]] = &[
    &["index", "status"],
    &["check"],
    &["changes"],
    &["map"],
    &["graph"],
    &["activity"],
    &["memory", "search", "x"],
    &["memory", "show", "x"],
    &["task", "list"],
    &["task", "show", "x"],
    &["backends"],
    &["context", "explain", "x"],
    &["context", "expand", "x"],
];

#[test]
fn read_only_commands_say_what_to_do_and_leave_the_database_alone() {
    let (_tmp, root, db) = old_workspace();
    let state = db.parent().unwrap().to_owned();
    let bytes = fs::read(&db).unwrap();
    let files = files_in(&state);

    for args in READ_ONLY_COMMANDS {
        barnhouse(&root).args(*args).assert().code(6).stderr(
            predicate::str::contains("database schema is at version 15 but this build needs")
                .and(predicate::str::contains("barnhouse repo list"))
                .and(predicate::str::contains("a backup is written first"))
                .and(predicate::str::contains("no such column").not())
                // The storage hint would send the user to `doctor`/`db restore`.
                .and(predicate::str::contains("hint:").not()),
        );
        assert_eq!(fs::read(&db).unwrap(), bytes, "{args:?} changed the file");
        assert_eq!(files_in(&state), files, "{args:?} created files");
    }

    // JSON: the stable kind, the same message, no hint.
    let v = json(barnhouse(&root).args(["index", "status"]), 6);
    assert!(!v["error"]["message"].as_str().unwrap().contains("doctor"));
    assert_eq!(v["error"]["kind"], "storage");
    assert!(
        v["error"]["message"]
            .as_str()
            .unwrap()
            .contains("version 15 but this build needs")
    );
    assert!(v["error"].get("hint").is_none());
    assert_eq!(fs::read(&db).unwrap(), bytes);
}

#[test]
fn doctor_reports_the_old_schema_without_migrating_it() {
    let (_tmp, root, db) = old_workspace();
    let bytes = fs::read(&db).unwrap();
    barnhouse(&root).arg("doctor").assert().stdout(
        predicate::str::contains("database.open")
            .and(predicate::str::contains("schema version 15 of")),
    );
    assert_eq!(fs::read(&db).unwrap(), bytes);
}

#[test]
fn the_named_command_migrates_with_a_backup_and_the_readers_then_work() {
    let (_tmp, root, db) = old_workspace();
    barnhouse(&root).args(["repo", "list"]).assert().success();
    assert!(schema_version(&db) > 15);
    let backups: Vec<String> = files_in(&db.parent().unwrap().join("backups"));
    assert!(
        backups.iter().any(|n| n.contains("pre-migration-v15-to-v")),
        "{backups:?}"
    );
    barnhouse(&root)
        .args(["index", "status"])
        .assert()
        .success();
    barnhouse(&root).arg("check").assert().success();
}

/// `eval` opens the database read-only after its own checks.
#[test]
fn eval_says_what_to_do_on_an_old_database() {
    let (tmp, root, db) = old_workspace();
    let dataset = tmp.path().join("eval.json");
    fs::write(
        &dataset,
        r#"{"version":1,"cases":[{"id":"c","task":"t","relevant":["a:src/a.ts"],"repositories":["a"]}]}"#,
    )
    .unwrap();
    let bytes = fs::read(&db).unwrap();
    barnhouse(&root)
        .arg("eval")
        .arg(&dataset)
        .assert()
        .code(6)
        .stderr(
            predicate::str::contains("version 15 but this build needs")
                .and(predicate::str::contains("doctor").not()),
        );
    assert_eq!(fs::read(&db).unwrap(), bytes);
}

/// With `auto_refresh` (the default) a query syncs the index first, which writes, so it
/// migrates the database (with a backup) and answers. With it off, the query opens the
/// database read-only and gets the message.
#[test]
fn search_migrates_under_auto_refresh_and_says_what_to_do_without_it() {
    let (_tmp, root, db) = old_workspace();
    let config = root.join(".barnhouse/config.toml");
    let text = fs::read_to_string(&config).unwrap();
    assert!(text.contains("auto_refresh = true"));
    fs::write(
        &config,
        text.replace("auto_refresh = true", "auto_refresh = false"),
    )
    .unwrap();
    let bytes = fs::read(&db).unwrap();
    for args in [&["search", "a"][..], &["symbol", "a"][..]] {
        barnhouse(&root).args(args).assert().code(6).stderr(
            predicate::str::contains("version 15 but this build needs")
                .and(predicate::str::contains("doctor").not()),
        );
        assert_eq!(fs::read(&db).unwrap(), bytes, "{args:?}");
    }

    fs::write(&config, text).unwrap();
    barnhouse(&root).args(["search", "a"]).assert().success();
    assert!(schema_version(&db) > 15);
    assert!(
        files_in(&db.parent().unwrap().join("backups"))
            .iter()
            .any(|n| n.contains("pre-migration-v15-to-v"))
    );
}
