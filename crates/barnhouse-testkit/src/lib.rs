//! Test helpers shared by Barnhouse crates. Use as a dev-dependency only.
//!
//! Depends on `std` alone, so every crate (including the lowest layers) can use it.
//! Git runs isolated from the user's and the system's configuration.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

/// Author and committer name of every commit made through this crate.
pub const TEST_NAME: &str = "T";
/// Author and committer email of every commit made through this crate.
pub const TEST_EMAIL: &str = "t@example.invalid";

fn run(dir: &Path, args: &[&str]) -> Output {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            &format!("user.name={TEST_NAME}"),
            "-c",
            &format!("user.email={TEST_EMAIL}"),
        ])
        .args([
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap_or_else(|e| panic!("cannot run git {args:?}: {e}"));
    assert!(
        output.status.success(),
        "git {args:?} failed ({}): {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

/// Runs `git -C dir args` with the test identity and isolated configuration.
/// Panics with the arguments and Git's stderr when Git cannot run or exits non-zero.
pub fn git(dir: &Path, args: &[&str]) {
    run(dir, args);
}

/// Like [`git`], returning stdout (lossy UTF-8, not trimmed).
pub fn git_out(dir: &Path, args: &[&str]) -> String {
    String::from_utf8_lossy(&run(dir, args).stdout).into_owned()
}

/// `git add -A` then `git commit -q -m message`.
pub fn commit_all(dir: &Path, message: &str) {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", message]);
}

/// Creates `dir` if needed, runs `git init -q` and makes one commit (`init`) of whatever is
/// there; the commit is allowed to be empty.
pub fn init_repo(dir: &Path) {
    fs::create_dir_all(dir).unwrap_or_else(|e| panic!("cannot create {}: {e}", dir.display()));
    git(dir, &["init", "-q"]);
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "--allow-empty", "-m", "init"]);
}
