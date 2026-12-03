//! Integration tests against the real `git` executable, isolated from the
//! user's global/system Git configuration.

use std::fs;
use std::path::Path;
use std::process::Command;

use super::*;

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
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
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?} failed");
}

fn repo_with_commit(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q"]);
    fs::write(dir.join("a.txt"), "a").unwrap();
    git(dir, &["add", "a.txt"]);
    git(dir, &["commit", "-q", "-m", "init"]);
}

#[test]
fn version_is_reported() {
    assert!(GitCli::new().version().unwrap().starts_with("git version"));
}

#[test]
fn missing_executable_is_reported() {
    let g = GitCli::with_program("/nonexistent/barnhouse-git");
    assert!(matches!(g.version().unwrap_err(), GitError::NotInstalled));
}

#[test]
fn discovers_root_from_subdirectory() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("r");
    repo_with_commit(&repo);
    let sub = repo.join("x/y");
    fs::create_dir_all(&sub).unwrap();
    let root = GitCli::new().discover_root(&sub).unwrap();
    assert_eq!(root, fs::canonicalize(&repo).unwrap());
}

#[test]
fn non_repository_is_reported() {
    let tmp = tempfile::tempdir().unwrap();
    let err = GitCli::new().discover_root(tmp.path()).unwrap_err();
    assert!(matches!(err, GitError::NotARepository { .. }), "{err}");
}

#[test]
fn bare_repository_is_rejected() {
    let tmp = tempfile::tempdir().unwrap();
    git(tmp.path(), &["init", "-q", "--bare", "b.git"]);
    let err = GitCli::new()
        .discover_root(&tmp.path().join("b.git"))
        .unwrap_err();
    assert!(matches!(err, GitError::Bare { .. }), "{err}");
}

#[test]
fn inspects_branch_changes_and_redacted_remotes() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("r");
    repo_with_commit(&repo);
    git(
        &repo,
        &[
            "remote",
            "add",
            "origin",
            "https://user:s3cret@example.invalid/o/r.git",
        ],
    );
    git(
        &repo,
        &["remote", "add", "mirror", "git@example.invalid:o/r.git"],
    );
    fs::write(repo.join("a.txt"), "changed").unwrap();
    fs::write(repo.join("new.txt"), "n").unwrap();

    let snap = GitCli::new().inspect(&repo).unwrap();
    assert_eq!(snap.branch.as_deref(), Some("main"));
    assert_eq!(snap.head_commit.as_ref().map(String::len), Some(40));
    assert!(!snap.detached);
    assert_eq!(snap.changes.unstaged, 1);
    assert_eq!(snap.changes.untracked, 1);
    assert_eq!(
        snap.primary_remote_url(),
        Some("https://example.invalid/o/r.git")
    );
    assert!(snap.remotes.iter().all(|r| !r.url.contains("s3cret")));
    assert_eq!(snap.remotes.len(), 2);
}

#[test]
fn inspects_empty_repository() {
    let tmp = tempfile::tempdir().unwrap();
    git(tmp.path(), &["init", "-q"]);
    let snap = GitCli::new().inspect(tmp.path()).unwrap();
    assert_eq!(snap.head_commit, None);
    assert!(snap.remotes.is_empty());
}

#[test]
fn inspection_does_not_modify_the_repository() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("r");
    repo_with_commit(&repo);
    fs::write(repo.join("a.txt"), "dirty").unwrap();
    let index = repo.join(".git/index");
    let before = fs::read(&index).unwrap();
    GitCli::new().inspect(&repo).unwrap();
    assert_eq!(
        fs::read(&index).unwrap(),
        before,
        "index must not be rewritten"
    );
    assert_eq!(fs::read_to_string(repo.join("a.txt")).unwrap(), "dirty");
}

#[test]
fn repository_fsmonitor_config_is_not_executed() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("r");
    repo_with_commit(&repo);
    let marker = tmp.path().join("pwned");
    let script = tmp.path().join("hook.sh");
    fs::write(
        &script,
        format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    }
    git(
        &repo,
        &["config", "core.fsmonitor", script.to_str().unwrap()],
    );
    GitCli::new().inspect(&repo).unwrap();
    assert!(
        !marker.exists(),
        "repository-controlled fsmonitor must not run"
    );
}

#[test]
fn lists_untracked_files_excluding_ignored_ones() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("r");
    repo_with_commit(&repo);
    fs::write(repo.join(".gitignore"), "*.log\n").unwrap();
    fs::create_dir_all(repo.join("src/new")).unwrap();
    fs::write(repo.join("src/new/x.ts"), "x").unwrap();
    fs::write(repo.join("debug.log"), "l").unwrap();
    fs::write(repo.join("a.txt"), "modified, tracked").unwrap();
    let mut got = GitCli::new().untracked_paths(&repo, 10).unwrap();
    got.sort();
    assert_eq!(got, vec![".gitignore", "src/new/x.ts"]);
    // At most limit + 1 entries.
    assert_eq!(GitCli::new().untracked_paths(&repo, 0).unwrap().len(), 1);
}

#[test]
fn changes_since_the_fork_point_include_the_working_tree() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("r");
    repo_with_commit(&repo);
    fs::write(repo.join("b.txt"), "b").unwrap();
    git(&repo, &["add", "b.txt"]);
    git(&repo, &["commit", "-q", "-m", "b"]);
    git(&repo, &["checkout", "-q", "-b", "feature"]);
    fs::write(repo.join("a.txt"), "changed").unwrap();
    git(&repo, &["commit", "-q", "-am", "a"]);
    // main moves on; its change is not part of this branch.
    git(&repo, &["checkout", "-q", "main"]);
    fs::write(repo.join("main-only.txt"), "m").unwrap();
    git(&repo, &["add", "main-only.txt"]);
    git(&repo, &["commit", "-q", "-m", "m"]);
    git(&repo, &["checkout", "-q", "feature"]);
    fs::remove_file(repo.join("b.txt")).unwrap();
    fs::write(repo.join("new file.txt"), "n").unwrap();

    let g = GitCli::new();
    let set = g.changed_since(&repo, Some("main")).unwrap();
    let got: Vec<(&str, FileStatus)> = set
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.status))
        .collect();
    assert_eq!(
        got,
        vec![
            ("a.txt", FileStatus::Modified),
            ("b.txt", FileStatus::Deleted),
            ("new file.txt", FileStatus::Added),
        ]
    );
    // Without a base: uncommitted changes only.
    let set = g.changed_since(&repo, None).unwrap();
    assert_eq!(set.files.len(), 2, "{set:?}");

    for bad in ["--output=/tmp/x", "main..feature", "a b", "HEAD:a.txt", ""] {
        assert!(g.changed_since(&repo, Some(bad)).is_err(), "{bad}");
    }
    assert!(g.changed_since(&repo, Some("no-such-branch")).is_err());
    assert!(valid_revision("origin/main") && valid_revision("HEAD~3"));
}
