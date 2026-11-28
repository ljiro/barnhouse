use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use barnhouse_database::{SqliteStore, SqliteStoreProvider};
use barnhouse_domain::ports::{IndexStore, OpenMode};
use barnhouse_domain::{RepositoryId, SymbolKind};
use barnhouse_repositories::GitCli;
use barnhouse_shared::CancelToken;
use barnhouse_workspace::WorkspaceLayout;

use super::*;
use crate::ErrorKind;
use crate::repository::{RegisterRepository, RepositoryService};
use crate::workspace::{InitializeWorkspace, LocalWorkspaceService, WorkspaceService};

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

fn commit_all(dir: &Path, msg: &str) {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", msg]);
}

struct Fx {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    layout: WorkspaceLayout,
}

fn fixture(repos: &[&str]) -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap().join("ws");
    fs::create_dir_all(&root).unwrap();
    LocalWorkspaceService::new(SqliteStoreProvider)
        .initialize(InitializeWorkspace {
            root: root.clone(),
            id: Some("ws".into()),
            name: None,
        })
        .unwrap();
    let layout = WorkspaceLayout::open_existing(&root).unwrap();
    for name in repos {
        let dir = root.join(name);
        fs::create_dir_all(dir.join("src")).unwrap();
        git(&dir, &["init", "-q"]);
        fs::write(
            dir.join("src/index.ts"),
            format!(
                "export function {}Main() {{ return 1; }}\n",
                name.replace('-', "_")
            ),
        )
        .unwrap();
        fs::write(dir.join("README.md"), "# readme\n").unwrap();
        commit_all(&dir, "init");
        LocalRepositoryService::new(SqliteStoreProvider, GitCli::new())
            .register(
                &layout,
                RegisterRepository {
                    path: dir,
                    ..Default::default()
                },
            )
            .unwrap();
    }
    Fx {
        _tmp: tmp,
        root,
        layout,
    }
}

fn svc() -> LocalIndexService<SqliteStoreProvider, GitCli> {
    LocalIndexService::new(SqliteStoreProvider, GitCli::new())
}

fn run(f: &Fx, repos: &[&str]) -> IndexReport {
    svc()
        .index(
            &f.layout,
            &IndexRequest {
                repositories: repos.iter().map(|s| s.to_string()).collect(),
                full_rebuild: false,
            },
            &CancelToken::new(),
            &|_, _| {},
        )
        .unwrap()
}

fn store(f: &Fx) -> SqliteStore {
    SqliteStore::open(
        &f.layout.state_dir().join("state/barnhouse.db"),
        OpenMode::ReadOnly,
    )
    .unwrap()
}

fn status(f: &Fx, id: &str) -> RepositoryIndexStatus {
    svc().status(&f.layout, &[id.to_owned()]).unwrap().remove(0)
}

#[test]
fn indexes_all_repositories_and_reports_fresh() {
    let f = fixture(&["frontend", "backend"]);
    assert_eq!(
        status(&f, "backend").freshness.state,
        FreshnessState::NeverIndexed
    );

    let report = run(&f, &[]);
    assert!(!report.cancelled);
    assert_eq!(report.results.len(), 2);
    for r in &report.results {
        assert_eq!(r.outcome, IndexOutcome::Completed, "{r:?}");
        let s = r.snapshot.as_ref().unwrap();
        assert_eq!(s.file_count, 2);
        assert_eq!(s.symbol_count, 1);
        assert_eq!(s.branch.as_deref(), Some("main"));
        assert!(!s.dirty);
    }

    let st = status(&f, "backend");
    assert_eq!(
        st.freshness.state,
        FreshnessState::Fresh,
        "{:?}",
        st.freshness
    );
    assert_eq!(st.freshness.head_commit, st.freshness.indexed_commit);
    assert!(st.coverage.iter().any(|c| c.symbols == 1));

    let snap = st.current.unwrap();
    let file = store(&f)
        .snapshot_file(&snap.id, "src/index.ts")
        .unwrap()
        .unwrap();
    assert_eq!(file.extraction.symbols[0].name, "backendMain");
    assert_eq!(file.extraction.symbols[0].kind, SymbolKind::Function);

    let rec = store(&f)
        .current_snapshot(&RepositoryId::new("backend").unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(rec.id, snap.id);
}

#[test]
fn second_run_is_incremental() {
    let f = fixture(&["r"]);
    run(&f, &[]);
    let second = run(&f, &[]);
    let c = second.results[0].counters;
    assert_eq!((c.parsed, c.reused), (0, 2));
}

#[test]
fn freshness_tracks_commits_and_dirty_trees() {
    let f = fixture(&["r"]);
    run(&f, &[]);
    let repo = f.root.join("r");

    fs::write(repo.join("src/new.ts"), "export const x = 1;\n").unwrap();
    assert_eq!(status(&f, "r").freshness.state, FreshnessState::Dirty);

    commit_all(&repo, "add new");
    assert_eq!(status(&f, "r").freshness.state, FreshnessState::Stale);

    run(&f, &[]);
    assert_eq!(status(&f, "r").freshness.state, FreshnessState::Fresh);
}

#[test]
fn branch_switch_reindexes_branch_content() {
    let f = fixture(&["r"]);
    let repo = f.root.join("r");
    run(&f, &[]);
    git(&repo, &["checkout", "-q", "-b", "feature"]);
    fs::remove_file(repo.join("src/index.ts")).unwrap();
    fs::write(repo.join("src/feature.ts"), "export class Feature {}\n").unwrap();
    commit_all(&repo, "feature");

    let report = run(&f, &["r"]);
    let snap = report.results[0].snapshot.clone().unwrap();
    assert_eq!(snap.branch.as_deref(), Some("feature"));
    let paths = store(&f).snapshot_paths(&snap.id).unwrap();
    assert_eq!(paths, vec!["README.md", "src/feature.ts"]);
    assert_eq!(report.results[0].counters.deleted, 1);

    git(&repo, &["checkout", "-q", "main"]);
    let back = run(&f, &["r"]);
    let paths = store(&f)
        .snapshot_paths(&back.results[0].snapshot.as_ref().unwrap().id)
        .unwrap();
    assert_eq!(paths, vec!["README.md", "src/index.ts"]);
}

#[test]
fn missing_repository_is_skipped_and_others_continue() {
    let f = fixture(&["a", "b"]);
    fs::remove_dir_all(f.root.join("a")).unwrap();
    let report = run(&f, &[]);
    assert_eq!(report.results[0].outcome, IndexOutcome::Skipped);
    assert!(
        report.results[0]
            .message
            .as_deref()
            .unwrap()
            .contains("does not exist")
    );
    assert_eq!(report.results[1].outcome, IndexOutcome::Completed);
    assert!(!report.any_failed());
}

#[test]
fn unknown_repository_is_not_found() {
    let f = fixture(&["a"]);
    let err = svc()
        .index(
            &f.layout,
            &IndexRequest {
                repositories: vec!["ghost".into()],
                full_rebuild: false,
            },
            &CancelToken::new(),
            &|_, _| {},
        )
        .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::NotFound);
    assert_eq!(
        svc()
            .status(&f.layout, &["ghost".into()])
            .unwrap_err()
            .kind(),
        ErrorKind::NotFound
    );
}

#[test]
fn cancellation_skips_remaining_repositories() {
    let f = fixture(&["a", "b"]);
    let cancel = CancelToken::new();
    cancel.cancel();
    let report = svc()
        .index(&f.layout, &IndexRequest::default(), &cancel, &|_, _| {})
        .unwrap();
    assert!(report.cancelled);
    assert!(
        report
            .results
            .iter()
            .all(|r| r.outcome == IndexOutcome::Skipped)
    );
    assert!(status(&f, "a").current.is_none());
}

#[test]
fn concurrent_index_of_same_repository_is_refused() {
    let f = fixture(&["a"]);
    let _held = f.layout.lock_index("a").unwrap();
    let report = run(&f, &[]);
    assert_eq!(report.results[0].outcome, IndexOutcome::Failed);
    assert!(
        report.results[0]
            .message
            .as_deref()
            .unwrap()
            .contains("already being indexed")
    );
    assert!(report.any_failed());
}

#[test]
fn status_reports_cancelled_latest_run() {
    let f = fixture(&["a"]);
    run(&f, &[]);
    for i in 0..50 {
        fs::write(
            f.root.join(format!("a/src/f{i}.ts")),
            format!("export const v{i} = 1;\n"),
        )
        .unwrap();
    }
    let cancel = CancelToken::new();
    let c2 = cancel.clone();
    let report = svc()
        .index(
            &f.layout,
            &IndexRequest::default(),
            &cancel,
            &move |_, _| c2.cancel(),
        )
        .unwrap();
    assert_eq!(report.results[0].outcome, IndexOutcome::Cancelled);
    let st = status(&f, "a");
    assert!(st.current.is_some(), "previous snapshot remains current");
    assert_eq!(
        st.latest_run.unwrap().status,
        barnhouse_domain::SnapshotStatus::Cancelled
    );
}
