use std::fs;
use std::path::Path;
use std::process::Command;

use barnhouse_database::SqliteStoreProvider;
use barnhouse_repositories::GitCli;

use super::*;
use crate::workspace::{InitializeWorkspace, LocalWorkspaceService, WorkspaceService};
use crate::{ErrorKind, doctor};

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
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

fn make_repo(dir: &Path) {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q"]);
    fs::write(dir.join("README.md"), "hi").unwrap();
    git(dir, &["add", "."]);
    git(dir, &["commit", "-q", "-m", "init"]);
}

struct Fixture {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    outside: PathBuf,
    layout: WorkspaceLayout,
}

fn fixture() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap().join("ws");
    let outside = fs::canonicalize(tmp.path()).unwrap().join("outside");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(&outside).unwrap();
    LocalWorkspaceService::new(SqliteStoreProvider)
        .initialize(InitializeWorkspace {
            root: root.clone(),
            id: Some("ws".into()),
            name: None,
        })
        .unwrap();
    let layout = WorkspaceLayout::open_existing(&root).unwrap();
    Fixture {
        _tmp: tmp,
        root,
        outside,
        layout,
    }
}

fn svc() -> LocalRepositoryService<SqliteStoreProvider, GitCli> {
    LocalRepositoryService::new(SqliteStoreProvider, GitCli::new())
}

fn add(f: &Fixture, path: &Path, id: Option<&str>) -> AppResult<RegisteredRepository> {
    svc().register(
        &f.layout,
        RegisterRepository {
            path: path.to_owned(),
            id: id.map(str::to_owned),
            role: Some("api-service".into()),
            languages: vec!["typescript".into()],
        },
    )
}

fn store(f: &Fixture) -> barnhouse_database::SqliteStore {
    let cfg = config::load(&f.layout.config_path()).unwrap();
    barnhouse_database::SqliteStore::open(&f.layout.database_path(&cfg), OpenMode::ReadOnly)
        .unwrap()
}

#[test]
fn registers_repository_inside_workspace_with_relative_path() {
    let f = fixture();
    make_repo(&f.root.join("backend"));
    let out = add(&f, &f.root.join("backend"), None).unwrap();
    let repo = &out.repository;
    assert_eq!(repo.id, "backend");
    assert_eq!(repo.config_path, "./backend");
    assert_eq!(repo.status, RepositoryStatus::Active);
    let git = repo.git.as_ref().unwrap();
    assert_eq!(git.branch.as_deref(), Some("main"));
    assert!(out.warnings.is_empty());

    let cfg = config::load(&f.layout.config_path()).unwrap();
    assert_eq!(cfg.repositories.len(), 1);
    assert_eq!(cfg.repositories[0].role.as_deref(), Some("api-service"));

    let rec = store(&f)
        .get_repository(&RepositoryId::new("backend").unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(rec.status, RepositoryStatus::Active);
    assert_eq!(rec.head_commit, git.head_commit);
}

#[test]
fn registers_external_repository_with_absolute_path() {
    let f = fixture();
    let ext = f.outside.join("shared-library");
    make_repo(&ext);
    let out = add(&f, &ext, None).unwrap();
    assert_eq!(out.repository.config_path, ext.to_str().unwrap());
    assert_eq!(
        svc().list(&f.layout).unwrap()[0].status,
        RepositoryStatus::Active
    );
}

#[test]
fn subdirectory_registers_repository_root_with_warning() {
    let f = fixture();
    make_repo(&f.root.join("frontend"));
    fs::create_dir_all(f.root.join("frontend/src")).unwrap();
    let out = add(&f, &f.root.join("frontend/src"), None).unwrap();
    assert_eq!(out.repository.id, "frontend");
    assert_eq!(out.warnings.len(), 1);
}

#[test]
fn rejects_non_git_and_missing_paths() {
    let f = fixture();
    fs::create_dir_all(f.root.join("plain")).unwrap();
    assert_eq!(
        add(&f, &f.root.join("plain"), None).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    assert_eq!(
        add(&f, &f.root.join("nope"), None).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    assert!(
        config::load(&f.layout.config_path())
            .unwrap()
            .repositories
            .is_empty()
    );
}

#[test]
fn rejects_duplicates_and_overlaps() {
    let f = fixture();
    make_repo(&f.root.join("a"));
    make_repo(&f.root.join("a/vendored"));
    make_repo(&f.root.join("b"));
    add(&f, &f.root.join("a"), None).unwrap();

    let dup_id = add(&f, &f.root.join("b"), Some("a")).unwrap_err();
    assert_eq!(dup_id.kind(), ErrorKind::AlreadyExists);
    let dup_path = add(&f, &f.root.join("a"), Some("other")).unwrap_err();
    assert_eq!(dup_path.kind(), ErrorKind::AlreadyExists);
    let nested = add(&f, &f.root.join("a/vendored"), None).unwrap_err();
    assert!(nested.to_string().contains("nested inside"), "{nested}");
    assert_eq!(
        config::load(&f.layout.config_path())
            .unwrap()
            .repositories
            .len(),
        1
    );
}

#[test]
fn rejects_repository_containing_workspace() {
    let tmp = tempfile::tempdir().unwrap();
    let outer = fs::canonicalize(tmp.path()).unwrap();
    make_repo(&outer);
    let root = outer.join("ws");
    fs::create_dir(&root).unwrap();
    LocalWorkspaceService::new(SqliteStoreProvider)
        .initialize(InitializeWorkspace {
            root: root.clone(),
            id: Some("ws".into()),
            name: None,
        })
        .unwrap();
    let layout = WorkspaceLayout::open_existing(&root).unwrap();
    let err = svc()
        .register(
            &layout,
            RegisterRepository {
                path: outer.clone(),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidInput);
    assert!(
        err.to_string().contains("contains the workspace root"),
        "{err}"
    );
}

#[test]
fn registration_preserves_config_comments_and_user_changes() {
    let f = fixture();
    let path = f.layout.config_path();
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, format!("# keep me\n{text}")).unwrap();
    make_repo(&f.root.join("r"));
    fs::write(f.root.join("r/README.md"), "uncommitted edit").unwrap();
    fs::write(f.root.join("r/untracked.txt"), "u").unwrap();

    add(&f, &f.root.join("r"), None).unwrap();
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .starts_with("# keep me\n")
    );
    assert_eq!(
        fs::read_to_string(f.root.join("r/README.md")).unwrap(),
        "uncommitted edit"
    );
    assert!(f.root.join("r/untracked.txt").exists());
    let view = svc().status(&f.layout, "r").unwrap();
    let changes = view.git.unwrap().changes;
    assert_eq!((changes.unstaged, changes.untracked), (1, 1));
}

#[test]
fn unregister_keeps_files_and_history() {
    let f = fixture();
    make_repo(&f.root.join("r"));
    add(&f, &f.root.join("r"), None).unwrap();
    let view = svc().unregister(&f.layout, "r").unwrap();
    assert_eq!(view.status, RepositoryStatus::Unregistered);
    assert!(f.root.join("r/README.md").exists());
    assert!(f.root.join("r/.git").exists());
    assert!(
        config::load(&f.layout.config_path())
            .unwrap()
            .repositories
            .is_empty()
    );
    let rec = store(&f)
        .get_repository(&RepositoryId::new("r").unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(rec.status, RepositoryStatus::Unregistered);

    assert_eq!(
        svc().unregister(&f.layout, "r").unwrap_err().kind(),
        ErrorKind::NotFound
    );
    // Re-registering the same id reactivates the record.
    add(&f, &f.root.join("r"), None).unwrap();
    let rec = store(&f)
        .get_repository(&RepositoryId::new("r").unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(rec.status, RepositoryStatus::Active);
}

#[test]
fn list_reports_missing_and_not_git_and_reconciles_manual_edits() {
    let f = fixture();
    for name in ["a", "b", "c"] {
        make_repo(&f.root.join(name));
        add(&f, &f.root.join(name), None).unwrap();
    }
    fs::rename(f.root.join("a"), f.outside.join("a-moved")).unwrap();
    fs::remove_dir_all(f.root.join("b/.git")).unwrap();

    // Remove `c` by editing config.toml by hand.
    let path = f.layout.config_path();
    let text = fs::read_to_string(&path).unwrap();
    let (edited, _) = config::edit::remove_repository(&text, &path, "c")
        .unwrap()
        .unwrap();
    fs::write(&path, edited).unwrap();

    let list = svc().list(&f.layout).unwrap();
    let status: Vec<_> = list.iter().map(|v| (v.id.as_str(), v.status)).collect();
    assert_eq!(
        status,
        vec![
            ("a", RepositoryStatus::Missing),
            ("b", RepositoryStatus::NotGit)
        ]
    );
    assert!(list.iter().all(|v| v.problem.is_some()));
    let c = store(&f)
        .get_repository(&RepositoryId::new("c").unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(c.status, RepositoryStatus::Unregistered);
}

#[test]
fn status_of_unknown_repository_is_not_found() {
    let f = fixture();
    assert_eq!(
        svc().status(&f.layout, "ghost").unwrap_err().kind(),
        ErrorKind::NotFound
    );
}

#[test]
fn detects_branch_switch_on_refresh() {
    let f = fixture();
    make_repo(&f.root.join("r"));
    add(&f, &f.root.join("r"), None).unwrap();
    git(&f.root.join("r"), &["checkout", "-q", "-b", "feature"]);
    let view = svc().status(&f.layout, "r").unwrap();
    assert_eq!(view.git.unwrap().branch.as_deref(), Some("feature"));
    let rec = store(&f)
        .get_repository(&RepositoryId::new("r").unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(rec.current_branch.as_deref(), Some("feature"));
}

#[test]
fn registers_five_independent_repositories() {
    let f = fixture();
    for name in [
        "frontend",
        "backend",
        "auth-service",
        "database",
        "shared-library",
    ] {
        make_repo(&f.root.join(name));
        add(&f, &f.root.join(name), None).unwrap();
    }
    let list = svc().list(&f.layout).unwrap();
    assert_eq!(list.len(), 5);
    assert!(list.iter().all(|v| v.status == RepositoryStatus::Active));

    let report = doctor(
        &LocalWorkspaceService::new(SqliteStoreProvider),
        &svc(),
        &f.layout,
    );
    assert!(report.ok, "{report:#?}");
    // Nothing was indexed: that is the only warning.
    assert!(
        report
            .checks
            .iter()
            .all(|c| c.status == CheckStatus::Pass || c.id == "index.coverage"),
        "{report:#?}"
    );
    let coverage = report.checks.iter().find(|c| c.id == "index.coverage");
    assert!(
        coverage.is_some_and(|c| c.status == CheckStatus::Warn
            && c.detail.contains("never indexed: ")
            && c.detail.contains("frontend")),
        "{report:#?}"
    );
}

#[test]
fn doctor_flags_overlapping_config_entries() {
    let f = fixture();
    make_repo(&f.root.join("a"));
    add(&f, &f.root.join("a"), None).unwrap();
    let path = f.layout.config_path();
    let text = fs::read_to_string(&path).unwrap();
    let entry = RepositoryEntry {
        id: "a2".into(),
        path: f.root.join("a").display().to_string(),
        role: None,
        languages: vec![],
    };
    let (edited, _) = config::edit::add_repository(&text, &path, &entry).unwrap();
    fs::write(&path, edited).unwrap();

    let report = doctor(
        &LocalWorkspaceService::new(SqliteStoreProvider),
        &svc(),
        &f.layout,
    );
    assert!(!report.ok);
    let overlap = report
        .checks
        .iter()
        .find(|c| c.id == "repositories.overlap")
        .unwrap();
    assert_eq!(overlap.status, CheckStatus::Fail);
    // `list` still works and explains the conflict instead of failing.
    let list = svc().list(&f.layout).unwrap();
    assert!(list.iter().any(|v| {
        v.problem
            .as_deref()
            .is_some_and(|p| p.contains("duplicate"))
    }));
}

#[test]
fn directory_count_counts_each_ancestor_once() {
    let paths: Vec<String> = ["a.txt", "src/a.rs", "src/b.rs", "src/x/y/z.rs", "docs/m.md"]
        .map(str::to_owned)
        .to_vec();
    // src, src/x, src/x/y, docs.
    assert_eq!(directory_count(&paths), 4);
    assert_eq!(directory_count(&[]), 0);
}

/// A repository with `dirs` directories of one file each.
fn make_repo_with_directories(dir: &Path, dirs: usize) {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q"]);
    for i in 0..dirs {
        let d = dir.join(format!("d{i}"));
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("f.txt"), "x").unwrap();
    }
    git(dir, &["add", "."]);
    git(dir, &["commit", "-q", "-m", "init"]);
}

fn untracked_cache_hint(f: &Fixture, min_directories: usize) -> Check {
    let cfg = config::load(&f.layout.config_path()).unwrap();
    let resolved: Vec<_> = cfg
        .repositories
        .iter()
        .map(|e| (e, resolve_entry_path(&f.layout, e)))
        .collect();
    svc().untracked_cache_check(&resolved, min_directories)
}

#[test]
fn doctor_hints_at_the_untracked_cache_for_many_directories_and_never_changes_git() {
    let f = fixture();
    let repo = f.root.join("wide");
    make_repo_with_directories(&repo, 6);
    add(&f, &repo, None).unwrap();
    let git_dir = repo.join(".git");
    let config_before = fs::read(git_dir.join("config")).unwrap();
    let index_before = fs::read(git_dir.join("index")).unwrap();

    // Off by default, and above the threshold: a warning with the commands.
    let hint = untracked_cache_hint(&f, 5);
    assert_eq!(hint.id, "git.untracked_cache");
    assert_eq!(hint.status, CheckStatus::Warn, "{hint:#?}");
    for text in [
        "`wide`",
        "6 directories",
        "git config core.untrackedCache true",
        "git update-index --untracked-cache",
        "one `git status`",
    ] {
        assert!(hint.detail.contains(text), "{text}: {}", hint.detail);
    }
    // Below the threshold: nothing to say.
    assert_eq!(untracked_cache_hint(&f, 7).status, CheckStatus::Pass);

    // The hint is not a failure.
    let report = doctor(
        &LocalWorkspaceService::new(SqliteStoreProvider),
        &svc(),
        &f.layout,
    );
    assert!(report.ok, "{report:#?}");

    // Read-only: neither the config nor the index was touched.
    assert_eq!(fs::read(git_dir.join("config")).unwrap(), config_before);
    assert_eq!(fs::read(git_dir.join("index")).unwrap(), index_before);
}

#[test]
fn the_untracked_cache_hint_goes_away_once_the_user_enables_it() {
    let f = fixture();
    let repo = f.root.join("wide");
    make_repo_with_directories(&repo, 6);
    add(&f, &repo, None).unwrap();
    assert_eq!(untracked_cache_hint(&f, 5).status, CheckStatus::Warn);

    // Explicitly off stays a hint.
    git(&repo, &["config", "core.untrackedCache", "false"]);
    assert_eq!(untracked_cache_hint(&f, 5).status, CheckStatus::Warn);

    // On in the config.
    git(&repo, &["config", "core.untrackedCache", "true"]);
    assert_eq!(untracked_cache_hint(&f, 5).status, CheckStatus::Pass);

    // On only in the index (`git update-index --untracked-cache`, config unset).
    git(&repo, &["config", "--unset", "core.untrackedCache"]);
    assert_eq!(untracked_cache_hint(&f, 5).status, CheckStatus::Warn);
    git(&repo, &["update-index", "--force-untracked-cache"]);
    assert_eq!(untracked_cache_hint(&f, 5).status, CheckStatus::Pass);
}

// 42U3: the Git version warning.

#[test]
fn parses_git_versions_from_every_platform() {
    for (text, expected) in [
        ("git version 2.39.5 (Apple Git-154)", Some((2, 39))),
        ("git version 2.45.1", Some((2, 45))),
        ("git version 2.43.0", Some((2, 43))),
        ("git version 2.45.0.windows.1", Some((2, 45))),
        ("git version 2.9.5", Some((2, 9))),
        ("git version 10.1.0", Some((10, 1))),
        ("git version 2.47.0.vfs.0.1\n", Some((2, 47))),
        ("git version", None),
        ("not git", None),
        ("git version x.y", None),
    ] {
        assert_eq!(parse_git_version(text), expected, "{text:?}");
    }
}

#[test]
fn old_git_warns_and_never_fails() {
    use crate::workspace::CheckStatus::{Pass, Warn};
    let old = git_version_check("git version 2.39.5 (Apple Git-154)");
    assert_eq!(old.id, "git.available");
    assert_eq!(old.status, Warn);
    assert!(old.detail.contains("2.39.5"), "{}", old.detail);
    assert!(old.detail.contains("GIT_NO_LAZY_FETCH"), "{}", old.detail);
    assert!(old.detail.contains("works"), "{}", old.detail);

    let edge = git_version_check("git version 2.44.9");
    assert_eq!(edge.status, Warn);
    for ok in [
        "git version 2.45.0",
        "git version 2.45.0.windows.1",
        "git version 2.50.1 (Apple Git-155)",
        "git version 3.0.0",
    ] {
        let c = git_version_check(ok);
        assert_eq!(c.status, Pass, "{ok}");
        assert_eq!(c.detail, ok);
    }
    // An unparsable string is not a reason to warn.
    assert_eq!(git_version_check("git version weird").status, Pass);
    // Output is one line.
    assert!(
        !git_version_check("git version 2.1\nsecond\x1b[31m")
            .detail
            .contains('\n')
    );
}
