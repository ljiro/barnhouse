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

// --- Attribute reach (ADR 0066): which files a conversion attribute covers.

fn reach_files(git: &GitCli, repo: &Path) -> Vec<String> {
    match git.attribute_reach(repo, &[]).unwrap() {
        AttributeReach::Files(mut files) => {
            files.sort();
            files
        }
        other => panic!("expected files, got {other:?}"),
    }
}

/// What Git itself says: tracked files with any of the three attributes
/// not unspecified (set, unset or valued), through `git check-attr`.
fn check_attr_files(repo: &Path) -> Vec<String> {
    use std::io::Write;
    let listed = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["ls-files", "-z"])
        .output()
        .unwrap()
        .stdout;
    let mut child = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args([
            "check-attr",
            "-z",
            "--stdin",
            "filter",
            "ident",
            "working-tree-encoding",
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(&listed).unwrap();
    let out = child.wait_with_output().unwrap().stdout;
    let fields: Vec<&[u8]> = out.split(|b| *b == 0).collect();
    let mut files: Vec<String> = fields
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|c| c[2] != b"unspecified")
        .map(|c| String::from_utf8_lossy(c[0]).into_owned())
        .collect();
    files.sort();
    files.dedup();
    files
}

fn write_all(repo: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let path = repo.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

#[test]
fn attribute_reach_is_the_files_a_conversion_attribute_covers() {
    let (_tmp, repo, _dir, git) = flag_cache_fixture();
    // `rot` stands in for LFS: any clean/smudge pair will do.
    git_in(&repo, &["config", "filter.rot.clean", "cat"]);
    git_in(&repo, &["config", "filter.rot.smudge", "cat"]);
    write_all(
        &repo,
        &[
            (
                ".gitattributes",
                "*.bin filter=rot diff=lfs merge=lfs -text\n*.set filter\n*.unset -filter\n\
                 *.empty filter=\n*.id ident\n*.enc working-tree-encoding=ISO-8859-1\n\
                 *.mac stripped\n[attr]stripped filter=rot\n*.nope !filter\n*.eol text eol=lf\n",
            ),
            ("sub/.gitattributes", "*.nested filter=rot\n*.bin -filter\n"),
        ],
    );
    for stem in [
        "bin", "set", "unset", "empty", "id", "enc", "mac", "nope", "eol", "nested", "plain",
    ] {
        write_all(
            &repo,
            &[
                (&format!("f.{stem}"), "x\n"),
                (&format!("sub/g.{stem}"), "x\n"),
            ],
        );
    }
    git_in(&repo, &["add", "-A"]);
    git_in(&repo, &["commit", "-q", "-m", "files"]);
    let reached = reach_files(&git, &repo);
    // Exactly what `git check-attr` says, as a superset of what can convert.
    assert_eq!(reached, check_attr_files(&repo));
    for hit in [
        "f.bin",
        "f.set",
        "f.empty",
        "f.id",
        "f.enc",
        "f.mac",
        "sub/g.nested",
        "sub/g.mac",
        "f.unset",
    ] {
        assert!(reached.iter().any(|p| p == hit), "{hit} in {reached:?}");
    }
    // Nested `-filter` overrides the parent's `*.bin` for that directory
    // (unset is still listed: a superset is allowed, never a subset).
    for miss in [
        "f.plain",
        "f.nested",
        "f.nope",
        "f.eol",
        "sub/g.plain",
        "sub/g.nope",
        "sub/g.eol",
        "a.txt",
        ".gitattributes",
        "sub/.gitattributes",
    ] {
        assert!(!reached.iter().any(|p| p == miss), "{miss} in {reached:?}");
    }
}

#[test]
fn attribute_reach_sees_private_and_global_attribute_files() {
    let (tmp, repo, _dir, git) = flag_cache_fixture();
    write_all(&repo, &[("one.dat", "x\n"), ("two.txt", "x\n")]);
    git_in(&repo, &["add", "-A"]);
    assert_eq!(
        git.attribute_reach(&repo, &[]).unwrap(),
        AttributeReach::Nothing
    );
    // Repository-private.
    write_all(&repo, &[(".git/info/attributes", "*.dat filter=rot\n")]);
    assert_eq!(reach_files(&git, &repo), ["one.dat"]);
    // A file named by `core.attributesFile`.
    fs::remove_file(repo.join(".git/info/attributes")).unwrap();
    let global = tmp.path().join("global-attributes");
    fs::write(&global, "*.txt ident\n").unwrap();
    git_in(
        &repo,
        &["config", "core.attributesFile", global.to_str().unwrap()],
    );
    assert_eq!(reach_files(&git, &repo), ["a.txt", "two.txt"]);
}

#[test]
fn attribute_reach_is_nothing_without_conversions_and_for_line_endings() {
    let (_tmp, repo, _dir, git) = flag_cache_fixture();
    assert_eq!(
        git.attribute_reach(&repo, &[]).unwrap(),
        AttributeReach::Nothing
    );
    write_all(
        &repo,
        &[(".gitattributes", "* text=auto eol=lf\n*.png binary\n")],
    );
    assert_eq!(
        git.attribute_reach(&repo, &[]).unwrap(),
        AttributeReach::Nothing
    );
    assert!(!git.can_hide_changes(&repo, &[]).unwrap());
}

#[test]
fn attribute_reach_is_everything_when_the_attributes_cannot_be_vouched_for() {
    let (_tmp, repo, _dir, git) = flag_cache_fixture();
    write_all(&repo, &[(".gitattributes", "*.txt filter=rot\n")]);
    git_in(&repo, &["add", ".gitattributes"]);
    assert_eq!(reach_files(&git, &repo), ["a.txt"]);
    // A tracked attributes file missing from the working tree: Git falls
    // back to the committed one, which these checks do not read.
    fs::remove_file(repo.join(".gitattributes")).unwrap();
    assert_eq!(
        git.attribute_reach(&repo, &[]).unwrap(),
        AttributeReach::Everything
    );
    // An attributes file that cannot be read.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        write_all(&repo, &[(".gitattributes", "*.txt filter=rot\n")]);
        let mode = fs::Permissions::from_mode(0o000);
        fs::set_permissions(repo.join(".gitattributes"), mode).unwrap();
        let readable = fs::read(repo.join(".gitattributes")).is_ok();
        let reach = git.attribute_reach(&repo, &[]).unwrap();
        if !readable {
            assert_eq!(reach, AttributeReach::Everything);
        }
    }
}

/// A `git` that records every attribute-pathspec call and, if `fail`
/// exists, fails them. Returns its path and the log's.
#[cfg(unix)]
fn recording_git(dir: &Path) -> (PathBuf, PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let (script, log, fail) = (
        dir.join("git-record"),
        dir.join("attr-calls"),
        dir.join("fail"),
    );
    fs::write(
        &script,
        format!(
            "#!/bin/sh\nfor a in \"$@\"; do case \"$a\" in *attr:*) echo call >> '{}'; \
             if [ -e '{}' ]; then echo unsupported >&2; exit 128; fi;; esac; done\nexec git \"$@\"\n",
            log.display(),
            fail.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    (script, log, fail)
}

#[cfg(unix)]
#[test]
fn attribute_reach_is_asked_once_per_index_and_attributes_state() {
    let (tmp, repo, dir, _git) = flag_cache_fixture();
    let (script, log, fail) = recording_git(tmp.path());
    let git = GitCli::with_program(&script).caching_flags(dir);
    let calls = || fs::read_to_string(&log).map_or(0, |t| t.lines().count());
    write_all(
        &repo,
        &[(".gitattributes", "*.txt filter=rot\n"), ("b.txt", "b\n")],
    );
    git_in(&repo, &["add", "-A"]);
    assert_eq!(reach_files(&git, &repo), ["a.txt", "b.txt"]);
    assert_eq!(reach_files(&git, &repo), ["a.txt", "b.txt"]);
    assert_eq!(calls(), 1, "second look comes from the cache");
    // The index changes: asked again.
    write_all(&repo, &[("c.txt", "c\n")]);
    git_in(&repo, &["add", "c.txt"]);
    assert_eq!(reach_files(&git, &repo), ["a.txt", "b.txt", "c.txt"]);
    assert_eq!(calls(), 2);
    // An attributes file changes without the index changing: asked again.
    write_all(
        &repo,
        &[(".gitattributes", "*.txt filter=rot\n*.log ident\n")],
    );
    assert_eq!(reach_files(&git, &repo).len(), 3);
    assert_eq!(calls(), 3);
    write_all(&repo, &[(".gitattributes", "b.txt filter=rot\n")]);
    assert_eq!(reach_files(&git, &repo), ["b.txt"]);
    assert_eq!(calls(), 4);
    // A cached answer is never used for other attributes: back to the first
    // bytes gives a hit only because the index stayed the same too.
    assert_eq!(reach_files(&git, &repo), ["b.txt"]);
    assert_eq!(calls(), 4);
    // The fallback: Git cannot answer, so the caller must check everything.
    fs::write(&fail, "").unwrap();
    write_all(&repo, &[(".gitattributes", "c.txt filter=rot\n")]);
    assert!(git.attribute_reach(&repo, &[]).is_err());
    // …and nothing wrong was stored for the next call.
    fs::remove_file(&fail).unwrap();
    assert_eq!(reach_files(&git, &repo), ["c.txt"]);
}

#[test]
fn attribute_reach_ignores_a_damaged_cache_file() {
    let (_tmp, repo, dir, git) = flag_cache_fixture();
    write_all(&repo, &[(".gitattributes", "*.txt filter=rot\n")]);
    assert_eq!(reach_files(&git, &repo), ["a.txt"]);
    let file = fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
    fs::write(&file, b"{\"index\":\"x\",\"reach\":3}").unwrap();
    assert_eq!(reach_files(&git, &repo), ["a.txt"]);
}

#[test]
fn attribute_reach_cache_follows_every_attributes_source() {
    let (tmp, repo, dir, git) = flag_cache_fixture();
    write_all(
        &repo,
        &[
            (".gitattributes", "*.nope filter=rot\n"),
            ("sub/one.dat", "x\n"),
            ("sub/two.log", "x\n"),
            ("top.log", "x\n"),
        ],
    );
    git_in(&repo, &["add", "-A"]);
    // A cache hit would repeat the first answer; each step must change it.
    assert_eq!(reach_files(&git, &repo), Vec::<String>::new());
    // A tracked nested file edited without the index changing.
    write_all(&repo, &[("sub/.gitattributes", "*.dat filter=rot\n")]);
    git_in(&repo, &["add", "sub/.gitattributes"]);
    assert_eq!(reach_files(&git, &repo), ["sub/one.dat"]);
    write_all(&repo, &[("sub/.gitattributes", "*.log filter=rot\n")]);
    assert_eq!(reach_files(&git, &repo), ["sub/two.log"]);
    // A nested file Git reported but the index does not know yet.
    write_all(&repo, &[("sub/.gitattributes", "*.dat filter=rot\n")]);
    git_in(&repo, &["add", "sub/.gitattributes"]);
    assert_eq!(reach_files(&git, &repo), ["sub/one.dat"]);
    write_all(&repo, &[("deep/.gitattributes", "*.log ident\n")]);
    let reported = ["deep/.gitattributes".to_owned()];
    assert_eq!(
        git.attribute_reach(&repo, &reported).unwrap(),
        AttributeReach::Files(vec!["sub/one.dat".to_owned()]),
        "no tracked file under deep/ yet"
    );
    fs::remove_file(repo.join("deep/.gitattributes")).unwrap();
    // `.git/info/attributes`.
    write_all(&repo, &[(".git/info/attributes", "top.log filter=rot\n")]);
    assert_eq!(reach_files(&git, &repo), ["sub/one.dat", "top.log"]);
    fs::remove_file(repo.join(".git/info/attributes")).unwrap();
    // `core.attributesFile`.
    let global = tmp.path().join("global-attributes");
    fs::write(&global, "top.log ident\n").unwrap();
    git_in(
        &repo,
        &["config", "core.attributesFile", global.to_str().unwrap()],
    );
    assert_eq!(reach_files(&git, &repo), ["sub/one.dat", "top.log"]);
    fs::write(&global, "sub/two.log ident\n").unwrap();
    assert_eq!(reach_files(&git, &repo), ["sub/one.dat", "sub/two.log"]);
    git_in(&repo, &["config", "--unset", "core.attributesFile"]);
    assert_eq!(reach_files(&git, &repo), ["sub/one.dat"]);
    // A macro defined in one file and used in another.
    write_all(
        &repo,
        &[
            (".gitattributes", "[attr]strip filter=rot\n"),
            ("sub/.gitattributes", "*.log strip\n"),
        ],
    );
    assert_eq!(reach_files(&git, &repo), ["sub/two.log"]);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1, "one cache file");
    // Attributes read from a tree are not these files: not vouched for.
    git_in(&repo, &["config", "attr.tree", "HEAD"]);
    assert_eq!(
        git.attribute_reach(&repo, &[]).unwrap(),
        AttributeReach::Everything
    );
    assert!(git.can_hide_changes(&repo, &[]).unwrap());
}

#[cfg(unix)]
#[test]
fn attribute_reach_sees_the_xdg_attributes_file() {
    use std::os::unix::fs::PermissionsExt;
    let (tmp, repo, dir, _git) = flag_cache_fixture();
    let xdg = tmp.path().join("xdg");
    write_all(&repo, &[("one.dat", "x\n")]);
    git_in(&repo, &["add", "-A"]);
    let script = tmp.path().join("git-xdg");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\nexport XDG_CONFIG_HOME='{}'\nexec git \"$@\"\n",
            xdg.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    let git = GitCli::with_program(&script).caching_flags(dir);
    assert_eq!(
        git.attribute_reach(&repo, &[]).unwrap(),
        AttributeReach::Nothing
    );
    write_all(&xdg, &[("git/attributes", "*.dat filter=rot\n")]);
    assert_eq!(reach_files(&git, &repo), ["one.dat"]);
    write_all(&xdg, &[("git/attributes", "*.txt filter=rot\n")]);
    assert_eq!(reach_files(&git, &repo), ["a.txt"]);
}

#[test]
fn index_extension_scan_needs_a_signature_with_a_size_that_fits() {
    let mut index = b"DIRC".to_vec();
    index.extend_from_slice(&[0; 40]);
    // No extension.
    index.extend_from_slice(&[7; 20]);
    assert!(!index_has_untracked_cache(&index));
    assert!(!index_has_untracked_cache(b"DIRC"));

    // `UNTR`, a size of 5, five bytes, then the 20-byte checksum.
    let mut with = b"DIRC".to_vec();
    with.extend_from_slice(b"UNTR");
    with.extend_from_slice(&5u32.to_be_bytes());
    with.extend_from_slice(&[1; 5]);
    with.extend_from_slice(&[7; 20]);
    assert!(index_has_untracked_cache(&with));

    // A size that runs past the checksum is a path that happens to say `UNTR`.
    let mut bogus = b"DIRC".to_vec();
    bogus.extend_from_slice(b"UNTR");
    bogus.extend_from_slice(&1_000u32.to_be_bytes());
    bogus.extend_from_slice(&[7; 20]);
    assert!(!index_has_untracked_cache(&bogus));
}

#[test]
fn reports_the_untracked_cache_state_without_changing_the_repository() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("repo");
    repo_with_commit(&repo);
    let git_cli = GitCli::new();

    assert_eq!(git_cli.untracked_cache(&repo).unwrap(), UntrackedCache::Off);
    // Asking changes nothing.
    let before = (
        fs::read(repo.join(".git/config")).unwrap(),
        fs::read(repo.join(".git/index")).unwrap(),
    );
    git_cli.untracked_cache(&repo).unwrap();
    assert_eq!(
        before,
        (
            fs::read(repo.join(".git/config")).unwrap(),
            fs::read(repo.join(".git/index")).unwrap(),
        )
    );
    git(&repo, &["config", "core.untrackedCache", "keep"]);
    assert_eq!(git_cli.untracked_cache(&repo).unwrap(), UntrackedCache::On);
    git(&repo, &["config", "core.untrackedCache", "false"]);
    assert_eq!(git_cli.untracked_cache(&repo).unwrap(), UntrackedCache::Off);
    git(&repo, &["config", "--unset", "core.untrackedCache"]);
    git(&repo, &["update-index", "--force-untracked-cache"]);
    assert_eq!(git_cli.untracked_cache(&repo).unwrap(), UntrackedCache::On);
    git(&repo, &["config", "core.untrackedCache", "false"]);
    git(&repo, &["update-index", "--no-untracked-cache"]);
    git(&repo, &["config", "--unset", "core.untrackedCache"]);
    assert_eq!(git_cli.untracked_cache(&repo).unwrap(), UntrackedCache::Off);
}

#[test]
fn a_status_without_the_untracked_scan_reports_tracked_changes_only() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("r");
    repo_with_commit(&repo);
    fs::write(repo.join("a.txt"), "changed").unwrap();
    fs::write(repo.join("new.txt"), "new").unwrap();
    fs::create_dir(repo.join("dir")).unwrap();
    fs::write(repo.join("dir/deep.txt"), "deep").unwrap();
    let full = GitCli::new();
    let skip = full.without_untracked_scan();
    let (all, tracked) = (
        full.working_state(&repo).unwrap(),
        skip.working_state(&repo).unwrap(),
    );
    assert_eq!(all.changes.untracked, 2);
    assert_eq!(all.paths, ["a.txt", "dir/", "new.txt"]);
    assert_eq!(tracked.changes.untracked, 0);
    assert_eq!(tracked.changes.unstaged, 1);
    assert_eq!(tracked.paths, ["a.txt"]);
    assert_eq!(tracked.head_commit, all.head_commit);
    assert_eq!(skip.inspect_basic(&repo).unwrap().changes.untracked, 0);
    // The explicit listing still sees them, and the original is unchanged.
    let mut listed = skip.untracked_paths(&repo, 10).unwrap();
    listed.sort();
    assert_eq!(listed, ["dir/deep.txt", "new.txt"]);
    assert_eq!(full.working_state(&repo).unwrap(), all);
}

#[test]
fn a_shared_status_never_answers_a_look_with_the_other_scan_mode() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("r");
    repo_with_commit(&repo);
    fs::write(repo.join("new.txt"), "new").unwrap();
    let shared = GitCli::new().sharing_status();
    let skip = shared.without_untracked_scan();
    let untracked = |g: &GitCli| g.working_state(&repo).unwrap().changes.untracked;
    // Within the window, in either order, each mode gets its own answer.
    assert_eq!(untracked(&skip), 0);
    assert_eq!(untracked(&shared), 1);
    assert_eq!(untracked(&skip.clone()), 0);
    assert_eq!(untracked(&shared.clone()), 1);
}

#[test]
fn for_each_tracked_path_passes_the_paths_tracked_paths_returns() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("r");
    repo_with_commit(&repo);
    for p in [
        "src/a.ts",
        "src/a.ts.bak",
        "src.d/b.ts",
        "src/é.ts",
        "日本/語.ts",
        "sp ace/x y.ts",
    ] {
        let path = repo.join(p);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "x").unwrap();
    }
    git_in(&repo, &["add", "."]);
    git_in(&repo, &["commit", "-q", "-m", "more"]);
    git_in(
        &repo,
        &["update-index", "--assume-unchanged", "src/a.ts.bak"],
    );
    let g = GitCli::new();
    for flagged in [false, true] {
        let mut streamed = Vec::new();
        g.for_each_tracked_path(&repo, flagged, &mut |p| streamed.push(p.to_owned()))
            .unwrap();
        assert_eq!(streamed, g.tracked_paths(&repo, flagged).unwrap());
    }
    assert!(
        g.tracked_paths(&repo, false)
            .unwrap()
            .contains(&"日本/語.ts".to_owned())
    );
    assert_eq!(g.tracked_paths(&repo, true).unwrap(), ["src/a.ts.bak"]);
    // Git lists paths in byte order, which the append-only path set relies on
    // for speed (it re-sorts when this ever fails).
    let all = g.tracked_paths(&repo, false).unwrap();
    assert!(all.windows(2).all(|w| w[0] < w[1]));
}

/// 42P3: the freshness label from `working_state` equals the one from
/// `inspect`, in every working-tree state.
#[test]
fn freshness_labels_agree_between_inspect_and_working_state() {
    use barnhouse_domain::ports::GitInspector;
    use barnhouse_domain::{
        IndexFreshness, LiveGitState, SnapshotStatus, SnapshotSummary, classify_index_freshness,
    };

    fn head(repo: &Path) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap();
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }
    fn summary(commit: Option<String>, dirty: bool) -> SnapshotSummary {
        SnapshotSummary {
            id: barnhouse_shared::Uid::new(),
            repository_id: barnhouse_domain::repository::RepositoryId::new("r").unwrap(),
            commit_sha: commit,
            branch: None,
            dirty,
            status: SnapshotStatus::Complete,
            file_count: 0,
            symbol_count: 0,
            parser_version: "p1".into(),
            started_at: barnhouse_shared::Timestamp::now(),
            completed_at: None,
            error: None,
        }
    }
    // Old path: inspect -> classify. New path: working_state -> classify.
    fn check(cli: &GitCli, repo: &Path, label: &str) -> IndexFreshness {
        let snap = cli.inspect(repo).unwrap();
        let ws = cli.working_state(repo).unwrap();
        assert_eq!(snap.head_commit, ws.head_commit, "{label}: head");
        assert_eq!(snap.changes, ws.changes, "{label}: changes");
        let mut seen = Vec::new();
        let heads = [
            snap.head_commit.clone(),
            Some("0000000000000000000000000000000000000000".to_owned()),
            None,
        ];
        for indexed in heads {
            for dirty in [false, true] {
                for parser in ["p1", "p0"] {
                    let c = summary(indexed.clone(), dirty);
                    let old = classify_index_freshness(Some(&c), Some((&snap).into()), parser);
                    let new =
                        classify_index_freshness(Some(&c), Some(LiveGitState::from(&ws)), parser);
                    assert_eq!(old, new, "{label}: {indexed:?} {dirty} {parser}");
                    seen.push(old.0);
                }
            }
        }
        assert_eq!(
            classify_index_freshness(None, Some((&snap).into()), "p1"),
            classify_index_freshness(None, Some((&ws).into()), "p1")
        );
        seen[0]
    }

    let tmp = tempfile::tempdir().unwrap();
    let cli = GitCli::new();
    let quiet = cli.without_untracked_scan();

    // unborn branch
    let unborn = tmp.path().join("unborn");
    fs::create_dir_all(&unborn).unwrap();
    git(&unborn, &["init", "-q"]);
    assert_eq!(cli.inspect(&unborn).unwrap().head_commit, None);
    check(&cli, &unborn, "unborn");

    let repo = tmp.path().join("repo");
    repo_with_commit(&repo);
    assert_eq!(check(&cli, &repo, "clean"), IndexFreshness::Fresh);

    fs::write(repo.join("u.txt"), "u").unwrap();
    assert_eq!(check(&cli, &repo, "untracked"), IndexFreshness::Dirty);
    // Without the untracked scan the untracked file is invisible, in both.
    assert_eq!(
        check(&quiet, &repo, "untracked, no scan"),
        IndexFreshness::Fresh
    );
    fs::remove_file(repo.join("u.txt")).unwrap();

    fs::write(repo.join("a.txt"), "changed").unwrap();
    assert_eq!(check(&cli, &repo, "modified"), IndexFreshness::Dirty);
    git(&repo, &["add", "a.txt"]);
    assert_eq!(check(&cli, &repo, "staged"), IndexFreshness::Dirty);
    git(&repo, &["commit", "-q", "-m", "two"]);

    // HEAD moved since indexing: the indexed commit is the old one.
    let first = head(&repo);
    fs::write(repo.join("b.txt"), "b").unwrap();
    git(&repo, &["add", "b.txt"]);
    git(&repo, &["commit", "-q", "-m", "three"]);
    let snap = cli.inspect(&repo).unwrap();
    let ws = cli.working_state(&repo).unwrap();
    let c = summary(Some(first), false);
    let old = classify_index_freshness(Some(&c), Some((&snap).into()), "p1");
    assert_eq!(
        old,
        classify_index_freshness(Some(&c), Some((&ws).into()), "p1")
    );
    assert_eq!(old.0, IndexFreshness::Stale);

    // detached HEAD
    git(&repo, &["checkout", "-q", "--detach", "HEAD~1"]);
    assert!(cli.inspect(&repo).unwrap().detached);
    check(&cli, &repo, "detached");
    check(&quiet, &repo, "detached, no scan");
}

/// The pre-42Q4 `GitCli::run`, inlined: own drain threads, unbounded
/// `read_to_end`, `wait_timeout` and a 5 s bounded reap after a kill.
mod differential_run {
    #![allow(clippy::unwrap_used)]

    use std::io::Read;
    use std::process::Stdio;

    use wait_timeout::ChildExt as _;

    use super::*;

    fn old_run<I, S>(git: &GitCli, cwd: Option<&Path>, args: I) -> Result<Output, GitError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let args: Vec<_> = args.into_iter().map(|a| a.as_ref().to_owned()).collect();
        let display_cmd = format!(
            "git {}",
            args.iter()
                .map(|a| a.to_string_lossy())
                .collect::<Vec<_>>()
                .join(" ")
        );
        let mut cmd = Command::new(&git.program);
        cmd.args(["-c", "core.fsmonitor=false", "-c", "core.quotePath=false"]);
        if let Some(dir) = cwd {
            cmd.arg("-C").arg(dir);
        }
        for var in REDIRECTING_ENV {
            cmd.env_remove(var);
        }
        cmd.args(&args)
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            // In a partial clone, an object missing locally would otherwise
            // be fetched from the promisor remote: no network from Barnhouse's
            // reads (see git(1); checked on Git 2.56, older Git ignores it).
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        tracing::debug!(command = %display_cmd, "running git");
        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                GitError::NotInstalled
            } else {
                GitError::Failed {
                    command: display_cmd.clone(),
                    message: e.to_string(),
                }
            }
        })?;

        // Drain pipes on threads so large outputs cannot deadlock the child.
        let mut out_pipe = child.stdout.take();
        let mut err_pipe = child.stderr.take();
        let out_thread = std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(p) = out_pipe.as_mut() {
                let _ = p.read_to_end(&mut buf);
            }
            buf
        });
        let err_thread = std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(p) = err_pipe.as_mut() {
                let _ = p.read_to_end(&mut buf);
            }
            buf
        });

        let status = match child.wait_timeout(git.timeout) {
            Ok(Some(status)) => status,
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait_timeout(Duration::from_secs(5));
                return Err(GitError::Timeout {
                    command: display_cmd,
                    millis: u64::try_from(git.timeout.as_millis()).unwrap_or(u64::MAX),
                });
            }
            Err(e) => {
                return Err(GitError::Failed {
                    command: display_cmd,
                    message: e.to_string(),
                });
            }
        };
        let stdout = out_thread.join().unwrap_or_default();
        let stderr = String::from_utf8_lossy(&err_thread.join().unwrap_or_default())
            .trim()
            .to_owned();
        Ok(Output {
            code: status.code(),
            stdout,
            stderr,
        })
    }

    fn show(r: Result<Output, GitError>) -> String {
        match r {
            Ok(o) => format!(
                "code={:?} out={:?} err={:?}",
                o.code,
                String::from_utf8_lossy(&o.stdout),
                o.stderr
            ),
            Err(e) => format!("{e:?}"),
        }
    }

    #[test]
    fn run_matches_the_old_body() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("r");
        repo_with_commit(&repo);
        // Multibyte paths and a large output (over a pipe buffer).
        fs::write(repo.join("é日本.txt"), "x".repeat(300_000)).unwrap();
        git(&repo, &["add", "."]);
        let git_cli = GitCli::new();
        let cases: Vec<(Option<&Path>, Vec<&str>)> = vec![
            (Some(&repo), vec!["rev-parse", "--show-toplevel"]),
            (Some(&repo), vec!["status", "--porcelain=v2", "-z"]),
            (Some(&repo), vec!["diff", "--cached", "--no-color"]),
            (Some(&repo), vec!["log", "--format=%s", "-n", "1"]),
            (Some(&repo), vec!["rev-parse", "--verify", "no-such-rev"]),
            (Some(&repo), vec!["not-a-git-command"]),
            (None, vec!["--version"]),
            (Some(dir.path()), vec!["rev-parse", "--show-toplevel"]),
            (Some(&repo), vec![]),
        ];
        for (cwd, args) in cases {
            let new = git_cli.run(cwd, args.clone());
            let old = old_run(&git_cli, cwd, args.clone());
            assert_eq!(show(new), show(old), "{args:?}");
        }
        // Missing program.
        let missing = GitCli::with_program("/nonexistent/git");
        assert_eq!(
            show(missing.run(None, ["--version"])),
            show(old_run(&missing, None, ["--version"]))
        );
        // Timeout: a git that never finishes (stubbed with a shell script).
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let slow = dir.path().join("slow-git");
            fs::write(&slow, "#!/bin/sh\nexec sleep 30\n").unwrap();
            fs::set_permissions(&slow, fs::Permissions::from_mode(0o755)).unwrap();
            for _ in 0..200 {
                match Command::new(&slow).arg("x").spawn() {
                    Err(e) if e.raw_os_error() == Some(26) => {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    Ok(mut c) => {
                        let _ = c.kill();
                        let _ = c.wait();
                        break;
                    }
                    Err(_) => break,
                }
            }
            let slow_git = GitCli::with_program(&slow).with_timeout(Duration::from_millis(300));
            assert_eq!(
                show(slow_git.run(None, ["status"])),
                show(old_run(&slow_git, None, ["status"]))
            );
        }
    }
}
