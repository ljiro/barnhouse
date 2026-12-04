//! `recent_commits`: parser unit tests and runs against the real `git`
//! executable, isolated from the user's global/system Git configuration.

use std::fs;
use std::path::Path;
use std::process::Command;

use barnhouse_domain::ports::COMMIT_PATHS_MAX;

use super::log::{is_secret_file, is_valid_relative_path, parse_log};
use super::*;

const SHA_A: &str = "1111111111111111111111111111111111111111";
const SHA_B: &str = "2222222222222222222222222222222222222222";

fn record(sha: &str, date: &str, subject: &str, body: &str, paths: &[&str]) -> Vec<u8> {
    let mut out = format!("\x1e{sha}\0{date}\0{subject}\0{body}\0\0").into_bytes();
    for (i, p) in paths.iter().enumerate() {
        if i == 0 {
            out.push(b'\n');
        }
        out.extend_from_slice(p.as_bytes());
        out.push(0);
    }
    out
}

#[test]
fn parses_messages_and_unusual_paths() {
    let mut out = record(
        SHA_A,
        "1700000001",
        "fix:\ttabs and unicode é ✓",
        "line one\nline two\n\nparagraph\n",
        &[
            "dir/with space.rs",
            "odd\nname.rs",
            "-dash.rs",
            "src/lib.rs",
        ],
    );
    out.extend(record(SHA_B, "1700000000", "empty commit", "", &[]));
    let commits = parse_log(&out).unwrap();
    assert_eq!(commits.len(), 2);
    let a = &commits[0];
    assert_eq!(a.sha, SHA_A);
    assert_eq!(a.committed_at, 1_700_000_001);
    assert_eq!(a.subject, "fix:\ttabs and unicode é ✓");
    assert_eq!(a.body, "line one\nline two\n\nparagraph");
    assert_eq!(
        a.paths,
        [
            "dir/with space.rs",
            "odd\nname.rs",
            "-dash.rs",
            "src/lib.rs"
        ]
    );
    let b = &commits[1];
    assert_eq!(
        (b.sha.as_str(), b.subject.as_str()),
        (SHA_B, "empty commit")
    );
    assert!(b.body.is_empty() && b.paths.is_empty());
}

#[test]
fn last_commit_without_paths_or_terminator_parses() {
    let out = format!("\x1e{SHA_A}\x001\0s\0b\0");
    let commits = parse_log(out.as_bytes()).unwrap();
    assert_eq!(commits[0].body, "b");
    assert!(commits[0].paths.is_empty());
    assert!(parse_log(b"").unwrap().is_empty());
}

#[test]
fn body_may_contain_the_record_marker() {
    let mut out = record(SHA_A, "1", "s", &format!("\x1e{SHA_B}"), &["a.rs"]);
    out.extend(record(SHA_B, "0", "t", "", &["b.rs"]));
    let commits = parse_log(&out).unwrap();
    assert_eq!(commits.len(), 2);
    assert_eq!(commits[0].body, format!("\x1e{SHA_B}"));
    assert_eq!(commits[0].paths, ["a.rs"]);
}

#[test]
fn drops_invalid_and_secret_paths() {
    let out = record(
        SHA_A,
        "1",
        "s",
        "",
        &[
            "ok.rs",
            ".env",
            "config/prod.pem",
            ".env.example",
            "a//b",
            "a/../b",
        ],
    );
    let commits = parse_log(&out).unwrap();
    assert_eq!(commits[0].paths, ["ok.rs", ".env.example"]);
}

#[test]
fn large_commits_keep_message_but_no_paths() {
    let many: Vec<String> = (0..=COMMIT_PATHS_MAX).map(|i| format!("f{i}.rs")).collect();
    let refs: Vec<&str> = many.iter().map(String::as_str).collect();
    let out = record(SHA_A, "1", "vendor", "big", &refs);
    let c = &parse_log(&out).unwrap()[0];
    assert_eq!((c.subject.as_str(), c.body.as_str()), ("vendor", "big"));
    assert!(c.paths.is_empty());

    let out = record(SHA_A, "1", "s", "", &refs[..COMMIT_PATHS_MAX]);
    assert_eq!(parse_log(&out).unwrap()[0].paths.len(), COMMIT_PATHS_MAX);
}

#[test]
fn accepts_sha256_and_rejects_bad_ids() {
    let sha256 = "a".repeat(64);
    assert_eq!(
        parse_log(&record(&sha256, "1", "s", "", &[])).unwrap()[0].sha,
        sha256
    );
    for bad in [
        "ABCDEF1111111111111111111111111111111111",
        "111111",
        "g111111111111111111111111111111111111111",
    ] {
        assert!(matches!(
            parse_log(&record(bad, "1", "s", "", &[])),
            Err(GitError::InvalidOutput(_))
        ));
    }
    assert!(parse_log(format!("\x1e{SHA_A}\0x\0s\0b\0").as_bytes()).is_err());
    assert!(parse_log(b"no header\0").is_err());
}

#[test]
fn copied_rules_match_the_indexer() {
    for p in [
        "a.rs", "", "/abs", "a\\b", "a//b", "./a", "a/..", "-x", "a b/c", ".env",
    ] {
        assert_eq!(
            is_valid_relative_path(p),
            barnhouse_indexer::is_valid_relative_path(p),
            "{p:?}"
        );
    }
    for n in [
        ".env",
        ".ENV",
        ".env.local",
        ".env.example",
        "id_rsa",
        "credentials.json",
        "secrets.yaml",
        "server.KEY",
        "x.tfvars",
        "main.rs",
        "README.md",
        "key.rs",
    ] {
        assert_eq!(
            is_secret_file(n),
            barnhouse_indexer::is_secret_file(n),
            "{n:?}"
        );
    }
}

// ---- real Git ----

fn git_cmd(dir: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    cmd
}

fn git(dir: &Path, args: &[&str]) {
    let status = git_cmd(dir, args).status().unwrap();
    assert!(status.success(), "git {args:?} failed");
}

fn git_out(dir: &Path, args: &[&str]) -> String {
    let out = git_cmd(dir, args).output().unwrap();
    assert!(out.status.success(), "git {args:?} failed");
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// Commit `file` with committer/author date `secs`.
fn commit(dir: &Path, file: &str, msg: &str, secs: u64) {
    fs::write(dir.join(file), msg).unwrap();
    git(dir, &["add", "--", file]);
    let date = format!("{secs} +0000");
    let status = git_cmd(dir, &["commit", "-q", "-m", msg])
        .env("GIT_COMMITTER_DATE", &date)
        .env("GIT_AUTHOR_DATE", &date)
        .status()
        .unwrap();
    assert!(status.success());
}

fn init(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q"]);
}

/// A request at `repo`'s HEAD (all zeros when it has no commit).
fn req(repo: &Path, limit: u32) -> CommitLogRequest {
    let head = git_cmd(repo, &["rev-parse", "--verify", "--quiet", "HEAD"])
        .output()
        .unwrap();
    let revision = match String::from_utf8(head.stdout).unwrap().trim() {
        "" => "0".repeat(40),
        sha => sha.to_owned(),
    };
    CommitLogRequest {
        revision,
        limit,
        timeout: Some(Duration::from_secs(20)),
    }
}

#[test]
fn respects_limit_newest_first() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("r");
    init(&repo);
    for i in 0..5u64 {
        commit(
            &repo,
            &format!("f{i}.txt"),
            &format!("c{i}"),
            1_700_000_000 + i,
        );
    }
    let commits = GitCli::new().recent_commits(&repo, &req(&repo, 3)).unwrap();
    let subjects: Vec<_> = commits.iter().map(|c| c.subject.as_str()).collect();
    assert_eq!(subjects, ["c4", "c3", "c2"]);
    assert_eq!(commits[0].committed_at, 1_700_000_004);
    assert_eq!(commits[0].paths, ["f4.txt"]);
    assert_eq!(commits[0].sha, git_out(&repo, &["rev-parse", "HEAD"]));
    assert!(
        GitCli::new()
            .recent_commits(&repo, &req(&repo, 0))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn reads_only_head_ancestry_without_merges() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("r");
    init(&repo);
    commit(&repo, "base.txt", "base", 1_700_000_000);
    git(&repo, &["checkout", "-q", "-b", "side"]);
    commit(&repo, "side.txt", "side work", 1_700_000_001);
    git(&repo, &["checkout", "-q", "-b", "other", "main"]);
    commit(&repo, "other.txt", "other branch", 1_700_000_002);
    git(&repo, &["checkout", "-q", "main"]);
    commit(&repo, "main.txt", "main work", 1_700_000_003);
    git(
        &repo,
        &["merge", "-q", "--no-ff", "-m", "merge side", "side"],
    );

    let commits = GitCli::new()
        .recent_commits(&repo, &req(&repo, 50))
        .unwrap();
    let subjects: Vec<_> = commits.iter().map(|c| c.subject.as_str()).collect();
    assert!(subjects.contains(&"side work"));
    assert!(!subjects.contains(&"other branch"), "{subjects:?}");
    assert!(!subjects.contains(&"merge side"), "{subjects:?}");
    assert_eq!(subjects.len(), 3, "{subjects:?}");
}

#[test]
fn reads_from_the_requested_revision_not_head() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("r");
    init(&repo);
    commit(&repo, "a.txt", "commit A", 1_700_000_000);
    let a = git_out(&repo, &["rev-parse", "HEAD"]);
    commit(&repo, "b.txt", "commit B", 1_700_000_001);
    let at_a = CommitLogRequest {
        revision: a.clone(),
        ..req(&repo, 10)
    };
    let commits = GitCli::new().recent_commits(&repo, &at_a).unwrap();
    let shas: Vec<_> = commits.iter().map(|c| c.sha.as_str()).collect();
    assert_eq!(shas, [a.as_str()], "HEAD is B, but only A's ancestry");
    // Upper-case ids are accepted too.
    let upper = CommitLogRequest {
        revision: a.to_ascii_uppercase(),
        ..req(&repo, 10)
    };
    assert_eq!(
        GitCli::new().recent_commits(&repo, &upper).unwrap().len(),
        1
    );
}

#[test]
fn rejects_revisions_that_are_not_full_commit_ids() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("r");
    init(&repo);
    commit(&repo, "a.txt", "commit A", 1_700_000_000);
    let head = git_out(&repo, &["rev-parse", "HEAD"]);
    for revision in [
        "HEAD".to_owned(),
        "main".to_owned(),
        "--all".to_owned(),
        head[..12].to_owned(),
        format!("{head}0"),
        "g".repeat(40),
        String::new(),
    ] {
        let r = CommitLogRequest {
            revision: revision.clone(),
            ..req(&repo, 10)
        };
        let err = GitCli::new().recent_commits(&repo, &r).unwrap_err();
        assert!(
            err.to_string().contains("not a full commit id"),
            "{revision:?}: {err}"
        );
    }
}

#[test]
fn log_output_is_utf8_whatever_the_repository_configures() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("r");
    init(&repo);
    commit(&repo, "a.txt", "Fix naïve façade wörk", 1_700_000_000);
    git(&repo, &["config", "i18n.logOutputEncoding", "UTF-16"]);
    let commits = GitCli::new()
        .recent_commits(&repo, &req(&repo, 10))
        .unwrap();
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].subject, "Fix naïve façade wörk");
    assert_eq!(commits[0].paths, ["a.txt"]);
}

#[test]
fn empty_repository_has_no_commits() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("r");
    init(&repo);
    assert!(
        GitCli::new()
            .recent_commits(&repo, &req(&repo, 10))
            .unwrap()
            .is_empty()
    );
}

#[cfg(unix)]
#[test]
fn signature_verification_program_never_runs() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("r");
    init(&repo);
    commit(&repo, "a.txt", "base", 1_700_000_000);
    // A commit carrying a (bogus) signature, so verification would need gpg.
    let tree = git_out(&repo, &["rev-parse", "HEAD^{tree}"]);
    let parent = git_out(&repo, &["rev-parse", "HEAD"]);
    let raw = format!(
        "tree {tree}\nparent {parent}\n\
         author T <t@example.invalid> 1700000001 +0000\n\
         committer T <t@example.invalid> 1700000001 +0000\n\
         gpgsig -----BEGIN PGP SIGNATURE-----\n \n iQEzBAABCAAdFiEE\n -----END PGP SIGNATURE-----\n\
         \nsigned commit\n"
    );
    let raw_file = tmp.path().join("commit.raw");
    fs::write(&raw_file, raw).unwrap();
    let signed = git_out(
        &repo,
        &[
            "hash-object",
            "-t",
            "commit",
            "-w",
            raw_file.to_str().unwrap(),
        ],
    );
    git(&repo, &["update-ref", "HEAD", &signed]);

    let marker = tmp.path().join("pwned");
    let script = tmp.path().join("gpg.sh");
    fs::write(
        &script,
        format!("#!/bin/sh\ntouch '{}'\nexit 1\n", marker.display()),
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
    git(&repo, &["config", "log.showSignature", "true"]);
    git(&repo, &["config", "gpg.program", script.to_str().unwrap()]);

    let commits = GitCli::new()
        .recent_commits(&repo, &req(&repo, 10))
        .unwrap();
    assert_eq!(commits[0].subject, "signed commit");
    assert_eq!(commits.len(), 2);
    assert!(
        !marker.exists(),
        "repository-chosen gpg.program must not run"
    );

    // Control: the setup does run the program for a plain `git log`.
    git_cmd(&repo, &["log", "-1"]).output().unwrap();
    assert!(
        marker.exists(),
        "control: plain `git log` verifies signatures"
    );
}
