//! Integration tests against the real `git` executable, isolated from the
//! user's global/system Git configuration.

use std::fs;
use std::path::{Path, PathBuf};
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

/// Whether `object` is in `repo`'s local object store (never fetches).
fn has_object(repo: &Path, object: &str) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["cat-file", "-e", object])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_NO_LAZY_FETCH", "1")
        .status()
        .unwrap()
        .success()
}

#[test]
fn partial_clones_never_fetch_missing_objects() {
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("source");
    repo_with_commit(&source);
    let out = Command::new("git")
        .arg("-C")
        .arg(&source)
        .args(["rev-parse", "HEAD:a.txt"])
        .output()
        .unwrap();
    let old_blob = String::from_utf8(out.stdout).unwrap().trim().to_owned();
    fs::write(source.join("a.txt"), "changed").unwrap();
    git(&source, &["commit", "-q", "-am", "change"]);
    git(&source, &["config", "uploadpack.allowFilter", "true"]);

    // A blobless clone holds only the checked-out (newest) blob.
    let clone = tmp.path().join("clone");
    let url = format!("file://{}", source.display());
    git(
        tmp.path(),
        &["clone", "-q", "--filter=blob:none", &url, "clone"],
    );
    assert!(
        !has_object(&clone, &old_blob),
        "setup: blob must be missing"
    );

    let out = GitCli::new()
        .run(Some(&clone), ["cat-file", "-p", old_blob.as_str()])
        .unwrap();
    assert_ne!(out.code, Some(0), "read a missing object: {}", out.stderr);
    assert!(!has_object(&clone, &old_blob), "Barnhouse's call fetched");

    // Control: plain Git does fetch it.
    git(&clone, &["cat-file", "-p", &old_blob]);
    assert!(has_object(&clone, &old_blob), "control: plain Git fetches");
}

#[cfg(unix)]
#[test]
fn sub_second_timeouts_are_reported_in_milliseconds() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let slow = tmp.path().join("slow-git");
    fs::write(&slow, "#!/bin/sh\nexec sleep 5\n").unwrap();
    fs::set_permissions(&slow, fs::Permissions::from_mode(0o755)).unwrap();
    let err = GitCli::with_program(&slow)
        .with_timeout(Duration::from_millis(200))
        .version()
        .unwrap_err();
    assert!(
        matches!(err, GitError::Timeout { millis: 200, .. }),
        "{err}"
    );
    assert!(err.to_string().ends_with("timed out after 200ms"), "{err}");

    let at = |millis| {
        GitError::Timeout {
            command: "git log".into(),
            millis,
        }
        .to_string()
    };
    assert!(at(1500).ends_with("after 1.5s"), "{}", at(1500));
    assert!(at(30_000).ends_with("after 30s"), "{}", at(30_000));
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

/// Option-like revisions are refused before reaching Git and have no side
/// effect (cf. Git-option injection in a diff command, published 2026-11-17).
#[test]
fn option_like_revisions_are_refused_without_side_effects() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("r");
    repo_with_commit(&repo);
    let out = tmp.path().join("out.txt");
    let marker = tmp.path().join("pwned");
    let touch = format!("touch {}", marker.display());
    let g = GitCli::new();
    for bad in [
        format!("--output={}", out.display()),
        "-n1".to_owned(),
        "-".to_owned(),
        "-c".to_owned(),
        format!("--exec={touch}"),
        format!("--upload-pack={touch}"),
        format!("-ccore.pager={touch}"),
        format!("--output {}", out.display()),
    ] {
        assert!(!valid_revision(&bad), "{bad}");
        assert!(g.changed_since(&repo, Some(&bad)).is_err(), "{bad}");
    }
    // Option text after a valid start is a (nonexistent) revision, not an
    // option: `--end-of-options` precedes it.
    // The path is relative (Git would resolve it in the repository): an
    // absolute Windows path holds `:` and `\`, which are refused anyway.
    let embedded = "HEAD@{--output=embedded.txt}";
    assert!(valid_revision(embedded));
    assert!(g.changed_since(&repo, Some(embedded)).is_err());
    assert!(
        !repo.join("embedded.txt").exists(),
        "--output must not create a file"
    );
    assert!(!out.exists(), "--output must not create a file");
    assert!(!marker.exists(), "no injected command may run");
}

/// Repository paths go after `-C` (always its value); file paths in the
/// repository come back as data and never become arguments.
#[test]
fn option_like_paths_are_not_options() {
    let tmp = tempfile::tempdir().unwrap();
    let out = tmp.path().join("out.txt");
    let g = GitCli::new();
    for bad in [format!("--output={}", out.display()), "--version".into()] {
        assert!(g.discover_root(Path::new(&bad)).is_err(), "{bad}");
        assert!(g.inspect(Path::new(&bad)).is_err(), "{bad}");
    }
    assert!(!out.exists());

    // A repository whose directory and files look like options.
    let repo = tmp
        .path()
        .join(format!("--output={}", out.display()).replace(['/', '\\', ':'], "_"));
    repo_with_commit(&repo);
    fs::write(repo.join("-n1"), "x").unwrap();
    git(&repo, &["add", "--", "-n1"]);
    git(&repo, &["commit", "-q", "-m", "dash"]);
    fs::write(repo.join("-n1"), "changed").unwrap();
    fs::write(repo.join("--output=x"), "new").unwrap();
    assert_eq!(
        g.discover_root(&repo).unwrap(),
        fs::canonicalize(&repo).unwrap()
    );
    let set = g.changed_since(&repo, Some("HEAD~1")).unwrap();
    let paths: Vec<&str> = set.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, vec!["--output=x", "-n1"]);
    assert!(!out.exists());
    assert!(!repo.join("x").exists());
}

/// Inherited `GIT_DIR`, `GIT_WORK_TREE`, `GIT_INDEX_FILE`, config and
/// external-diff variables must not redirect Barnhouse's Git calls. The
/// environment is process-wide, so the check runs in a child test process.
#[test]
fn inherited_git_environment_does_not_redirect_calls() {
    const CHILD: &str = "BARNHOUSE_TEST_GIT_ENV_CHILD";
    if let Some(dirs) = std::env::var_os(CHILD) {
        let dirs = std::path::PathBuf::from(dirs);
        let (repo, other, marker) = (dirs.join("r"), dirs.join("other"), dirs.join("pwned"));
        let g = GitCli::new();
        assert_eq!(
            g.discover_root(&repo).unwrap(),
            fs::canonicalize(&repo).unwrap()
        );
        let snap = g.inspect(&repo).unwrap();
        assert_eq!(snap.branch.as_deref(), Some("main"));
        assert_eq!(snap.changes.unstaged, 1, "{snap:?}");
        let set = g.changed_since(&repo, Some("main")).unwrap();
        let paths: Vec<&str> = set.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, vec!["a.txt"]);
        assert!(!marker.exists(), "no external program may run");
        assert!(!other.join("index.bh").exists(), "no foreign index");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("r");
    repo_with_commit(&repo);
    fs::write(repo.join("a.txt"), "dirty").unwrap();
    let other = tmp.path().join("other");
    repo_with_commit(&other);
    git(&other, &["checkout", "-q", "-b", "elsewhere"]);
    fs::write(other.join("o.txt"), "o").unwrap();
    git(&other, &["add", "o.txt"]);
    git(&other, &["commit", "-q", "-m", "o"]);
    let marker = tmp.path().join("pwned");
    let script = tmp.path().join("ext.sh");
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
    let script = script.to_str().unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "tests::inherited_git_environment_does_not_redirect_calls",
            "--nocapture",
        ])
        .env(CHILD, tmp.path())
        .env("GIT_DIR", other.join(".git"))
        .env("GIT_WORK_TREE", &other)
        .env("GIT_INDEX_FILE", other.join("index.bh"))
        .env("GIT_OBJECT_DIRECTORY", other.join(".git/objects"))
        .env("GIT_EXTERNAL_DIFF", script)
        .env("GIT_PAGER", script)
        .env(
            "GIT_CONFIG_PARAMETERS",
            format!("'diff.external'='{script}'"),
        )
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "core.fsmonitor")
        .env("GIT_CONFIG_VALUE_0", script)
        .status()
        .unwrap();
    assert!(status.success(), "child check failed");
    assert!(!marker.exists());
}

#[test]
fn a_reused_status_answers_one_further_call_only() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("r");
    repo_with_commit(&repo);
    let g = GitCli::new().reusing_status();
    let reported = |g: &GitCli| g.working_state(&repo).unwrap().paths;
    assert!(reported(&g).is_empty());
    fs::write(repo.join("b.txt"), "b").unwrap();
    // A clone shares the one reuse; the call after it looks again.
    assert!(reported(&g.clone()).is_empty());
    assert_eq!(reported(&g), ["b.txt"]);
    // Without opting in, every call looks.
    assert_eq!(reported(&GitCli::new()), ["b.txt"]);
}

#[test]
fn a_shared_status_answers_every_look_while_it_is_young() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("r");
    repo_with_commit(&repo);
    let reported = |g: &GitCli| g.working_state(&repo).unwrap().paths;
    let base = GitCli::new();
    let g = base.sharing_status();
    assert!(reported(&g).is_empty());
    fs::write(repo.join("b.txt"), "b").unwrap();
    // Looks within the window (clones included) reuse the first status.
    assert!(reported(&g).is_empty());
    assert!(reported(&g.clone()).is_empty());
    // An old status is not reused; the new one answers the following looks.
    std::thread::sleep(std::time::Duration::from_millis(1_100));
    assert_eq!(reported(&g), ["b.txt"]);
    fs::write(repo.join("c.txt"), "c").unwrap();
    assert_eq!(reported(&g), ["b.txt"]);
    // Other copies and plain inspectors always look; each query takes its own.
    assert_eq!(reported(&base), ["b.txt", "c.txt"]);
    assert_eq!(reported(&base.sharing_status()), ["b.txt", "c.txt"]);
}

#[test]
fn sharing_keeps_the_once_rule_of_a_reusing_inspector() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("r");
    repo_with_commit(&repo);
    let reported = |g: &GitCli| g.working_state(&repo).unwrap().paths;
    let hook = GitCli::new().reusing_status();
    assert!(reported(&hook).is_empty());
    fs::write(repo.join("b.txt"), "b").unwrap();
    // The copy shares the hook's stored status once, as the hook itself would.
    let query = hook.sharing_status();
    assert!(reported(&query).is_empty());
    assert_eq!(reported(&query), ["b.txt"]);
}

fn git_in(dir: &Path, args: &[&str]) {
    git(dir, args);
}

/// A repository with `a.txt` committed, a cache directory and a caching handle.
fn flag_cache_fixture() -> (tempfile::TempDir, PathBuf, PathBuf, GitCli) {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    repo_with_commit(&repo);
    let dir = tmp.path().join("cache");
    let git = GitCli::new().caching_flags(dir.clone());
    (tmp, repo, dir, git)
}

#[test]
fn flag_cache_answers_without_git_while_the_index_is_unchanged() {
    let (_tmp, repo, dir, git) = flag_cache_fixture();
    assert!(git.tracked_paths(&repo, true).unwrap().is_empty());
    assert!(!git.can_hide_changes(&repo, &[]).unwrap());
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "one cache file");
    // A program that cannot run proves the answers come from the cache.
    let offline = GitCli::with_program("/nonexistent/git").caching_flags(dir);
    assert!(offline.tracked_paths(&repo, true).unwrap().is_empty());
    // `git var -l` depends on configuration, not the index: never kept.
    assert!(offline.can_hide_changes(&repo, &[]).is_err());
    assert_eq!(
        offline
            .tracked_attribute_files(&fs::canonicalize(&repo).unwrap())
            .unwrap(),
        Some(vec![])
    );
    assert!(
        offline.tracked_paths(&repo, false).is_err(),
        "ordinary list is not kept"
    );
}

#[test]
fn flag_cache_key_is_hashed_once_where_status_is_reused() {
    use crate::flag_cache::HASHED;
    let (_tmp, repo, _dir, git) = flag_cache_fixture();
    let root = fs::canonicalize(&repo).unwrap();
    let git = git.reusing_status();
    HASHED.with(|c| c.set(0));
    assert!(git.tracked_paths(&root, true).unwrap().is_empty());
    assert!(!git.can_hide_changes(&root, &[]).unwrap());
    // One hash for the key, one in `store` for the first miss, one in
    // `store` for the second; the keys themselves were computed once.
    assert_eq!(HASHED.with(std::cell::Cell::get), 3);
    // Without reuse every lookup hashes.
    let plain = GitCli::new().caching_flags(_dir);
    HASHED.with(|c| c.set(0));
    plain.tracked_paths(&root, true).unwrap();
    plain.tracked_paths(&root, true).unwrap();
    assert_eq!(
        HASHED.with(std::cell::Cell::get),
        2,
        "two lookups, two hashes (hit)"
    );
}

#[test]
fn flag_cache_follows_the_index() {
    let (_tmp, repo, _dir, git) = flag_cache_fixture();
    assert!(git.tracked_paths(&repo, true).unwrap().is_empty());
    for flag in ["--assume-unchanged", "--skip-worktree"] {
        git_in(&repo, &["update-index", flag, "a.txt"]);
        assert_eq!(git.tracked_paths(&repo, true).unwrap(), ["a.txt"], "{flag}");
        assert_eq!(
            git.tracked_paths(&repo, true).unwrap(),
            GitCli::new().tracked_paths(&repo, true).unwrap()
        );
        let undo = flag.replace("--", "--no-");
        git_in(&repo, &["update-index", &undo, "a.txt"]);
        assert!(git.tracked_paths(&repo, true).unwrap().is_empty(), "{undo}");
    }
}

#[test]
fn flag_cache_sees_attributes_added_to_the_index_and_edited_files() {
    let (_tmp, repo, _dir, git) = flag_cache_fixture();
    assert!(!git.can_hide_changes(&repo, &[]).unwrap());
    // Edited, not tracked: the index does not change, the file is read anyway.
    fs::write(repo.join(".gitattributes"), "*.txt filter=lfs\n").unwrap();
    assert!(git.can_hide_changes(&repo, &[]).unwrap());
    fs::write(repo.join(".gitattributes"), "*.txt text\n").unwrap();
    assert!(!git.can_hide_changes(&repo, &[]).unwrap());
    // Tracked: the index changes, the list is read again.
    git_in(&repo, &["add", ".gitattributes"]);
    fs::write(repo.join(".gitattributes"), "*.txt filter=lfs\n").unwrap();
    assert!(git.can_hide_changes(&repo, &[]).unwrap());
    fs::remove_file(repo.join(".gitattributes")).unwrap();
    assert!(
        git.can_hide_changes(&repo, &[]).unwrap(),
        "tracked file missing"
    );
}

#[test]
fn flag_cache_ignores_damage_and_unsupported_layouts() {
    let (_tmp, repo, dir, git) = flag_cache_fixture();
    git_in(&repo, &["update-index", "--assume-unchanged", "a.txt"]);
    assert_eq!(git.tracked_paths(&repo, true).unwrap(), ["a.txt"]);
    let file = fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
    fs::write(&file, b"{not json").unwrap();
    assert_eq!(git.tracked_paths(&repo, true).unwrap(), ["a.txt"]);
    // The damaged file was replaced by a good one.
    let offline = GitCli::with_program("/nonexistent/git").caching_flags(dir.clone());
    assert_eq!(offline.tracked_paths(&repo, true).unwrap(), ["a.txt"]);
    // A split index keeps part of its content elsewhere: no cache.
    git_in(&repo, &["update-index", "--split-index"]);
    assert!(
        GitCli::with_program("/nonexistent/git")
            .caching_flags(dir)
            .tracked_paths(&repo, true)
            .is_err()
    );
    assert_eq!(git.tracked_paths(&repo, true).unwrap(), ["a.txt"]);
}

#[cfg(unix)]
#[test]
fn a_timed_out_git_is_killed_and_the_error_comes_back_promptly() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let slow = tmp.path().join("slow-git");
    fs::write(&slow, "#!/bin/sh\nexec sleep 30\n").unwrap();
    fs::set_permissions(&slow, fs::Permissions::from_mode(0o755)).unwrap();
    let began = Instant::now();
    let err = GitCli::with_program(&slow)
        .with_timeout(Duration::from_millis(100))
        .version()
        .unwrap_err();
    assert!(matches!(err, GitError::Timeout { .. }), "{err}");
    assert!(
        began.elapsed() < Duration::from_secs(5),
        "{:?}",
        began.elapsed()
    );
}

#[test]
fn a_basic_inspection_leaves_out_the_remotes_and_the_default_branch() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    repo_with_commit(&repo);
    git(
        &repo,
        &["remote", "add", "origin", "https://example.invalid/r.git"],
    );
    let full = GitCli::new().inspect(&repo).unwrap();
    let basic = GitCli::new().inspect_basic(&repo).unwrap();
    assert_eq!(full.remotes.len(), 1);
    assert!(basic.remotes.is_empty() && basic.default_branch.is_none());
    assert_eq!(
        (
            &basic.head_commit,
            &basic.branch,
            &basic.changes,
            &basic.root
        ),
        (&full.head_commit, &full.branch, &full.changes, &full.root)
    );
}
