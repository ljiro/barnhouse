use std::path::{Path, PathBuf};

use barnhouse_domain::history::{HistoryGate, HistoryHit, HistoryQuery, StoredCommit};
use barnhouse_domain::ports::{
    HistoryStore, IndexStore, OpenMode, RepositoryStore, WorkspaceStore,
};
use barnhouse_domain::{
    Event, EventType, Extraction, FileStatus, IndexCounters, IndexedFile, Language, NewSnapshot,
    Repository, RepositoryId, RepositoryStatus, SnapshotEntry, Workspace, WorkspaceId,
    WorkspaceName,
};
use barnhouse_shared::{Timestamp, Uid};

use crate::SqliteStore;

const DAY: i64 = 86_400;

fn rid(id: &str) -> RepositoryId {
    RepositoryId::new(id).unwrap()
}

fn store() -> (tempfile::TempDir, SqliteStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(&dir.path().join("b.db"), OpenMode::CreateIfMissing).unwrap();
    let now = Timestamp::now();
    let ws = Workspace {
        id: WorkspaceId::new("w").unwrap(),
        name: WorkspaceName::new("W").unwrap(),
        root_path: PathBuf::from("/w"),
        created_at: now,
        updated_at: now,
    };
    store
        .create_workspace(
            &ws,
            "{}",
            &Event::new(
                ws.id.clone(),
                EventType::WorkspaceInitialized,
                serde_json::json!({}),
            ),
        )
        .unwrap();
    for id in ["backend", "frontend"] {
        store
            .upsert_repository(&repository(&ws.id, id, RepositoryStatus::Active), None)
            .unwrap();
    }
    (dir, store)
}

fn repository(ws: &WorkspaceId, id: &str, status: RepositoryStatus) -> Repository {
    let now = Timestamp::now();
    Repository {
        id: rid(id),
        workspace_id: ws.clone(),
        name: id.into(),
        path: PathBuf::from(format!("/w/{id}")),
        remote_url: None,
        default_branch: None,
        current_branch: None,
        head_commit: None,
        indexed_commit: None,
        status,
        created_at: now,
        updated_at: now,
        last_inspected_at: None,
    }
}

/// Index `paths` as the repository's current snapshot at `commit`.
fn index(store: &SqliteStore, repo: &str, commit: &str, paths: &[&str]) {
    let s = NewSnapshot {
        id: Uid::new(),
        job_id: Uid::new(),
        repository_id: rid(repo),
        commit_sha: Some(commit.into()),
        branch: Some("main".into()),
        dirty: false,
        parser_version: "pv".into(),
        full_rebuild: false,
        started_at: Timestamp::now(),
    };
    store.begin_snapshot(&s).unwrap();
    let entries: Vec<SnapshotEntry> = paths
        .iter()
        .map(|p| {
            SnapshotEntry::New(IndexedFile {
                path: (*p).into(),
                language: Language::TypeScript,
                content_hash: format!("h-{p}"),
                size_bytes: 1,
                mtime_ns: None,
                status: FileStatus::Parsed,
                parser_version: "pv".into(),
                error: None,
                extraction: Some(Extraction::default()),
            })
        })
        .collect();
    store.write_entries(&s, &entries).unwrap();
    store
        .complete_snapshot(
            &s,
            &IndexCounters {
                seen: entries.len() as u64,
                ..IndexCounters::default()
            },
        )
        .unwrap();
}

fn commit(sha: &str, days_ago: i64, subject: &str, body: &str, paths: &[&str]) -> StoredCommit {
    StoredCommit {
        sha: sha.into(),
        committed_at: 1_000 * DAY - days_ago * DAY,
        subject: subject.into(),
        subject_terms: subject.to_lowercase(),
        body_terms: body.into(),
        paths: paths.iter().map(|p| (*p).to_owned()).collect(),
    }
}

fn query(terms: &str, commits: u32) -> HistoryQuery {
    HistoryQuery {
        terms: terms.split_whitespace().map(str::to_owned).collect(),
        repositories: vec![],
        commits,
        half_life_days: None,
        gate: None,
    }
}

fn count(store: &SqliteStore, sql: &str) -> i64 {
    store.conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

fn backend_history() -> Vec<StoredCommit> {
    vec![
        commit(
            "b1",
            0,
            "Fix user lookup",
            "users missing return error",
            &["src/users.ts", "src/gone.ts"],
        ),
        commit(
            "b2",
            10,
            "Add billing export",
            "invoices csv",
            &["src/billing.ts"],
        ),
        commit(
            "b3",
            30,
            "Refactor user cache",
            "cache users",
            &["src/users.ts", "src/cache.ts"],
        ),
    ]
}

fn seed(store: &SqliteStore) {
    index(
        store,
        "backend",
        "head-b",
        &["src/users.ts", "src/billing.ts", "src/cache.ts"],
    );
    index(store, "frontend", "head-f", &["web/users.tsx"]);
    store
        .replace_history(&rid("backend"), "head-b", &backend_history(), 5)
        .unwrap();
    store
        .replace_history(
            &rid("frontend"),
            "head-f",
            &[commit(
                "f1",
                2,
                "Show user profile",
                "users page",
                &["web/users.tsx"],
            )],
            3,
        )
        .unwrap();
}

fn shas(hits: &[HistoryHit]) -> Vec<(String, String, String)> {
    hits.iter()
        .map(|h| {
            (
                h.repository_id.as_str().to_owned(),
                h.path.clone(),
                h.commit_sha.clone(),
            )
        })
        .collect()
}

#[test]
fn search_returns_current_files_of_matching_commits() {
    let (_d, store) = store();
    seed(&store);
    assert_eq!(
        store.history_head(&rid("backend")).unwrap().as_deref(),
        Some("head-b")
    );
    assert_eq!(store.history_read_ms(&rid("backend")).unwrap(), Some(5));
    assert_eq!(store.history_read_ms(&rid("nobody")).unwrap(), None);
    let hits = store.search_history(&query("user", 10)).unwrap();
    let got = shas(&hits);
    // `src/gone.ts` is not in the current snapshot: dropped.
    assert!(!got.iter().any(|(_, p, _)| p == "src/gone.ts"), "{got:?}");
    for expected in [
        ("backend", "src/users.ts", "b1"),
        ("backend", "src/users.ts", "b3"),
        ("backend", "src/cache.ts", "b3"),
        ("frontend", "web/users.tsx", "f1"),
    ] {
        assert!(
            got.iter()
                .any(|(r, p, s)| (r.as_str(), p.as_str(), s.as_str()) == expected),
            "{expected:?} missing from {got:?}"
        );
    }
    assert!(
        !got.iter().any(|(_, _, s)| s == "b2"),
        "billing does not match"
    );
    assert!(hits.iter().all(|h| h.score > 0.0));
    let windows_ok = hits.windows(2).all(|w| w[0].score >= w[1].score);
    assert!(windows_ok, "ordered by score");

    // Top K per repository.
    let top1 = store.search_history(&query("user", 1)).unwrap();
    let mut commits: Vec<_> = top1
        .iter()
        .map(|h| (h.repository_id.as_str().to_owned(), h.commit_sha.clone()))
        .collect();
    commits.sort();
    commits.dedup();
    assert_eq!(commits.len(), 2, "one commit per repository: {commits:?}");
    assert!(top1.iter().all(|h| h.commit_rank == 1));

    // Repository filter.
    let mut q = query("user", 10);
    q.repositories = vec![rid("frontend")];
    let only = store.search_history(&q).unwrap();
    assert!(!only.is_empty() && only.iter().all(|h| h.repository_id.as_str() == "frontend"));
}

#[test]
fn recency_decays_from_the_newest_commit() {
    let (_d, store) = store();
    index(&store, "backend", "h", &["a.ts", "b.ts"]);
    store
        .replace_history(
            &rid("backend"),
            "h",
            &[
                commit("new", 0, "widget fix", "", &["a.ts"]),
                commit("old", 30, "widget fix", "", &["b.ts"]),
            ],
            1,
        )
        .unwrap();
    let plain = store.search_history(&query("widget", 10)).unwrap();
    assert_eq!(plain[0].score, plain[1].score, "equal text, no decay");
    // Ties: newer commit ranks first.
    assert_eq!(plain[0].commit_rank, 1);
    let mut q = query("widget", 10);
    q.half_life_days = Some(30.0);
    let decayed = store.search_history(&q).unwrap();
    assert_eq!(decayed[0].path, "a.ts");
    assert!(
        (decayed[1].score - decayed[0].score * 0.5).abs() < 1e-9,
        "{decayed:?}"
    );
}

#[test]
fn replacing_one_repository_leaves_another_intact() {
    let (_d, store) = store();
    seed(&store);
    let mut q = query("user profile", 10);
    q.repositories = vec![rid("frontend")];
    let before = store.search_history(&q).unwrap();
    store
        .replace_history(&rid("backend"), "head-b", &backend_history()[1..], 2)
        .unwrap();
    // The same hits; scores may move because BM25 statistics are pooled
    // over all stored commits.
    let after = store.search_history(&q).unwrap();
    assert_eq!(shas(&after), shas(&before));
    assert!(!after.is_empty());
    assert_eq!(
        store.history_head(&rid("frontend")).unwrap().as_deref(),
        Some("head-f")
    );
    assert_eq!(
        count(
            &store,
            "SELECT COUNT(*) FROM history_commits WHERE repository_id = 'frontend'"
        ),
        1
    );
}

#[test]
fn the_gate_needs_a_specific_term_per_repository() {
    let (_d, store) = store();
    index(&store, "backend", "h", &["a.ts", "b.ts"]);
    // "deps" is in all 20 commits, "parser" in one.
    let history: Vec<StoredCommit> = (0..20)
        .map(|i| {
            let (subject, path) = if i == 0 {
                ("deps parser", "a.ts")
            } else {
                ("deps", "b.ts")
            };
            commit(&format!("s{i}"), i, subject, "", &[path])
        })
        .collect();
    store
        .replace_history(&rid("backend"), "h", &history, 1)
        .unwrap();
    let gated = |terms: &str, specific: &str, share: f64| {
        let mut q = query(terms, 2);
        q.gate = Some(HistoryGate {
            terms: specific.split_whitespace().map(str::to_owned).collect(),
            max_share: share,
        });
        store.search_history(&q).unwrap()
    };
    // Too common, unmatched, or not allowed to make the task specific.
    assert!(gated("deps", "deps", 0.1).is_empty());
    assert!(gated("deps absent", "deps absent", 0.1).is_empty());
    assert!(gated("deps parser", "deps", 0.1).is_empty());
    // A rare term opens the gate without changing the ranking.
    let open = gated("deps parser", "deps parser", 0.1);
    assert_eq!(
        open,
        store.search_history(&query("deps parser", 2)).unwrap()
    );
    assert_eq!(open[0].path, "a.ts");
    // So does a large enough share.
    assert!(!gated("deps", "deps", 1.0).is_empty());
}

#[test]
fn an_older_history_makes_newer_subjects_unsearchable() {
    let (_d, store) = store();
    seed(&store);
    assert!(
        !store
            .search_history(&query("lookup", 10))
            .unwrap()
            .is_empty()
    );
    // Fewer, older commits (b1 gone).
    store
        .replace_history(&rid("backend"), "head-b", &backend_history()[1..], 2)
        .unwrap();
    assert!(
        store
            .search_history(&query("lookup", 10))
            .unwrap()
            .is_empty()
    );
    assert!(
        !store
            .search_history(&query("billing", 10))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn fts_rows_equal_commits_after_each_replacement() {
    let (_d, store) = store();
    let check = |store: &SqliteStore| {
        let fts = count(store, "SELECT COUNT(*) FROM history_fts");
        let commits = count(store, "SELECT COUNT(*) FROM history_commits");
        assert_eq!(fts, commits);
        let state = count(
            store,
            "SELECT COALESCE(SUM(commit_count), 0) FROM history_state",
        );
        assert_eq!(state, commits);
    };
    seed(&store);
    check(&store);
    let h = backend_history();
    for commits in [&h[..1], &h[..], &[][..], &h[1..]] {
        store
            .replace_history(&rid("backend"), "head-b", commits, 1)
            .unwrap();
        check(&store);
    }
    // Duplicate shas are stored once.
    let dup = vec![h[0].clone(), h[0].clone()];
    store
        .replace_history(&rid("backend"), "head-b", &dup, 1)
        .unwrap();
    check(&store);
}

#[test]
fn a_history_replaced_twice_scores_like_one_written_once() {
    let (_d1, once) = store();
    seed(&once);
    let (_d2, twice) = store();
    seed(&twice);
    let other = vec![commit(
        "x1",
        1,
        "Unrelated user docs",
        "readme",
        &["src/users.ts"],
    )];
    twice
        .replace_history(&rid("backend"), "head-b", &other, 1)
        .unwrap();
    twice
        .replace_history(&rid("backend"), "head-b", &backend_history(), 5)
        .unwrap();
    for terms in ["user", "billing cache", "users error"] {
        let mut q = query(terms, 10);
        q.half_life_days = Some(14.0);
        assert_eq!(
            once.search_history(&q).unwrap(),
            twice.search_history(&q).unwrap(),
            "{terms}"
        );
    }
}

#[test]
fn history_read_at_another_head_never_counts() {
    let (_d, store) = store();
    seed(&store);
    store
        .replace_history(&rid("backend"), "older-head", &backend_history(), 5)
        .unwrap();
    let hits = store.search_history(&query("user", 10)).unwrap();
    assert!(
        hits.iter().all(|h| h.repository_id.as_str() == "frontend"),
        "{hits:?}"
    );
    assert!(!hits.is_empty());
    // A new snapshot at another commit makes the frontend's history stale too.
    index(&store, "frontend", "head-f2", &["web/users.tsx"]);
    assert!(store.search_history(&query("user", 10)).unwrap().is_empty());
}

#[test]
fn unregistered_repositories_return_nothing_and_maintenance_releases_them() {
    let (dir, store) = store();
    seed(&store);
    let ws = WorkspaceId::new("w").unwrap();
    store
        .upsert_repository(
            &repository(&ws, "backend", RepositoryStatus::Unregistered),
            None,
        )
        .unwrap();
    let hits = store.search_history(&query("user", 10)).unwrap();
    assert!(
        !hits.is_empty() && hits.iter().all(|h| h.repository_id.as_str() == "frontend"),
        "{hits:?}"
    );
    crate::maintenance::maintain(&dir.path().join("b.db"), false).unwrap();
    let left = |sql: &str| count(&store, sql);
    assert_eq!(
        left("SELECT COUNT(*) FROM history_commits WHERE repository_id = 'backend'"),
        0
    );
    assert_eq!(
        left("SELECT COUNT(*) FROM history_state WHERE repository_id = 'backend'"),
        0
    );
    assert_eq!(left("SELECT COUNT(*) FROM history_commit_files"), 1);
    assert_eq!(left("SELECT COUNT(*) FROM history_fts"), 1);
    assert!(store.history_head(&rid("backend")).unwrap().is_none());
    assert_eq!(
        store.history_head(&rid("frontend")).unwrap().as_deref(),
        Some("head-f")
    );
}

#[test]
fn ties_are_ordered_by_repository_then_path() {
    let (_d, store) = store();
    index(&store, "backend", "hb", &["z.ts", "a.ts"]);
    index(&store, "frontend", "hf", &["m.ts"]);
    let same = |sha: &str, paths: &[&str]| vec![commit(sha, 0, "same words", "", paths)];
    store
        .replace_history(&rid("frontend"), "hf", &same("f", &["m.ts"]), 1)
        .unwrap();
    store
        .replace_history(&rid("backend"), "hb", &same("b", &["z.ts", "a.ts"]), 1)
        .unwrap();
    let got = shas(&store.search_history(&query("same", 10)).unwrap());
    let want: Vec<(String, String, String)> = [
        ("backend", "a.ts", "b"),
        ("backend", "z.ts", "b"),
        ("frontend", "m.ts", "f"),
    ]
    .iter()
    .map(|(r, p, s)| ((*r).into(), (*p).into(), (*s).into()))
    .collect();
    assert_eq!(got, want);
    assert_eq!(store.search_history(&query("same", 10)).unwrap().len(), 3);
}

#[test]
fn empty_queries_return_nothing() {
    let (_d, store) = store();
    seed(&store);
    assert!(store.search_history(&query("", 10)).unwrap().is_empty());
    assert!(store.search_history(&query("user", 0)).unwrap().is_empty());
    // Operators do not leak into the MATCH expression.
    assert!(store.search_history(&query("user\" OR", 10)).is_ok());
}

/// The v14 fixture upgrades to v15 with empty history tables that work.
#[test]
fn upgrades_from_the_v14_fixture() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/databases/schema-v14-sample.db");
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("state/barnhouse.db");
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    std::fs::copy(&fixture, &db).unwrap();
    let store = SqliteStore::open(&db, OpenMode::ExistingOnly).unwrap();
    assert_eq!(
        count(&store, "SELECT MAX(version) FROM schema_migrations"),
        i64::from(crate::LATEST_VERSION)
    );
    assert_eq!(count(&store, "SELECT COUNT(*) FROM history_commits"), 0);
    let backend = rid("backend");
    let head = store
        .current_snapshot(&backend)
        .unwrap()
        .unwrap()
        .commit_sha
        .unwrap();
    store
        .replace_history(
            &backend,
            &head,
            &[commit(
                "c",
                0,
                "Add report totals",
                "",
                &["report.py", "old.py"],
            )],
            1,
        )
        .unwrap();
    let hits = store.search_history(&query("report", 5)).unwrap();
    assert_eq!(
        shas(&hits),
        vec![("backend".into(), "report.py".into(), "c".into())]
    );
}

/// A common term matches many commits per repository; the newest commit
/// time is computed once per repository and the order is newest first among
/// equally relevant commits. Correctness only: a timing bound loose enough
/// for loaded CI machines would not separate the quadratic query (about
/// 260 ms in a debug build) from the linear one (about 4 ms).
#[test]
fn many_matching_commits_score_in_order() {
    let (_d, store) = store();
    index(&store, "backend", "h", &["a.ts"]);
    let history: Vec<StoredCommit> = (0..1_500)
        .map(|i| commit(&format!("c{i:04}"), i, "widget fix", "", &["a.ts"]))
        .collect();
    store
        .replace_history(&rid("backend"), "h", &history, 1)
        .unwrap();
    let mut q = query("widget", 5);
    q.half_life_days = Some(30.0);
    let hits = store.search_history(&q).unwrap();
    let got: Vec<&str> = hits.iter().map(|h| h.commit_sha.as_str()).collect();
    assert_eq!(got, ["c0000", "c0001", "c0002", "c0003", "c0004"]);
    assert!(hits.windows(2).all(|w| w[0].score > w[1].score), "{hits:?}");
}

#[test]
fn maintenance_compacts_the_history_index_without_changing_results() {
    let (dir, store) = store();
    seed(&store);
    let h = backend_history();
    for commits in [&h[..1], &h[1..], &h[..]] {
        store
            .replace_history(&rid("backend"), "head-b", commits, 1)
            .unwrap();
    }
    let queries = ["user", "billing cache", "users error", "profile"];
    let search = |store: &SqliteStore| -> Vec<Vec<HistoryHit>> {
        queries
            .iter()
            .map(|t| {
                let mut q = query(t, 10);
                q.half_life_days = Some(14.0);
                store.search_history(&q).unwrap()
            })
            .collect()
    };
    let before = search(&store);
    assert!(before.iter().all(|hits| !hits.is_empty()));
    let segments =
        |store: &SqliteStore| count(store, "SELECT COUNT(*) FROM history_fts_data WHERE id > 10");
    let fragmented = segments(&store);

    // A dry run changes nothing.
    crate::maintenance::maintain(&dir.path().join("b.db"), true).unwrap();
    assert_eq!(segments(&store), fragmented);

    crate::maintenance::maintain(&dir.path().join("b.db"), false).unwrap();
    assert!(
        segments(&store) < fragmented,
        "{fragmented} segment rows before"
    );
    assert_eq!(search(&store), before);
    let ok: String = store
        .conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(ok, "ok");
    for table in [
        "file_terms_fts",
        "symbols_search_fts",
        "paths_search_fts",
        "history_fts",
        "memories_fts",
    ] {
        store
            .conn
            .execute(
                &format!("INSERT INTO {table} ({table}) VALUES ('integrity-check')"),
                [],
            )
            .unwrap();
    }
}

#[test]
fn change_frequency_counts_recent_commits_from_the_newest_one() {
    let (_dir, store) = store();
    index(&store, "backend", "head-b", &["src/a.ts", "src/b.ts"]);
    let many: Vec<String> = (0..60).map(|i| format!("bulk/{i}.ts")).collect();
    let mut bulk_paths: Vec<&str> = many.iter().map(String::as_str).collect();
    bulk_paths.push("src/a.ts");
    store
        .replace_history(
            &rid("backend"),
            "head-b",
            &[
                commit("c1", 0, "newest", "", &["src/a.ts"]),
                commit("c2", 90, "a quarter ago", "", &["src/a.ts", "src/b.ts"]),
                // A mass change: not counted.
                commit("c3", 0, "format everything", "", &bulk_paths),
            ],
            1,
        )
        .unwrap();
    let paths = vec![
        "src/a.ts".to_owned(),
        "src/b.ts".to_owned(),
        "src/none.ts".to_owned(),
    ];
    let got = store
        .change_frequency(&rid("backend"), &paths, 90.0, 50)
        .unwrap();
    assert!((got["src/a.ts"] - 1.5).abs() < 1e-9, "{got:?}");
    assert!((got["src/b.ts"] - 0.5).abs() < 1e-9, "{got:?}");
    assert!(!got.contains_key("src/none.ts"));
}

#[test]
fn change_frequency_ignores_history_read_at_another_commit() {
    let (_dir, store) = store();
    index(&store, "backend", "head-b", &["src/a.ts"]);
    store
        .replace_history(
            &rid("backend"),
            "older",
            &[commit("c1", 0, "x", "", &["src/a.ts"])],
            1,
        )
        .unwrap();
    let got = store
        .change_frequency(&rid("backend"), &["src/a.ts".to_owned()], 90.0, 50)
        .unwrap();
    assert!(got.is_empty());
}

/// Migration 0019: the v18 fixture upgrades, and the per-path history lookup
/// and the snapshot-list lookup use their new indexes (no scan of every
/// commit, no sort of every snapshot of a list).
#[test]
fn lookup_indexes_serve_their_queries() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/databases/schema-v18-sample.db");
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("state/barnhouse.db");
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    std::fs::copy(&fixture, &db).unwrap();
    let store = SqliteStore::open(&db, OpenMode::ExistingOnly).unwrap();
    let plan = |sql: &str| -> String {
        let mut stmt = store
            .conn
            .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap();
        let rows: Vec<String> = stmt
            .query_map([], |r| r.get::<_, String>(3))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        rows.join("\n")
    };
    let by_path = plan(
        "SELECT c.committed_at FROM history_commit_files cf
         JOIN history_commits c ON c.id = cf.commit_id
         WHERE c.repository_id = 'r' AND cf.path = 'p'",
    );
    assert!(
        by_path.contains("idx_history_commit_files_path"),
        "{by_path}"
    );
    let tip = plan(
        "SELECT id, refreshed_from FROM index_snapshots
         WHERE membership_id = 'm' AND status = 'complete'
         ORDER BY completed_at DESC, rowid DESC LIMIT 1",
    );
    assert!(tip.contains("idx_snapshots_membership_completed"), "{tip}");
    assert!(!tip.contains("TEMP B-TREE"), "{tip}");
}
