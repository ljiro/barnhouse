//! Helpers shared by the CLI integration tests.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers

pub use barnhouse_testkit::git;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use assert_cmd::Command;
use serde_json::Value;

/// The trust record of this test binary (`BARNHOUSE_CONFIG_DIR`, ADR 0075):
/// shared by its tests so that `init` trusts what a test creates, and never
/// the developer's real file. Tests that need an empty record make their own
/// directory and use [`barnhouse_in`].
pub fn config_dir() -> &'static Path {
    static DIR: OnceLock<tempfile::TempDir> = OnceLock::new();
    DIR.get_or_init(|| tempfile::tempdir().unwrap()).path()
}

/// A fresh, empty trust-record directory for one test.
pub fn empty_config_dir() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("cfg");
    (tmp, dir)
}

pub fn barnhouse(cwd: &Path) -> Command {
    barnhouse_in(cwd, config_dir())
}

/// `barnhouse` with its own trust-record directory.
pub fn barnhouse_in(cwd: &Path, config_dir: &Path) -> Command {
    let mut cmd = Command::new(assert_cmd::cargo::cargo_bin!("barnhouse"));
    cmd.current_dir(cwd)
        .env("BARNHOUSE_CONFIG_DIR", config_dir)
        .env_remove("BARNHOUSE_WORKSPACE")
        .env_remove("BARNHOUSE_LOG");
    cmd
}

pub fn json(cmd: &mut Command, code: i32) -> Value {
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
