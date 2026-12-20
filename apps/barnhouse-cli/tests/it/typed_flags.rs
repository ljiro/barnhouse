//! Flags that take a fixed set of words are checked by the parser: an invalid
//! value exits 2, lists the possible values, and gives `invalid_input` with `--json`.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

use predicates::prelude::*;

use crate::common::barnhouse;

fn json_of(output: &[u8]) -> serde_json::Value {
    serde_json::from_slice(output).expect("stdout is JSON")
}

const INVALID: &[&[&str]] = &[
    &["setup", "vim"],
    &["setup", "cursor", "--scope", "world"],
    &[
        "memory",
        "propose",
        "--type",
        "nope",
        "--title",
        "x",
        "--content",
        "c",
    ],
    &[
        "memory",
        "propose",
        "--type",
        "known_bug",
        "--title",
        "x",
        "--content",
        "c",
        "--category",
        "nope",
    ],
    &[
        "memory",
        "propose",
        "--type",
        "known_bug",
        "--title",
        "x",
        "--content",
        "c",
        "--scope",
        "nope",
    ],
    &["memory", "update", "id", "--category", "nope"],
    &["memory", "search", "--type", "nope"],
    &["memory", "search", "--status", "nope"],
    &["memory", "search", "--category", "nope"],
    &["memory", "search", "--scope", "nope"],
    &["context", "feedback", "id", "item", "nope"],
    &["check", "--fail-on", "nope"],
    &["task", "list", "--status", "nope"],
    &["task", "update", "id", "--status", "nope"],
    &["search", "x", "--kind", "nope"],
    &["search", "x", "--language", "nope"],
    &["eval", "d.json", "--backends", "nope"],
];

#[test]
fn invalid_values_exit_2_in_human_mode() {
    let tmp = tempfile::tempdir().unwrap();
    for args in INVALID {
        barnhouse(tmp.path()).args(*args).assert().code(2).stderr(
            predicate::str::contains("invalid value")
                .or(predicate::str::contains("unknown backend")),
        );
    }
}

#[test]
fn invalid_values_give_the_invalid_input_envelope_with_json() {
    let tmp = tempfile::tempdir().unwrap();
    for args in INVALID {
        let out = barnhouse(tmp.path())
            .arg("--json")
            .args(*args)
            .assert()
            .code(2)
            .get_output()
            .clone();
        let v = json_of(&out.stdout);
        assert_eq!(v["ok"], false, "{args:?}");
        assert_eq!(v["error"]["kind"], "invalid_input", "{args:?}");
    }
}

#[test]
fn the_setup_agent_alias_still_parses() {
    let tmp = tempfile::tempdir().unwrap();
    // Parses (then fails later: there is no workspace here), so not exit 2 from the parser.
    let out = barnhouse(tmp.path())
        .args(["setup", "claude", "--dry-run"])
        .assert()
        .get_output()
        .clone();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.contains("invalid value"), "{err}");
}

#[test]
fn help_lists_the_possible_values() {
    let tmp = tempfile::tempdir().unwrap();
    barnhouse(tmp.path())
        .args(["task", "list", "--help"])
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "[possible values: open, in_progress",
        ));
}

#[test]
fn completions_print_a_script_for_every_shell_without_a_workspace() {
    let tmp = tempfile::tempdir().unwrap();
    for shell in ["bash", "zsh", "fish", "powershell", "elvish"] {
        barnhouse(tmp.path())
            .args(["completions", shell])
            .assert()
            .success()
            .stdout(predicate::str::contains("context"));
    }
    // Completions know the typed values too.
    barnhouse(tmp.path())
        .args(["completions", "zsh"])
        .assert()
        .success()
        .stdout(predicate::str::contains("in_progress"));
    barnhouse(tmp.path())
        .args(["completions", "tcsh"])
        .assert()
        .code(2);
}

#[test]
fn the_man_page_directory_has_the_top_page() {
    let page = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/man/barnhouse.1");
    assert!(page.is_file());
}
