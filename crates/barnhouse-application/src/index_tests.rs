use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use barnhouse_database::{SqliteStore, SqliteStoreProvider};
use barnhouse_domain::ports::{HistoryStore, IndexStore, OpenMode};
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

/// An edit refresh from a hook holds the lock briefly; an index run waits
/// for it instead of failing.
#[test]
fn index_waits_for_a_short_lock_holder() {
    let f = fixture(&["a"]);
    let held = f.layout.lock_index("a").unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        drop(held);
    });
    let report = run(&f, &[]);
    release.join().unwrap();
    assert_eq!(report.results[0].outcome, IndexOutcome::Completed);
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

fn refresh(f: &Fx, paths: &[String]) -> RefreshReport {
    svc()
        .refresh(
            &f.layout,
            &RefreshRequest {
                paths: paths.to_vec(),
                ..Default::default()
            },
            &CancelToken::new(),
        )
        .unwrap()
}

/// Run `refresh` until no repository is deferred. A `git` child forked by a
/// parallel test holds a copy of a just-released index lock until it execs, so
/// a refresh can find the lock taken for a moment; its paths stay queued.
fn settled(refresh: impl Fn() -> RefreshReport) -> RefreshReport {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let report = refresh();
        let deferred = report
            .repositories
            .iter()
            .any(|r| r.outcome == RefreshOutcome::Deferred);
        if !deferred || std::time::Instant::now() > deadline {
            return report;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn symbol_names(f: &Fx, repo: &str, path: &str) -> Vec<String> {
    let s = store(f);
    let id = RepositoryId::new(repo).unwrap();
    let cur = s.current_snapshot(&id).unwrap().unwrap();
    s.snapshot_file(&cur.id, path)
        .unwrap()
        .map(|f| f.extraction.symbols.into_iter().map(|s| s.name).collect())
        .unwrap_or_default()
}

#[test]
fn refresh_reindexes_reported_paths_and_empties_the_queue() {
    let f = fixture(&["api", "web"]);
    run(&f, &[]);
    let file = f.root.join("api/src/index.ts");
    fs::write(&file, "export function apiRenamed() { return 2; }\n").unwrap();
    fs::write(f.root.join("api/src/new.ts"), "export const fresh = 1;\n").unwrap();
    let paths = [
        file.display().to_string(),
        "api:src/new.ts".into(),
        "/elsewhere/x.ts".into(),
    ];
    let report = settled(|| refresh(&f, &paths));
    assert_eq!(report.ignored, 1);
    assert_eq!(report.repositories.len(), 1, "only repositories with work");
    let api = &report.repositories[0];
    assert_eq!(api.outcome, RefreshOutcome::Refreshed);
    assert_eq!(api.refreshed, vec!["src/index.ts", "src/new.ts"]);
    assert_eq!(api.queued, 0);
    assert_eq!(symbol_names(&f, "api", "src/index.ts"), vec!["apiRenamed"]);
    assert_eq!(symbol_names(&f, "api", "src/new.ts"), vec!["fresh"]);
    // Nothing queued: nothing to do.
    let again = refresh(&f, &[]);
    assert!(again.repositories.is_empty());
}

#[test]
fn refresh_defers_to_the_lock_holder_and_keeps_the_queue() {
    let f = fixture(&["api"]);
    run(&f, &[]);
    let lock = hold_lock(&f, "api");
    let report = refresh(&f, &["api:src/index.ts".into()]);
    assert_eq!(report.repositories[0].outcome, RefreshOutcome::Deferred);
    assert_eq!(report.repositories[0].queued, 1);
    drop(lock);
    // A full run observes every file and clears what was queued before it.
    run(&f, &["api"]);
    assert!(store(&f).queued_refresh_counts().unwrap().is_empty());
}

#[test]
fn refresh_after_head_moved_runs_an_incremental_full_index() {
    let f = fixture(&["api"]);
    run(&f, &[]);
    let dir = f.root.join("api");
    fs::write(dir.join("src/other.ts"), "export const other = 1;\n").unwrap();
    commit_all(&dir, "second");
    let report = settled(|| refresh(&f, &["api:src/index.ts".into()]));
    assert_eq!(report.repositories[0].outcome, RefreshOutcome::FullIndex);
    assert_eq!(symbol_names(&f, "api", "src/other.ts"), vec!["other"]);
    assert_eq!(status(&f, "api").freshness.state, FreshnessState::Fresh);
}

#[test]
fn refresh_with_an_exhausted_budget_leaves_paths_queued() {
    let f = fixture(&["api"]);
    run(&f, &[]);
    let report = svc()
        .refresh(
            &f.layout,
            &RefreshRequest {
                paths: vec!["api:src/index.ts".into()],
                budget: Some(Duration::ZERO),
                ..Default::default()
            },
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(report.repositories[0].outcome, RefreshOutcome::Pending);
    assert_eq!(report.repositories[0].queued, 1);
}

fn sync(f: &Fx) -> Vec<RepositorySync> {
    svc()
        .sync(&f.layout, &[], Duration::from_secs(5), &CancelToken::new())
        .unwrap()
}

#[test]
fn sync_picks_up_edits_new_files_and_deletions_made_without_hooks() {
    let f = fixture(&["api"]);
    run(&f, &[]);
    let first = sync(&f);
    assert_eq!(first[0].outcome, SyncOutcome::Current);
    assert!(first[0].verified);
    assert_eq!(first[0].checked, 2);

    let dir = f.root.join("api");
    fs::write(dir.join(".gitignore"), "*.gen.ts\n").unwrap();
    fs::write(dir.join("src/index.ts"), "export function edited() {}\n").unwrap();
    fs::write(dir.join("src/added.ts"), "export function added() {}\n").unwrap();
    fs::write(
        dir.join("src/skip.gen.ts"),
        "export function skipped() {}\n",
    )
    .unwrap();
    fs::write(dir.join(".env"), "TOKEN=1\n").unwrap();
    fs::remove_file(dir.join("README.md")).unwrap();
    let r = &sync(&f)[0];
    assert_eq!(r.outcome, SyncOutcome::Refreshed, "{r:?}");
    assert!(r.verified);
    // index.ts, README.md (deleted), .gitignore and added.ts.
    assert_eq!(r.changed, 4);
    assert_eq!(symbol_names(&f, "api", "src/index.ts"), vec!["edited"]);
    assert_eq!(symbol_names(&f, "api", "src/added.ts"), vec!["added"]);
    let s = store(&f);
    let cur = s
        .current_snapshot(&RepositoryId::new("api").unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(
        s.snapshot_paths(&cur.id).unwrap(),
        vec![".gitignore", "src/added.ts", "src/index.ts"]
    );
    // Nothing changed since: no new snapshot.
    let again = &sync(&f)[0];
    assert_eq!(
        (again.outcome, again.verified),
        (SyncOutcome::Current, true)
    );
    assert_eq!(
        s.current_snapshot(&RepositoryId::new("api").unwrap())
            .unwrap()
            .unwrap()
            .id,
        cur.id
    );
}

#[test]
fn sync_walks_after_head_moved_and_skips_unindexed_repositories() {
    let f = fixture(&["api", "web"]);
    run(&f, &["api"]);
    let dir = f.root.join("api");
    fs::write(dir.join("src/next.ts"), "export const next = 1;\n").unwrap();
    commit_all(&dir, "next");
    let results = sync(&f);
    assert_eq!(results[0].outcome, SyncOutcome::FullIndex);
    assert!(results[0].verified);
    assert_eq!(symbol_names(&f, "api", "src/next.ts"), vec!["next"]);
    assert_eq!(results[1].outcome, SyncOutcome::Skipped);
    assert!(!results[1].verified);
}

#[test]
fn status_compares_the_index_with_the_working_tree() {
    let f = fixture(&["api"]);
    run(&f, &[]);
    fs::write(
        f.root.join("api/src/index.ts"),
        "export function edited() {}\n",
    )
    .unwrap();
    let st = status(&f, "api");
    assert_eq!(st.freshness.state, FreshnessState::Dirty);
    assert_eq!(st.changed_files, Some(1));
    assert!(st.freshness.detail.contains("1 file(s) changed"));
    let lock = hold_lock(&f, "api");
    refresh(&f, &["api:src/index.ts".into()]);
    assert_eq!(status(&f, "api").queued, 1);
    drop(lock);
    settled(|| refresh(&f, &[]));
    let st = status(&f, "api");
    assert_eq!((st.queued, st.changed_files), (0, Some(0)));
    assert_eq!(st.freshness.state, FreshnessState::Fresh);
    assert!(st.freshness.detail.contains("matches the working tree"));
}

/// Take a repository's index lock. Retries briefly: a `git` child forked by a
/// parallel test can hold a copy of a just-released lock until it execs.
fn hold_lock(f: &Fx, repo: &str) -> barnhouse_workspace::IndexLock {
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        match f.layout.lock_index(repo) {
            Ok(lock) => return lock,
            Err(e) if std::time::Instant::now() > deadline => panic!("{e}"),
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

// --- Commit history (`[context] similar_commits`) ---

/// `GitCli` counting `recent_commits` calls.
#[derive(Clone)]
struct CountingGit {
    inner: GitCli,
    reads: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    /// When set, `inspect` and `working_state` report this commit instead
    /// of HEAD (as if HEAD moved after the snapshot was taken).
    stale_head: std::sync::Arc<std::sync::Mutex<Option<String>>>,
    /// When set, each `recent_commits` call records whether the index lock
    /// of `api` could be taken at that moment.
    lock_probe: std::sync::Arc<std::sync::Mutex<Option<LockProbe>>>,
}

/// A workspace and, per probe, whether its `api` index lock was free.
type LockProbe = (WorkspaceLayout, Vec<bool>);

impl CountingGit {
    fn new() -> Self {
        Self {
            inner: GitCli::new(),
            reads: Default::default(),
            stale_head: Default::default(),
            lock_probe: Default::default(),
        }
    }

    fn reads(&self) -> usize {
        self.reads.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl GitInspector for CountingGit {
    fn version(&self) -> Result<String, barnhouse_domain::ports::GitError> {
        self.inner.version()
    }
    fn discover_root(&self, path: &Path) -> Result<PathBuf, barnhouse_domain::ports::GitError> {
        self.inner.discover_root(path)
    }
    fn inspect(
        &self,
        root: &Path,
    ) -> Result<barnhouse_domain::GitSnapshot, barnhouse_domain::ports::GitError> {
        let mut snap = self.inner.inspect(root)?;
        if let Some(h) = self.stale_head.lock().unwrap().clone() {
            snap.head_commit = Some(h);
        }
        Ok(snap)
    }
    fn working_state(
        &self,
        root: &Path,
    ) -> Result<barnhouse_domain::ports::WorkingState, barnhouse_domain::ports::GitError> {
        let mut state = self.inner.working_state(root)?;
        if let Some(stale) = self.stale_head.lock().unwrap().clone() {
            state.head_commit = Some(stale);
        }
        Ok(state)
    }
    fn can_hide_changes(
        &self,
        root: &Path,
        reported: &[String],
    ) -> Result<bool, barnhouse_domain::ports::GitError> {
        self.inner.can_hide_changes(root, reported)
    }
    fn tracked_paths(
        &self,
        root: &Path,
        flagged: bool,
    ) -> Result<Vec<String>, barnhouse_domain::ports::GitError> {
        self.inner.tracked_paths(root, flagged)
    }
    fn untracked_paths(
        &self,
        root: &Path,
        limit: usize,
    ) -> Result<Vec<String>, barnhouse_domain::ports::GitError> {
        self.inner.untracked_paths(root, limit)
    }
    fn changed_since(
        &self,
        root: &Path,
        base: Option<&str>,
    ) -> Result<barnhouse_domain::ports::ChangeSet, barnhouse_domain::ports::GitError> {
        self.inner.changed_since(root, base)
    }
    fn recent_commits(
        &self,
        root: &Path,
        req: &CommitLogRequest,
    ) -> Result<Vec<CommitRecord>, barnhouse_domain::ports::GitError> {
        self.reads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if let Some((layout, free)) = self.lock_probe.lock().unwrap().as_mut() {
            // Wait briefly: a child process forked by another test thread
            // can hold a copy of a just-released lock until it execs. A
            // lock held by this run itself is never released while waiting.
            free.push(
                layout
                    .lock_index_waiting("api", Duration::from_secs(2))
                    .is_ok(),
            );
        }
        self.inner.recent_commits(root, req)
    }
}

fn counting_svc(git: &CountingGit) -> LocalIndexService<SqliteStoreProvider, CountingGit> {
    LocalIndexService::new(SqliteStoreProvider, git.clone())
}

fn index_with(git: &CountingGit, f: &Fx) -> IndexReport {
    counting_svc(git)
        .index(
            &f.layout,
            &IndexRequest::default(),
            &CancelToken::new(),
            &|_, _| {},
        )
        .unwrap()
}

/// Turn on `[context] similar_commits` (generated configurations have no
/// `[context]` table).
fn enable_similar_commits(f: &Fx) {
    let path = f.layout.config_path();
    let text = fs::read_to_string(&path).unwrap();
    assert!(!text.contains("[context]"), "{text}");
    fs::write(
        &path,
        format!("{text}\n[context]\nsimilar_commits = true\n"),
    )
    .unwrap();
}

fn head_sha(dir: &Path) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "HEAD"])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

fn history_head(f: &Fx, repo: &str) -> Option<String> {
    store(f)
        .history_head(&RepositoryId::new(repo.to_owned()).unwrap())
        .unwrap()
}

fn history_paths(f: &Fx, term: &str) -> Vec<String> {
    store(f)
        .search_history(&barnhouse_domain::history::HistoryQuery {
            terms: vec![term.to_owned()],
            repositories: Vec::new(),
            commits: 10,
            half_life_days: None,
            gate: None,
        })
        .unwrap()
        .into_iter()
        .map(|h| h.path)
        .collect()
}

#[test]
fn history_is_not_read_when_similar_commits_is_off() {
    let f = fixture(&["api"]);
    let git = CountingGit::new();
    let report = index_with(&git, &f);
    assert_eq!(report.results[0].outcome, IndexOutcome::Completed);
    assert_eq!(git.reads(), 0);
    assert_eq!(history_head(&f, "api"), None);
}

#[test]
fn history_is_read_when_only_the_change_frequency_prior_is_on() {
    let f = fixture(&["api"]);
    let path = f.layout.config_path();
    let text = fs::read_to_string(&path).unwrap();
    assert!(!text.contains("[context]"), "{text}");
    fs::write(
        &path,
        format!("{text}\n[context.ranking]\nchange_frequency = 0.1\n"),
    )
    .unwrap();
    let git = CountingGit::new();
    let report = index_with(&git, &f);
    assert_eq!(report.results[0].outcome, IndexOutcome::Completed);
    assert!(history_head(&f, "api").is_some());
}

#[test]
fn history_is_read_once_per_head() {
    let f = fixture(&["api"]);
    enable_similar_commits(&f);
    let git = CountingGit::new();
    let report = index_with(&git, &f);
    assert_eq!(report.results[0].outcome, IndexOutcome::Completed);
    assert_eq!(report.results[0].message, None);
    assert_eq!(git.reads(), 1);
    let dir = f.root.join("api");
    assert_eq!(history_head(&f, "api"), Some(head_sha(&dir)));
    index_with(&git, &f);
    assert_eq!(git.reads(), 1, "same HEAD: nothing read");

    // An edit without a commit (the hook path) only compares heads.
    fs::write(dir.join("src/index.ts"), "export function edited() {}\n").unwrap();
    let report = settled(|| {
        counting_svc(&git)
            .refresh(
                &f.layout,
                &RefreshRequest {
                    paths: vec!["api:src/index.ts".into()],
                    budget: Some(Duration::from_secs(5)),
                    ..Default::default()
                },
                &CancelToken::new(),
            )
            .unwrap()
    });
    assert_eq!(report.repositories[0].outcome, RefreshOutcome::Refreshed);
    assert_eq!(git.reads(), 1);
}

#[test]
fn history_is_read_after_the_index_lock_is_released() {
    let f = fixture(&["api"]);
    enable_similar_commits(&f);
    let git = CountingGit::new();
    *git.lock_probe.lock().unwrap() = Some((f.layout.clone(), Vec::new()));
    let report = index_with(&git, &f);
    assert_eq!(report.results[0].outcome, IndexOutcome::Completed);
    assert_eq!(report.results[0].message, None);
    let probe = git.lock_probe.lock().unwrap().take().unwrap();
    assert_eq!(
        probe.1,
        vec![true],
        "the index lock was held during `git log`"
    );
    assert_eq!(history_head(&f, "api"), Some(head_sha(&f.root.join("api"))));
}

#[test]
fn history_at_a_superseded_snapshot_is_neither_read_nor_stored() {
    let f = fixture(&["api"]);
    enable_similar_commits(&f);
    let git = CountingGit::new();
    let dir = f.root.join("api");
    let old = head_sha(&dir);
    index_with(&git, &f);
    fs::write(dir.join("src/pages.ts"), "export const pages = 1;\n").unwrap();
    commit_all(&dir, "Add pagination to listings");
    let new = head_sha(&dir);
    index_with(&git, &f);
    assert_eq!(git.reads(), 2);

    // A slower run that completed the snapshot at `old` reads history only
    // after another run made the snapshot at `new` current.
    let cfg = config::load(&f.layout.config_path()).unwrap();
    let id = RepositoryId::new("api".to_owned()).unwrap();
    let note = sync_history(
        &store(&f),
        &git,
        &cfg,
        &id,
        &dir,
        Some(&old),
        &CancelToken::new(),
        None,
    );
    assert!(note.unwrap().contains("newer snapshot"));
    assert_eq!(git.reads(), 2);
    assert_eq!(history_head(&f, "api"), Some(new));
    assert_eq!(history_paths(&f, "pagination"), vec!["src/pages.ts"]);
}

#[test]
fn history_follows_head_through_commits_and_checkouts() {
    let f = fixture(&["api"]);
    enable_similar_commits(&f);
    let git = CountingGit::new();
    index_with(&git, &f);
    assert!(history_paths(&f, "pagination").is_empty());

    let dir = f.root.join("api");
    fs::write(dir.join("src/pages.ts"), "export const pages = 1;\n").unwrap();
    commit_all(&dir, "Add pagination to listings");
    index_with(&git, &f);
    assert_eq!(git.reads(), 2);
    assert_eq!(history_paths(&f, "pagination"), vec!["src/pages.ts"]);

    git_checkout_parent(&dir);
    index_with(&git, &f);
    assert_eq!(git.reads(), 3);
    assert_eq!(history_head(&f, "api"), Some(head_sha(&dir)));
    assert!(history_paths(&f, "pagination").is_empty());
}

#[test]
fn history_is_read_at_the_snapshot_commit_when_head_moved_after_it() {
    let f = fixture(&["api"]);
    enable_similar_commits(&f);
    let dir = f.root.join("api");
    let a = head_sha(&dir);
    fs::write(dir.join("src/pages.ts"), "export const pages = 1;\n").unwrap();
    commit_all(&dir, "Add pagination to listings");
    assert_ne!(head_sha(&dir), a);

    // The snapshot is taken at A; HEAD is already at B when history is read.
    let git = CountingGit::new();
    *git.stale_head.lock().unwrap() = Some(a.clone());
    let report = index_with(&git, &f);
    assert_eq!(report.results[0].outcome, IndexOutcome::Completed);
    assert_eq!(git.reads(), 1);
    assert_eq!(history_head(&f, "api"), Some(a));
    assert!(
        history_paths(&f, "pagination").is_empty(),
        "B's commit must not count for A's snapshot"
    );
}

#[test]
fn identity_trailers_are_not_history_terms() {
    let body = "Retry the upload when the gateway resets.\n\
                \n\
                Signed-off-by: Alice Zephyr <alice.zephyr@example.com>\n\
                Co-authored-by: Bob Quill <bob@quillmail.org>\n\
                Reviewed-by: Carol Vance <cvance@corp.example.net>  \n\
                Fixes: upload stall";
    let stored = stored_commit(CommitRecord {
        sha: "a".repeat(40),
        committed_at: 1_700_000_000,
        subject: "Fix uploads".into(),
        body: body.into(),
        paths: vec!["src/upload.ts".into()],
    });
    let terms: Vec<&str> = stored.body_terms.split(' ').collect();
    for kept in ["retry", "upload", "gateway", "resets", "fixes", "stall"] {
        assert!(terms.contains(&kept), "{kept} missing: {terms:?}");
    }
    for gone in [
        "signed",
        "alice",
        "zephyr",
        "example",
        "com",
        "co",
        "authored",
        "bob",
        "quill",
        "quillmail",
        "org",
        "reviewed",
        "carol",
        "vance",
        "cvance",
        "corp",
        "net",
    ] {
        assert!(!terms.contains(&gone), "{gone} stored: {terms:?}");
    }
}

#[test]
fn identity_trailer_lines_match_the_documented_pattern() {
    for line in [
        "Signed-off-by: A B <a@b.c>",
        "Co-authored-by: x <x@y>  ",
        "Acked-by: Team <team@x> and <y@z>",
    ] {
        assert!(is_identity_trailer(line), "{line}");
    }
    for line in [
        "Fixes: #12",
        "Note: mail <someone> please",
        "1Signed-off-by: A <a@b>",
        "Signed off by: A <a@b>",
        "Signed-off-by:A <a@b>",
        "Signed-off-by: A <a@b> later",
        "Signed-off-by: A <ab>",
        "  Signed-off-by: A <a@b>",
    ] {
        assert!(!is_identity_trailer(line), "{line}");
    }
}

fn git_checkout_parent(dir: &Path) {
    git(dir, &["checkout", "-q", "HEAD~1"]);
}

#[test]
fn pre_query_sync_reads_history_when_head_moved() {
    let f = fixture(&["api"]);
    enable_similar_commits(&f);
    let git = CountingGit::new();
    index_with(&git, &f);
    let dir = f.root.join("api");
    fs::write(dir.join("src/pages.ts"), "export const pages = 1;\n").unwrap();
    commit_all(&dir, "Add pagination to listings");
    let out = counting_svc(&git)
        .sync(&f.layout, &[], Duration::from_secs(30), &CancelToken::new())
        .unwrap();
    assert_eq!(out[0].outcome, SyncOutcome::FullIndex);
    assert_eq!(git.reads(), 2);
    assert_eq!(history_paths(&f, "pagination"), vec!["src/pages.ts"]);
}

#[test]
fn cancelled_or_out_of_budget_history_reads_keep_the_old_history() {
    let f = fixture(&["api"]);
    enable_similar_commits(&f);
    let git = CountingGit::new();
    index_with(&git, &f);
    let dir = f.root.join("api");
    let old = head_sha(&dir);
    fs::write(dir.join("src/pages.ts"), "export const pages = 1;\n").unwrap();
    commit_all(&dir, "Add pagination to listings");
    let new = head_sha(&dir);

    let cfg = config::load(&f.layout.config_path()).unwrap();
    let db = SqliteStore::open(
        &f.layout.state_dir().join("state/barnhouse.db"),
        OpenMode::ExistingOnly,
    )
    .unwrap();
    let id = RepositoryId::new("api".to_owned()).unwrap();
    let cancelled = CancelToken::new();
    cancelled.cancel();
    let note = sync_history(&db, &git, &cfg, &id, &dir, Some(&new), &cancelled, None);
    assert!(note.unwrap().contains("cancelled"));
    let note = sync_history(
        &db,
        &git,
        &cfg,
        &id,
        &dir,
        Some(&new),
        &CancelToken::new(),
        Some(Instant::now()),
    );
    assert!(note.unwrap().contains("too little time"));
    assert_eq!(git.reads(), 1);
    assert_eq!(history_head(&f, "api"), Some(old.clone()));

    // Whole runs with a cancelled token or no budget do not fail either.
    let report = counting_svc(&git)
        .index(&f.layout, &IndexRequest::default(), &cancelled, &|_, _| {})
        .unwrap();
    assert!(!report.any_failed());
    let out = counting_svc(&git)
        .sync(&f.layout, &[], Duration::ZERO, &CancelToken::new())
        .unwrap();
    assert_ne!(out[0].outcome, SyncOutcome::Failed);
    let report = counting_svc(&git)
        .refresh(
            &f.layout,
            &RefreshRequest {
                paths: vec!["api:src/pages.ts".into()],
                budget: Some(Duration::ZERO),
                ..Default::default()
            },
            &CancelToken::new(),
        )
        .unwrap();
    assert_ne!(report.repositories[0].outcome, RefreshOutcome::Failed);
    assert_eq!(git.reads(), 1);
    assert_eq!(history_head(&f, "api"), Some(old));
}

#[test]
fn stored_commits_keep_screened_subjects_and_terms_only() {
    let record = |subject: &str, body: &str| CommitRecord {
        sha: "a".repeat(40),
        committed_at: 1,
        subject: subject.to_owned(),
        body: body.to_owned(),
        paths: vec!["src/a.ts".into()],
    };
    let c = stored_commit(record(
        "Add pagination to UserService",
        "Uses the cursorToken param.\n\nSee notes.",
    ));
    assert_eq!(c.subject, "Add pagination to UserService");
    assert!(c.subject_terms.split(' ').any(|t| t == "pagination"));
    assert!(c.subject_terms.split(' ').any(|t| t == "user"));
    assert!(c.body_terms.split(' ').any(|t| t == "cursor"));
    assert!(!c.body_terms.contains('.'), "{}", c.body_terms);
    assert_eq!(c.paths, vec!["src/a.ts"]);

    let long = stored_commit(record(&"word ".repeat(40), ""));
    assert_eq!(long.subject.chars().count(), HISTORY_SUBJECT_CHARS);
    assert_eq!(long.subject_terms, "word");

    let key = format!("Rotate AKIA{}", "Q".repeat(16));
    let secret = stored_commit(record(&key, &key));
    assert_eq!(secret.subject, "[withheld]");
    assert_eq!(secret.subject_terms, "");
    assert_eq!(secret.body_terms, "");
}

#[test]
fn email_addresses_are_not_history_terms_or_stored_subjects() {
    let stored = stored_commit(CommitRecord {
        sha: "a".repeat(40),
        committed_at: 1,
        subject: "Reply to alice.zephyr@example.com about uploads".into(),
        body: "Reported by (bob@quillmail.org), cc <carol+dev@corp.example.net>.\n\
               Bump lodash@4.17.21 for the gateway."
            .into(),
        paths: vec!["src/upload.ts".into()],
    });
    assert_eq!(stored.subject, "Reply to [email] about uploads");
    let subject: Vec<&str> = stored.subject_terms.split(' ').collect();
    let body: Vec<&str> = stored.body_terms.split(' ').collect();
    for kept in ["reply", "uploads"] {
        assert!(subject.contains(&kept), "{kept} missing: {subject:?}");
    }
    for kept in ["reported", "cc", "bump", "lodash", "gateway"] {
        assert!(body.contains(&kept), "{kept} missing: {body:?}");
    }
    for gone in [
        "alice",
        "zephyr",
        "example",
        "com",
        "email",
        "bob",
        "quillmail",
        "org",
        "carol",
        "dev",
        "corp",
        "net",
    ] {
        assert!(!subject.contains(&gone), "{gone} stored: {subject:?}");
        assert!(!body.contains(&gone), "{gone} stored: {body:?}");
    }
}

#[test]
fn email_shaped_words_match_and_version_pins_do_not() {
    for word in [
        "a@b.co",
        "<a.b+c@mail.example.org>",
        "(x@y.io),",
        "git@github.com:org/repo",
        "user@host.example.",
    ] {
        assert!(holds_email(word), "{word}");
    }
    for word in [
        "lodash@4.17.21",
        "@types/node@18.0.0",
        "@scope",
        "a@b",
        "a@b.c",
        "a@.com",
        "@b.com",
        "x@y..com",
    ] {
        assert!(!holds_email(word), "{word}");
    }
    assert_eq!(
        without_emails("ping  a@b.co\tnow\n", "[email]"),
        "ping  [email]\tnow\n"
    );
}

/// Date every file of `dir` before the racy window, so a full index can
/// verify it.
fn age(dir: &Path) {
    let old = std::time::SystemTime::now() - Duration::from_secs(60);
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.file_name().is_some_and(|n| n == ".git") {
            continue;
        }
        if path.is_dir() {
            age(&path);
        } else {
            let file = fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(old).unwrap();
        }
    }
}

/// An indexed `api` whose tracked, unchanged files are all verified.
fn verified_fixture() -> (Fx, PathBuf) {
    let f = fixture(&["api"]);
    let dir = f.root.join("api");
    age(&dir);
    run(&f, &[]);
    (f, dir)
}

fn checked_and_changed(f: &Fx) -> (u64, u64) {
    let r = &sync(f)[0];
    assert!(r.verified, "{r:?}");
    (r.checked, r.changed)
}

#[test]
fn sync_checks_only_what_git_cannot_vouch_for() {
    let (f, dir) = verified_fixture();
    assert_eq!(checked_and_changed(&f), (0, 0));
    // An edit is reported by Git; once indexed it stays checked, so that
    // reverting it (which Git then does not report) is caught.
    fs::write(dir.join("src/index.ts"), "export function edited() {}\n").unwrap();
    assert_eq!(checked_and_changed(&f), (1, 1));
    assert_eq!(symbol_names(&f, "api", "src/index.ts"), vec!["edited"]);
    git(&dir, &["checkout", "-q", "--", "src/index.ts"]);
    assert_eq!(checked_and_changed(&f), (1, 1));
    assert_ne!(symbol_names(&f, "api", "src/index.ts"), vec!["edited"]);
}

#[test]
fn sync_catches_the_revert_of_a_file_indexed_while_dirty() {
    let f = fixture(&["api"]);
    let dir = f.root.join("api");
    fs::write(dir.join("src/index.ts"), "export function dirty() {}\n").unwrap();
    age(&dir);
    run(&f, &[]);
    git(&dir, &["checkout", "-q", "--", "src/index.ts"]);
    assert_eq!(checked_and_changed(&f), (1, 1));
    assert_ne!(symbol_names(&f, "api", "src/index.ts"), vec!["dirty"]);
}

#[test]
fn sync_sees_changes_git_status_hides() {
    for flag in ["--assume-unchanged", "--skip-worktree"] {
        let (f, dir) = verified_fixture();
        git(&dir, &["update-index", flag, "src/index.ts"]);
        fs::write(dir.join("src/index.ts"), "export function hidden() {}\n").unwrap();
        assert_eq!(checked_and_changed(&f).1, 1, "{flag}");
        assert_eq!(symbol_names(&f, "api", "src/index.ts"), vec!["hidden"]);
        fs::remove_file(dir.join("src/index.ts")).unwrap();
        assert_eq!(checked_and_changed(&f).1, 1, "{flag}");
    }
}

#[test]
fn sync_sees_changes_to_indexed_files_git_ignores() {
    let f = fixture(&["api"]);
    let dir = f.root.join("api");
    // `.ignore` re-includes for the indexer a file Git ignores.
    fs::write(dir.join(".gitignore"), "local.ts\n").unwrap();
    fs::write(dir.join(".ignore"), "!local.ts\n").unwrap();
    commit_all(&dir, "ignore rules");
    fs::write(dir.join("local.ts"), "export function one() {}\n").unwrap();
    age(&dir);
    run(&f, &[]);
    assert_eq!(symbol_names(&f, "api", "local.ts"), vec!["one"]);
    fs::write(dir.join("local.ts"), "export function second() {}\n").unwrap();
    assert_eq!(checked_and_changed(&f), (1, 1));
    assert_eq!(symbol_names(&f, "api", "local.ts"), vec!["second"]);
    fs::remove_file(dir.join("local.ts")).unwrap();
    assert_eq!(checked_and_changed(&f), (1, 1));
}

#[test]
fn sync_sees_changes_to_indexed_files_of_a_submodule_without_git_data() {
    let f = fixture(&["api"]);
    let dir = f.root.join("api");
    // A gitlink whose directory holds plain files: Git reports nothing
    // inside it, but the indexer reads it.
    let sub = dir.join("modules/lib");
    fs::create_dir_all(&sub).unwrap();
    git(&sub, &["init", "-q"]);
    fs::write(sub.join("lib.ts"), "export function one() {}\n").unwrap();
    commit_all(&sub, "lib");
    git(&dir, &["add", "modules/lib"]);
    git(&dir, &["commit", "-q", "-m", "add submodule"]);
    fs::remove_dir_all(sub.join(".git")).unwrap();
    age(&dir);
    run(&f, &[]);
    assert_eq!(symbol_names(&f, "api", "modules/lib/lib.ts"), vec!["one"]);
    fs::write(sub.join("lib.ts"), "export function second() {}\n").unwrap();
    assert_eq!(checked_and_changed(&f), (1, 1));
    assert_eq!(
        symbol_names(&f, "api", "modules/lib/lib.ts"),
        vec!["second"]
    );
}

#[test]
fn sync_stops_checking_when_out_of_time_or_cancelled() {
    let f = fixture(&["api"]);
    run(&f, &[]);
    let cancel = CancelToken::new();
    cancel.cancel();
    for (budget, cancel) in [
        (Duration::ZERO, CancelToken::new()),
        (Duration::from_secs(5), cancel),
    ] {
        // Files just written are unverified, so there is something to check.
        let r = &svc().sync(&f.layout, &[], budget, &cancel).unwrap()[0];
        assert_eq!(r.outcome, SyncOutcome::Pending, "{r:?}");
        assert!(!r.verified);
    }
}

/// Names and first lines of the symbols indexed for `api:path`.
fn symbol_lines(f: &Fx, path: &str) -> Vec<(String, u32)> {
    let s = store(f);
    let current = s
        .current_snapshot(&RepositoryId::new("api").unwrap())
        .unwrap()
        .unwrap();
    let file = s.snapshot_file(&current.id, path).unwrap().unwrap();
    file.extraction
        .symbols
        .into_iter()
        .map(|s| (s.name, s.start_line))
        .collect()
}

/// A change `git add` folds into the same blob: status stays clean.
fn rewrite_and_add(dir: &Path, path: &str, content: &str) {
    fs::write(dir.join(path), content).unwrap();
    git(dir, &["add", path]);
    let status = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["status", "--porcelain", "--", path])
        .output()
        .unwrap();
    assert!(status.stdout.is_empty(), "{status:?}");
}

#[test]
fn sync_checks_every_file_when_attributes_can_hide_a_change() {
    // `ident` collapses `$Id: anything $`; a filter drops what it likes.
    // Added before indexing (committed) or afterwards (repository-private).
    let ident = "*.ts ident\n";
    let filter = "*.ts filter=strip\n";
    for (attributes, committed) in [(ident, true), (filter, true), (ident, false)] {
        let f = fixture(&["api"]);
        let dir = f.root.join("api");
        git(&dir, &["config", "filter.strip.clean", "sed /dropped/d"]);
        let file = if committed {
            ".gitattributes"
        } else {
            ".git/info/attributes"
        };
        let original = "// $Id$\nexport function kept() {}\n";
        fs::write(dir.join("src/index.ts"), original).unwrap();
        if committed {
            fs::write(dir.join(file), attributes).unwrap();
        }
        commit_all(&dir, "content");
        age(&dir);
        run(&f, &[]);
        if !committed {
            fs::create_dir_all(dir.join(".git/info")).unwrap();
            fs::write(dir.join(file), attributes).unwrap();
        }
        let changed = if attributes == ident {
            "// $Id: export function dropped() {} $\nexport function kept() {}\n"
        } else {
            "// $Id$\nexport function kept() {}\nexport function dropped() {}\n"
        };
        rewrite_and_add(&dir, "src/index.ts", changed);
        let (checked, found) = checked_and_changed(&f);
        assert_eq!(
            (checked, found),
            (2 + u64::from(committed), 1),
            "{attributes}"
        );
    }
}

#[test]
fn line_ending_conversion_keeps_the_fast_check_and_hides_no_content() {
    let f = fixture(&["api"]);
    let dir = f.root.join("api");
    fs::write(dir.join(".gitattributes"), "* text=auto eol=lf\n").unwrap();
    git(&dir, &["config", "core.autocrlf", "true"]);
    let lf = "export function one() {}\n\nexport function two() {}\n";
    fs::write(dir.join("src/index.ts"), lf).unwrap();
    commit_all(&dir, "content");
    age(&dir);
    run(&f, &[]);
    let before = symbol_lines(&f, "src/index.ts");
    rewrite_and_add(&dir, "src/index.ts", &lf.replace('\n', "\r\n"));
    // Not noticed, and an index of the new bytes would say the same.
    assert_eq!(checked_and_changed(&f), (0, 0));
    run(&f, &[]);
    assert_eq!(symbol_lines(&f, "src/index.ts"), before);
}

fn remote_url(f: &Fx, id: &str) -> Option<String> {
    use barnhouse_domain::ports::RepositoryStore;
    store(f)
        .get_repository(&barnhouse_domain::RepositoryId::new(id).unwrap())
        .unwrap()
        .unwrap()
        .remote_url
}

/// The edit refresh does not ask Git for remotes: the stored one stays until
/// `index` (or `repo`, `status`) looks again.
#[test]
fn an_edit_refresh_keeps_the_stored_remote_and_index_updates_it() {
    let f = fixture(&["api"]);
    run(&f, &[]);
    assert_eq!(remote_url(&f, "api"), None);
    git(
        &f.root.join("api"),
        &["remote", "add", "origin", "https://example.invalid/api.git"],
    );
    fs::write(
        f.root.join("api/src/index.ts"),
        "export function edited() { return 3; }\n",
    )
    .unwrap();
    let report = settled(|| refresh(&f, &["api:src/index.ts".into()]));
    assert_eq!(report.repositories[0].outcome, RefreshOutcome::Refreshed);
    assert_eq!(remote_url(&f, "api"), None, "the hook path did not ask");
    run(&f, &[]);
    assert_eq!(
        remote_url(&f, "api").as_deref(),
        Some("https://example.invalid/api.git")
    );
}
