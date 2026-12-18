use std::path::PathBuf;

use barnhouse_domain::ports::{IndexStore, OpenMode, RepositoryStore, StoreError, WorkspaceStore};
use barnhouse_domain::{
    Event, EventType, ExportKind, ExtractedExport, ExtractedImport, ExtractedSymbol, Extraction,
    ExtractionMethod, FileStatus, ImportBinding, ImportKind, IndexCounters, IndexedFile, Language,
    NewSnapshot, Repository, RepositoryId, RepositoryStatus, SnapshotEntry, SnapshotStatus,
    SymbolKind, Workspace, WorkspaceId, WorkspaceName,
};
use barnhouse_shared::{Timestamp, Uid};

use crate::SqliteStore;

fn setup() -> (tempfile::TempDir, SqliteStore, RepositoryId) {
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
    let repo = RepositoryId::new("r").unwrap();
    store
        .upsert_repository(
            &Repository {
                id: repo.clone(),
                workspace_id: ws.id,
                name: "r".into(),
                path: PathBuf::from("/w/r"),
                remote_url: None,
                default_branch: None,
                current_branch: Some("main".into()),
                head_commit: Some("c1".into()),
                indexed_commit: None,
                status: RepositoryStatus::Active,
                created_at: now,
                updated_at: now,
                last_inspected_at: None,
            },
            None,
        )
        .unwrap();
    (dir, store, repo)
}

fn snapshot(repo: &RepositoryId, commit: &str) -> NewSnapshot {
    NewSnapshot {
        id: Uid::new(),
        job_id: Uid::new(),
        repository_id: repo.clone(),
        commit_sha: Some(commit.into()),
        branch: Some("main".into()),
        dirty: false,
        parser_version: "pv1".into(),
        full_rebuild: false,
        started_at: Timestamp::now(),
    }
}

fn extraction(tag: &str) -> Extraction {
    let sym = |id: u32, parent: Option<u32>, name: &str, q: &str, kind| ExtractedSymbol {
        local_id: id,
        parent,
        name: name.into(),
        qualified_name: q.into(),
        kind,
        start_line: 1 + id,
        end_line: 5,
        signature: Some(format!("sig {name}")),
        content_hash: format!("h-{tag}-{id}"),
        method: ExtractionMethod::Syntactic,
        confidence: 1.0,
        metadata: serde_json::Value::Null,
    };
    Extraction {
        symbols: vec![
            sym(0, None, "Svc", "Svc", SymbolKind::Class),
            sym(1, Some(0), "run", "Svc.run", SymbolKind::Method),
        ],
        imports: vec![ExtractedImport {
            specifier: "./dep".into(),
            kind: ImportKind::Static,
            type_only: false,
            bindings: vec![ImportBinding {
                imported: "x".into(),
                local: "y".into(),
            }],
            line: 1,
            method: ExtractionMethod::Syntactic,
            confidence: 1.0,
        }],
        exports: vec![ExtractedExport {
            name: "Svc".into(),
            local_name: None,
            kind: ExportKind::Named,
            source: None,
            line: 2,
            method: ExtractionMethod::Syntactic,
            confidence: 1.0,
        }],
        api_calls: Vec::new(),
        error_count: 0,
        terms: String::new(),
        calls: vec![barnhouse_domain::ExtractedCall {
            caller: Some(1),
            name: "save".into(),
            receiver: Some("this.repo".into()),
            line: 2,
        }],
    }
}

fn file(path: &str, hash: &str, x: Option<Extraction>) -> SnapshotEntry {
    SnapshotEntry::New(IndexedFile {
        path: path.into(),
        language: if x.is_some() {
            Language::TypeScript
        } else {
            Language::Markdown
        },
        content_hash: hash.into(),
        size_bytes: 10,
        mtime_ns: Some(1),
        status: if x.is_some() {
            FileStatus::Parsed
        } else {
            FileStatus::Unsupported
        },
        parser_version: "pv1".into(),
        error: None,
        extraction: x,
    })
}

fn counters(seen: u64) -> IndexCounters {
    IndexCounters {
        seen,
        ..IndexCounters::default()
    }
}

fn count(store: &SqliteStore, table: &str) -> i64 {
    store
        .conn
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

#[test]
fn snapshot_round_trip_and_atomic_switch() {
    let (_d, store, repo) = setup();
    assert!(store.current_snapshot(&repo).unwrap().is_none());

    let s1 = snapshot(&repo, "c1");
    store.begin_snapshot(&s1).unwrap();
    store
        .write_entries(
            &s1,
            &[
                file("src/a.ts", "ha", Some(extraction("a"))),
                file("README.md", "hr", None),
            ],
        )
        .unwrap();
    // Not visible until complete.
    assert!(store.current_snapshot(&repo).unwrap().is_none());
    let done = store.complete_snapshot(&s1, &counters(2)).unwrap();
    assert_eq!(done.status, SnapshotStatus::Complete);
    assert_eq!((done.file_count, done.symbol_count), (2, 2));
    assert_eq!(store.current_snapshot(&repo).unwrap().unwrap().id, s1.id);
    let rec = store.get_repository(&repo).unwrap().unwrap();
    assert_eq!(rec.indexed_commit.as_deref(), Some("c1"));

    let stored = store.snapshot_file(&s1.id, "src/a.ts").unwrap().unwrap();
    assert_eq!(stored.extraction, extraction("a"));
    assert_eq!(stored.status, FileStatus::Parsed);
    assert_eq!(
        store.snapshot_paths(&s1.id).unwrap(),
        vec!["README.md", "src/a.ts"]
    );

    let cov = store.coverage(&s1.id).unwrap();
    let ts = cov
        .iter()
        .find(|c| c.language == Language::TypeScript)
        .unwrap();
    assert_eq!((ts.files, ts.parsed, ts.symbols), (1, 1, 2));
    let md = cov
        .iter()
        .find(|c| c.language == Language::Markdown)
        .unwrap();
    assert_eq!((md.files, md.parsed, md.skipped), (1, 0, 1));
}

#[test]
fn incremental_snapshot_reuses_and_prunes() {
    let (_d, store, repo) = setup();
    let s1 = snapshot(&repo, "c1");
    store.begin_snapshot(&s1).unwrap();
    store
        .write_entries(
            &s1,
            &[
                file("a.ts", "a1", Some(extraction("a1"))),
                file("b.ts", "b1", Some(extraction("b1"))),
            ],
        )
        .unwrap();
    store.complete_snapshot(&s1, &counters(2)).unwrap();
    let base = store.baseline(&repo).unwrap();
    assert_eq!(base.len(), 2);
    let b = base.iter().find(|f| f.path == "b.ts").unwrap();

    // s2: a.ts changed, b.ts unchanged.
    let s2 = snapshot(&repo, "c2");
    store.begin_snapshot(&s2).unwrap();
    store
        .write_entries(
            &s2,
            &[
                file("a.ts", "a2", Some(extraction("a2"))),
                SnapshotEntry::Reused {
                    file_id: b.file_id,
                    size_bytes: 10,
                    mtime_ns: Some(2),
                },
            ],
        )
        .unwrap();
    store.complete_snapshot(&s2, &counters(2)).unwrap();
    // Previous snapshot is retained alongside the new one.
    assert_eq!(count(&store, "files"), 3);

    // s3: delete a.ts; s1 memberships are pruned and a1 is dropped.
    let s3 = snapshot(&repo, "c3");
    store.begin_snapshot(&s3).unwrap();
    store
        .write_entries(
            &s3,
            &[SnapshotEntry::Reused {
                file_id: b.file_id,
                size_bytes: 10,
                mtime_ns: Some(2),
            }],
        )
        .unwrap();
    store.complete_snapshot(&s3, &counters(1)).unwrap();
    assert_eq!(store.snapshot_paths(&s3.id).unwrap(), vec!["b.ts"]);
    assert!(store.snapshot_paths(&s1.id).unwrap().is_empty());
    // Remaining versions: a2 (kept by previous snapshot s2) and b1.
    assert_eq!(count(&store, "files"), 2);
    assert_eq!(count(&store, "symbols"), 4);
    let fk: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(fk, 0);
}

#[test]
fn identical_file_version_is_not_duplicated() {
    let (_d, store, repo) = setup();
    let s1 = snapshot(&repo, "c1");
    store.begin_snapshot(&s1).unwrap();
    store
        .write_entries(&s1, &[file("a.ts", "h", Some(extraction("a")))])
        .unwrap();
    store
        .write_entries(&s1, &[file("a.ts", "h", Some(extraction("a")))])
        .unwrap();
    assert_eq!(count(&store, "files"), 1);
    assert_eq!(count(&store, "symbols"), 2);
    assert_eq!(count(&store, "snapshot_files"), 1);
}

#[test]
fn abandoned_snapshot_keeps_current_and_feeds_baseline() {
    let (_d, store, repo) = setup();
    let s1 = snapshot(&repo, "c1");
    store.begin_snapshot(&s1).unwrap();
    store
        .write_entries(&s1, &[file("a.ts", "a1", Some(extraction("a")))])
        .unwrap();
    store.complete_snapshot(&s1, &counters(1)).unwrap();

    let s2 = snapshot(&repo, "c2");
    store.begin_snapshot(&s2).unwrap();
    store
        .write_entries(&s2, &[file("a.ts", "a2", Some(extraction("b")))])
        .unwrap();
    store
        .abandon_snapshot(
            &s2,
            SnapshotStatus::Cancelled,
            Some("cancelled by user"),
            &counters(1),
        )
        .unwrap();
    assert_eq!(store.current_snapshot(&repo).unwrap().unwrap().id, s1.id);
    assert_eq!(
        store.latest_snapshot(&repo).unwrap().unwrap().status,
        SnapshotStatus::Cancelled
    );
    // The newer, abandoned version is what a resumed run compares against.
    let base = store.baseline(&repo).unwrap();
    assert_eq!(base.len(), 1);
    assert_eq!(base[0].content_hash, "a2");
}

#[test]
fn begin_marks_stale_running_snapshots_interrupted() {
    let (_d, store, repo) = setup();
    let s1 = snapshot(&repo, "c1");
    store.begin_snapshot(&s1).unwrap();
    store
        .write_entries(&s1, &[file("a.ts", "a1", Some(extraction("a")))])
        .unwrap();
    // Simulated crash: s1 never finishes.
    let s2 = snapshot(&repo, "c1");
    store.begin_snapshot(&s2).unwrap();
    let status: String = store
        .conn
        .query_row(
            "SELECT status FROM index_snapshots WHERE id = ?1",
            [s1.id.to_string()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(status, "interrupted");
    // Work done before the crash is available for reuse.
    assert_eq!(store.baseline(&repo).unwrap()[0].content_hash, "a1");
}

#[test]
fn failed_consistency_check_never_completes() {
    let (_d, store, repo) = setup();
    let s1 = snapshot(&repo, "c1");
    store.begin_snapshot(&s1).unwrap();
    store
        .write_entries(&s1, &[file("a.ts", "a1", None)])
        .unwrap();
    let err = store.complete_snapshot(&s1, &counters(5)).unwrap_err();
    assert!(matches!(err, StoreError::Corrupt(_)), "{err}");
    assert!(store.current_snapshot(&repo).unwrap().is_none());
    assert_eq!(
        store.latest_snapshot(&repo).unwrap().unwrap().status,
        SnapshotStatus::Running
    );
}

#[test]
fn current_versions_excludes_newer_incomplete_work() {
    let (_d, store, repo) = setup();
    let s1 = snapshot(&repo, "c1");
    store.begin_snapshot(&s1).unwrap();
    store
        .write_entries(&s1, &[file("b.ts", "b1", None), file("a.ts", "a1", None)])
        .unwrap();
    store.complete_snapshot(&s1, &counters(2)).unwrap();
    let s2 = snapshot(&repo, "c2");
    store.begin_snapshot(&s2).unwrap();
    store
        .write_entries(&s2, &[file("a.ts", "a2", None), file("c.ts", "c1", None)])
        .unwrap();
    let current: Vec<(String, String)> = store
        .current_versions(&repo)
        .unwrap()
        .into_iter()
        .map(|f| (f.path, f.content_hash))
        .collect();
    assert_eq!(
        current,
        vec![("a.ts".into(), "a1".into()), ("b.ts".into(), "b1".into())]
    );
    assert_eq!(store.baseline(&repo).unwrap().len(), 3);
    // The unordered read holds the same files as the sorted one.
    let mut unordered = store.current_versions_unordered(&repo).unwrap();
    unordered.sort_by(|a, b| a.path.cmp(&b.path));
    assert_eq!(unordered, store.current_versions(&repo).unwrap());
}

#[test]
fn snapshot_history_is_bounded_without_breaking_provenance() {
    let (_d, store, repo) = setup();
    let s1 = snapshot(&repo, "c1");
    store.begin_snapshot(&s1).unwrap();
    store
        .write_entries(&s1, &[file("keep.ts", "k", Some(extraction("k")))])
        .unwrap();
    store.complete_snapshot(&s1, &counters(1)).unwrap();
    let keep = store.current_versions(&repo).unwrap()[0].file_id;
    for i in 0..40 {
        let s = snapshot(&repo, "c1");
        store.begin_snapshot(&s).unwrap();
        store
            .write_entries(
                &s,
                &[
                    SnapshotEntry::Reused {
                        file_id: keep,
                        size_bytes: 10,
                        mtime_ns: Some(1),
                    },
                    file("edit.ts", &format!("e{i}"), None),
                ],
            )
            .unwrap();
        store.complete_snapshot(&s, &counters(2)).unwrap();
    }
    let snapshots = count(&store, "index_snapshots");
    assert!(
        snapshots <= crate::index_store::SNAPSHOT_HISTORY + 1,
        "{snapshots}"
    );
    assert_eq!(count(&store, "index_jobs"), snapshots);
    // s1 still names keep.ts (and its symbols) as their origin.
    let s1_rows: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM index_snapshots WHERE id = ?1",
            [s1.id.to_string()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(s1_rows, 1);
    let fk: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(fk, 0);
}

#[test]
fn refresh_queue_never_drops_a_newer_request() {
    let (_d, store, repo) = setup();
    store
        .enqueue_refresh(&repo, &["a.ts".into(), "b.ts".into()])
        .unwrap();
    let first = store.queued_refresh(&repo, 10).unwrap();
    assert_eq!(first.len(), 2);
    // a.ts is reported again while the first refresh is running.
    store.enqueue_refresh(&repo, &["a.ts".into()]).unwrap();
    store
        .dequeue_refresh(&first.iter().map(|(id, _)| *id).collect::<Vec<_>>())
        .unwrap();
    let left = store.queued_refresh(&repo, 10).unwrap();
    assert_eq!(
        left.iter().map(|(_, p)| p.as_str()).collect::<Vec<_>>(),
        vec!["a.ts"]
    );
    assert_eq!(
        store.queued_refresh_counts().unwrap(),
        vec![(repo.clone(), 1)]
    );
    assert_eq!(store.dequeue_refresh_through(&repo, left[0].0).unwrap(), 1);
    assert!(store.queued_refresh_counts().unwrap().is_empty());
}

#[test]
fn previous_snapshot_keeps_the_prior_file_version() {
    let (_d, store, repo) = setup();
    assert!(store.previous_snapshot(&repo).unwrap().is_none());
    let s1 = snapshot(&repo, "c1");
    store.begin_snapshot(&s1).unwrap();
    store
        .write_entries(&s1, &[file("a.ts", "a1", Some(extraction("a1")))])
        .unwrap();
    store.complete_snapshot(&s1, &counters(1)).unwrap();
    assert!(store.previous_snapshot(&repo).unwrap().is_none());
    let s2 = snapshot(&repo, "c1");
    store.begin_snapshot(&s2).unwrap();
    store
        .write_entries(&s2, &[file("a.ts", "a2", Some(extraction("a2")))])
        .unwrap();
    store.complete_snapshot(&s2, &counters(1)).unwrap();
    let prev = store.previous_snapshot(&repo).unwrap().unwrap();
    assert_eq!(prev.id, s1.id);
    let old = store.snapshot_file(&prev.id, "a.ts").unwrap().unwrap();
    assert_eq!(old.extraction, extraction("a1"));
}

#[test]
fn maintenance_releases_removed_repositories_only() {
    let (dir, store, repo) = setup();
    let db = dir.path().join("b.db");
    // Two complete runs: current and previous.
    for (commit, hash) in [("c1", "a1"), ("c2", "a2")] {
        let s = snapshot(&repo, commit);
        store.begin_snapshot(&s).unwrap();
        store
            .write_entries(&s, &[file("a.ts", hash, Some(extraction(hash)))])
            .unwrap();
        store.complete_snapshot(&s, &counters(1)).unwrap();
    }
    // A cancelled run on top: the resume baseline.
    let cancelled = snapshot(&repo, "c3");
    store.begin_snapshot(&cancelled).unwrap();
    store
        .write_entries(&cancelled, &[file("a.ts", "a3", Some(extraction("a3")))])
        .unwrap();
    store
        .abandon_snapshot(&cancelled, SnapshotStatus::Cancelled, None, &counters(1))
        .unwrap();

    // Nothing to do while the repository is registered.
    let files_before = count(&store, "files");
    let size = crate::maintenance::size_report(&db).unwrap();
    assert_eq!(
        (size.unreferenced_file_versions, size.released_snapshots),
        (0, 0)
    );
    let r = crate::maintenance::maintain(&db, false).unwrap();
    assert_eq!((r.unreferenced_file_versions, r.snapshots), (0, 0), "{r:?}");
    assert_eq!(count(&store, "files"), files_before);
    assert!(store.previous_snapshot(&repo).unwrap().is_some());
    assert!(
        store
            .baseline(&repo)
            .unwrap()
            .iter()
            .any(|f| f.content_hash == "a3")
    );

    // Removed: its index is released (dry run first).
    store
        .conn
        .execute(
            "UPDATE repositories SET status = 'unregistered' WHERE id = ?1",
            [repo.as_str()],
        )
        .unwrap();
    let size = crate::maintenance::size_report(&db).unwrap();
    assert_eq!(size.released_snapshots, 3);
    let dry = crate::maintenance::maintain(&db, true).unwrap();
    assert_eq!(dry.unreferenced_file_versions, 3);
    assert_eq!(
        count(&store, "files"),
        files_before,
        "dry run changes nothing"
    );

    let done = crate::maintenance::maintain(&db, false).unwrap();
    assert_eq!(done.unreferenced_file_versions, 3);
    assert!(done.symbols > 0 && done.snapshots == 3, "{done:?}");
    assert_eq!(count(&store, "files"), 0);
    assert_eq!(count(&store, "symbols"), 0);
    assert!(store.current_snapshot(&repo).unwrap().is_none());
    let fk: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(fk, 0);
    for table in [
        "symbols_search_fts",
        "paths_search_fts",
        "file_terms_fts",
        "file_terms",
        "search_current",
    ] {
        assert_eq!(
            count(&store, table),
            0,
            "{table}: search index follows deletions"
        );
    }
    let after = crate::maintenance::size_report(&db).unwrap();
    assert_eq!(after.free_bytes, 0, "compacted");
    assert!(done.bytes_after <= done.bytes_before);
}

/// Unregistering a repository removes its rows from the full-text index at
/// once (they would still count in ranking statistics); registering it again
/// brings its current snapshot's rows back from the stored terms.
#[test]
fn unregistering_leaves_the_search_index_and_registering_returns() {
    let (_d, store, repo) = setup();
    let s1 = snapshot(&repo, "c1");
    store.begin_snapshot(&s1).unwrap();
    store
        .write_entries(
            &s1,
            &[
                file("src/a.ts", "ha", Some(extraction("a"))),
                file("src/b.ts", "hb", Some(extraction("b"))),
            ],
        )
        .unwrap();
    store.complete_snapshot(&s1, &counters(2)).unwrap();
    let tables = [
        "file_terms_fts",
        "paths_search_fts",
        "symbols_search_fts",
        "search_current",
    ];
    let counts = |s: &SqliteStore| tables.map(|t| count(s, t));
    let indexed = counts(&store);
    assert!(indexed.iter().all(|n| *n > 0), "{indexed:?}");

    let mut rec = store.get_repository(&repo).unwrap().unwrap();
    rec.status = RepositoryStatus::Unregistered;
    store.upsert_repository(&rec, None).unwrap();
    assert_eq!(
        counts(&store),
        [0, 0, 0, 0],
        "unregistered: out of the index"
    );
    assert_eq!(
        count(&store, "file_terms"),
        2,
        "terms are kept for a return"
    );

    rec.status = RepositoryStatus::Active;
    store.upsert_repository(&rec, None).unwrap();
    assert_eq!(counts(&store), indexed, "registered again: rows are back");
    // Refreshing an unchanged repository changes nothing.
    store.upsert_repository(&rec, None).unwrap();
    assert_eq!(counts(&store), indexed);
}

/// Upserting a repository whose searchability is unchanged (e.g. the
/// after-edit hook's refresh) leaves the full-text rows alone: no scan of
/// the repository's rows under the write lock. Observed by removing a
/// `search_current` row behind the store's back: a sync would restore it.
#[test]
fn upserting_without_a_searchability_change_skips_the_search_sync() {
    let (_d, store, repo) = setup();
    let s1 = snapshot(&repo, "c1");
    store.begin_snapshot(&s1).unwrap();
    store
        .write_entries(
            &s1,
            &[
                file("src/a.ts", "ha", Some(extraction("a"))),
                file("src/b.ts", "hb", Some(extraction("b"))),
            ],
        )
        .unwrap();
    store.complete_snapshot(&s1, &counters(2)).unwrap();
    assert_eq!(count(&store, "search_current"), 2);
    store
        .conn
        .execute(
            "DELETE FROM search_current WHERE file_id = (SELECT MIN(file_id) FROM search_current)",
            [],
        )
        .unwrap();

    let mut rec = store.get_repository(&repo).unwrap().unwrap();
    rec.head_commit = Some("c2".into());
    store.upsert_repository(&rec, None).unwrap();
    rec.status = RepositoryStatus::Missing;
    store.upsert_repository(&rec, None).unwrap();
    assert_eq!(count(&store, "search_current"), 1, "no sync ran");

    rec.status = RepositoryStatus::Unregistered;
    store.upsert_repository(&rec, None).unwrap();
    assert_eq!(count(&store, "search_current"), 0, "unregistered: synced");
    rec.status = RepositoryStatus::Active;
    store.upsert_repository(&rec, None).unwrap();
    assert_eq!(
        count(&store, "search_current"),
        2,
        "registered again: synced"
    );
}

/// A repository unregistered while it was being indexed does not enter the
/// full-text index when the snapshot completes (its rows would count in
/// ranking statistics until maintenance); registering it again brings them.
#[test]
fn a_repository_unregistered_during_indexing_stays_out_of_the_search_index() {
    let (_d, store, repo) = setup();
    let s1 = snapshot(&repo, "c1");
    store.begin_snapshot(&s1).unwrap();
    store
        .write_entries(
            &s1,
            &[
                file("src/a.ts", "ha", Some(extraction("a"))),
                file("src/b.ts", "hb", Some(extraction("b"))),
            ],
        )
        .unwrap();
    let mut rec = store.get_repository(&repo).unwrap().unwrap();
    rec.status = RepositoryStatus::Unregistered;
    store.upsert_repository(&rec, None).unwrap();
    store.complete_snapshot(&s1, &counters(2)).unwrap();
    let tables = [
        "file_terms_fts",
        "paths_search_fts",
        "symbols_search_fts",
        "search_current",
    ];
    let counts = |s: &SqliteStore| tables.map(|t| count(s, t));
    assert_eq!(counts(&store), [0, 0, 0, 0], "unregistered: not indexed");
    assert_eq!(
        count(&store, "file_terms"),
        2,
        "terms are kept for a return"
    );

    rec.status = RepositoryStatus::Active;
    store.upsert_repository(&rec, None).unwrap();
    let back = counts(&store);
    assert!(back.iter().all(|n| *n > 0), "registered again: {back:?}");
    assert_eq!(count(&store, "search_current"), 2);
}

/// The repository row's pointer to the current file list.
fn current_membership(store: &SqliteStore) -> String {
    store
        .conn
        .query_row("SELECT current_membership_id FROM repositories", [], |r| {
            r.get(0)
        })
        .unwrap()
}

/// A full run owns its file list: its membership is its own id and nothing
/// is journaled (migration 0018).
#[test]
fn a_full_run_owns_its_file_list() {
    let (_d, store, repo) = setup();
    let s1 = snapshot(&repo, "c1");
    store.begin_snapshot(&s1).unwrap();
    store
        .write_entries(&s1, &[file("a.ts", "a1", Some(extraction("a1")))])
        .unwrap();
    store.complete_snapshot(&s1, &counters(1)).unwrap();
    let (membership, from): (String, Option<String>) = store
        .conn
        .query_row(
            "SELECT membership_id, refreshed_from FROM index_snapshots WHERE id = ?1",
            [s1.id.to_string()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((membership, from), (s1.id.to_string(), None));
    assert_eq!(count(&store, "snapshot_changes"), 0);
    assert_eq!(current_membership(&store), s1.id.to_string());
}

/// Index `files` as a full run on `commit`.
fn full_run(
    store: &SqliteStore,
    repo: &RepositoryId,
    commit: &str,
    files: &[SnapshotEntry],
) -> NewSnapshot {
    let s = snapshot(repo, commit);
    store.begin_snapshot(&s).unwrap();
    store.write_entries(&s, files).unwrap();
    store
        .complete_snapshot(&s, &counters(files.len() as u64))
        .unwrap();
    s
}

/// Refresh `paths` of the current snapshot; `total` files remain.
fn refresh_run(
    store: &SqliteStore,
    repo: &RepositoryId,
    base: &Uid,
    paths: &[&str],
    entries: &[SnapshotEntry],
    total: u64,
) -> Result<NewSnapshot, StoreError> {
    let s = snapshot(repo, "c1");
    let paths: Vec<String> = paths.iter().map(|p| (*p).to_owned()).collect();
    store
        .refresh(&s, &counters(total), base, &paths, entries)
        .map(|_| s)
}

fn paths_of(store: &SqliteStore, snapshot: &Uid) -> Vec<String> {
    store.snapshot_paths(snapshot).unwrap()
}

fn hash_in(store: &SqliteStore, snapshot: &Uid, path: &str) -> Option<String> {
    store
        .snapshot_file(snapshot, path)
        .unwrap()
        .map(|f| f.content_hash)
}

/// Every table a refresh may write, as text: equal before and after means
/// nothing changed.
fn fingerprint(store: &SqliteStore) -> Vec<String> {
    let mut out = Vec::new();
    for (label, sql) in [
        (
            "list",
            "SELECT snapshot_id || ' ' || file_id || ' ' || unverified FROM snapshot_files",
        ),
        (
            "files",
            "SELECT id || ' ' || path || ' ' || content_hash FROM files",
        ),
        (
            "journal",
            "SELECT snapshot_id || ' ' || file_id || ' ' || op FROM snapshot_changes",
        ),
        (
            "snapshots",
            "SELECT id || ' ' || status || ' ' || file_count || ' ' || symbol_count
                 || ' ' || membership_id || ' ' || COALESCE(refreshed_from, '-')
             FROM index_snapshots",
        ),
        ("jobs", "SELECT id || ' ' || status FROM index_jobs"),
        ("search", "SELECT file_id FROM search_current"),
        (
            "current",
            "SELECT COALESCE(current_snapshot_id, '-') || COALESCE(indexed_commit, '-')
                 || COALESCE(current_membership_id, '-')
             FROM repositories",
        ),
        ("symbols", "SELECT id FROM symbols"),
        ("terms", "SELECT rowid FROM file_terms_fts"),
    ] {
        let mut stmt = store.conn.prepare(sql).unwrap();
        let mut rows: Vec<String> = stmt
            .query_map([], |r| {
                r.get::<_, String>(0)
                    .or_else(|_| Ok(r.get::<_, i64>(0)?.to_string()))
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        rows.sort();
        out.push(format!("{label}: {rows:?}"));
    }
    out
}

#[test]
fn refresh_changes_the_list_in_place_and_keeps_one_previous_state() {
    let (_d, store, repo) = setup();
    let s1 = full_run(
        &store,
        &repo,
        "c1",
        &[
            file("a.ts", "a1", Some(extraction("a1"))),
            file("b.ts", "b1", Some(extraction("b1"))),
            file("c.ts", "c1", Some(extraction("c1"))),
        ],
    );
    assert_eq!(count(&store, "snapshot_files"), 3);

    // a.ts edited, c.ts deleted, d.ts added.
    let s2 = refresh_run(
        &store,
        &repo,
        &s1.id,
        &["a.ts", "c.ts", "d.ts"],
        &[
            file("a.ts", "a2", Some(extraction("a2"))),
            file("d.ts", "d1", Some(extraction("d1"))),
        ],
        3,
    )
    .unwrap();
    let cur = store.current_snapshot(&repo).unwrap().unwrap();
    assert_eq!((cur.id, cur.file_count), (s2.id, 3));
    assert_eq!(paths_of(&store, &s2.id), ["a.ts", "b.ts", "d.ts"]);
    assert_eq!(hash_in(&store, &s2.id, "a.ts").as_deref(), Some("a2"));
    // The list was changed in place: three rows, not six.
    assert_eq!(count(&store, "snapshot_files"), 3);
    assert_eq!(count(&store, "index_snapshots"), 2);
    // A refresh keeps pointing at the list it changed.
    assert_eq!(current_membership(&store), s1.id.to_string());

    // The previous state is the base, rebuilt from the journal.
    let prev = store.previous_snapshot(&repo).unwrap().unwrap();
    assert_eq!(prev.id, s1.id);
    assert_eq!(paths_of(&store, &s1.id), ["a.ts", "b.ts", "c.ts"]);
    assert_eq!(hash_in(&store, &s1.id, "a.ts").as_deref(), Some("a1"));
    assert_eq!(hash_in(&store, &s1.id, "c.ts").as_deref(), Some("c1"));
    assert_eq!(hash_in(&store, &s1.id, "b.ts").as_deref(), Some("b1"));
    assert_eq!(hash_in(&store, &s1.id, "d.ts"), None);
    let old: Vec<_> = store
        .snapshot_versions(&s1.id)
        .unwrap()
        .into_iter()
        .map(|f| (f.path, f.content_hash))
        .collect();
    assert_eq!(
        old,
        [
            ("a.ts".into(), "a1".into()),
            ("b.ts".into(), "b1".into()),
            ("c.ts".into(), "c1".into())
        ]
    );
    let old_cov: u64 = store
        .coverage(&s1.id)
        .unwrap()
        .iter()
        .map(|c| c.files)
        .sum();
    assert_eq!(old_cov, 3);
    assert_eq!(
        store
            .snapshot_file(&s1.id, "a.ts")
            .unwrap()
            .unwrap()
            .extraction,
        extraction("a1")
    );
    // Only current versions are in the full-text index.
    assert_eq!(count(&store, "search_current"), 3);

    // A second refresh: the previous state moves on, the older one is gone.
    let s3 = refresh_run(
        &store,
        &repo,
        &s2.id,
        &["a.ts"],
        &[file("a.ts", "a3", Some(extraction("a3")))],
        3,
    )
    .unwrap();
    assert_eq!(count(&store, "snapshot_files"), 3);
    assert_eq!(store.previous_snapshot(&repo).unwrap().unwrap().id, s2.id);
    assert_eq!(hash_in(&store, &s2.id, "a.ts").as_deref(), Some("a2"));
    assert_eq!(paths_of(&store, &s2.id), ["a.ts", "b.ts", "d.ts"]);
    assert!(paths_of(&store, &s1.id).is_empty(), "two refreshes back");
    assert_eq!(hash_in(&store, &s1.id, "a.ts"), None);
    assert_eq!(hash_in(&store, &s3.id, "a.ts").as_deref(), Some("a3"));
    // a1 and c1 were released with the first journal; a2 stays for `previous`.
    let versions: Vec<String> = store
        .conn
        .prepare("SELECT content_hash FROM files ORDER BY content_hash")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(versions, ["a2", "a3", "b1", "d1"]);
    assert_eq!(count(&store, "snapshot_changes"), 2);
    assert_eq!(count(&store, "search_current"), 3);
    let fk: i64 = store
        .conn
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(fk, 0);
}

#[test]
fn a_full_run_after_refreshes_keeps_the_last_state_whole() {
    let (_d, store, repo) = setup();
    let s1 = full_run(
        &store,
        &repo,
        "c1",
        &[
            file("a.ts", "a1", Some(extraction("a1"))),
            file("b.ts", "b1", Some(extraction("b1"))),
        ],
    );
    let s2 = refresh_run(
        &store,
        &repo,
        &s1.id,
        &["a.ts"],
        &[file("a.ts", "a2", Some(extraction("a2")))],
        2,
    )
    .unwrap();
    let s3 = full_run(
        &store,
        &repo,
        "c1",
        &[
            file("a.ts", "a3", Some(extraction("a3"))),
            file("b.ts", "b1", Some(extraction("b1"))),
        ],
    );
    // The refresh's journal is gone; the previous snapshot is whole.
    assert_eq!(count(&store, "snapshot_changes"), 0);
    assert_eq!(store.previous_snapshot(&repo).unwrap().unwrap().id, s2.id);
    assert_eq!(hash_in(&store, &s2.id, "a.ts").as_deref(), Some("a2"));
    assert_eq!(hash_in(&store, &s3.id, "a.ts").as_deref(), Some("a3"));
    // a1 (only the old journal kept it) is dropped.
    assert_eq!(count(&store, "files"), 4 - 1);
    // Two lists remain: the previous (stored under the first run's id) and
    // the new one.
    assert_eq!(count(&store, "snapshot_files"), 4);

    // A refresh of the new list does not touch the previous one.
    let s4 = refresh_run(
        &store,
        &repo,
        &s3.id,
        &["b.ts"],
        &[file("b.ts", "b2", Some(extraction("b2")))],
        2,
    )
    .unwrap();
    assert_eq!(store.previous_snapshot(&repo).unwrap().unwrap().id, s3.id);
    assert_eq!(hash_in(&store, &s3.id, "b.ts").as_deref(), Some("b1"));
    assert_eq!(hash_in(&store, &s4.id, "b.ts").as_deref(), Some("b2"));
    // The list of the first run is stale (nothing points at it any more) but
    // still exact for its own last snapshot, until the next full run drops it.
    assert_eq!(paths_of(&store, &s2.id), ["a.ts", "b.ts"]);
    assert_eq!(hash_in(&store, &s2.id, "a.ts").as_deref(), Some("a2"));
    assert_eq!(count(&store, "search_current"), 2);

    assert_eq!(current_membership(&store), s3.id.to_string());
    // The next full run releases the stale list and keeps the right one.
    let s5 = full_run(
        &store,
        &repo,
        "c1",
        &[
            file("a.ts", "a3", Some(extraction("a3"))),
            file("b.ts", "b2", Some(extraction("b2"))),
        ],
    );
    assert_eq!(store.previous_snapshot(&repo).unwrap().unwrap().id, s4.id);
    assert_eq!(hash_in(&store, &s4.id, "b.ts").as_deref(), Some("b2"));
    assert_eq!(hash_in(&store, &s4.id, "a.ts").as_deref(), Some("a3"));
    assert_eq!(count(&store, "snapshot_files"), 4);
    assert_eq!(paths_of(&store, &s5.id), ["a.ts", "b.ts"]);
    assert!(paths_of(&store, &s2.id).is_empty(), "released");
}

/// A refresh that fails after it has written (or is refused at the start)
/// leaves every table as it was.
#[test]
fn a_failed_refresh_changes_nothing() {
    let (_d, store, repo) = setup();
    let s1 = full_run(
        &store,
        &repo,
        "c1",
        &[
            file("a.ts", "a1", Some(extraction("a1"))),
            file("b.ts", "b1", Some(extraction("b1"))),
        ],
    );
    let ok = refresh_run(
        &store,
        &repo,
        &s1.id,
        &["a.ts"],
        &[file("a.ts", "a2", Some(extraction("a2")))],
        2,
    )
    .unwrap();
    let before = fingerprint(&store);
    let paths = |p: &[&str]| p.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    let new_a = || [file("a.ts", "a3", Some(extraction("a3")))];

    // After all writes: the count check fails at the very end.
    let s = snapshot(&repo, "c1");
    let e = store
        .refresh(&s, &counters(99), &ok.id, &paths(&["a.ts"]), &new_a())
        .unwrap_err();
    assert!(e.to_string().contains("were indexed"), "{e}");
    assert_eq!(fingerprint(&store), before, "count mismatch");

    // After the entries are written: a file that was not asked for.
    let e = store
        .refresh(
            &snapshot(&repo, "c1"),
            &counters(3),
            &ok.id,
            &paths(&["a.ts"]),
            &[
                file("a.ts", "a3", Some(extraction("a3"))),
                file("z.ts", "z1", Some(extraction("z1"))),
            ],
        )
        .unwrap_err();
    assert!(e.to_string().contains("not asked"), "{e}");
    assert_eq!(fingerprint(&store), before, "unrequested path");

    // Refused up front: a base that is no longer current, another commit,
    // another parser version.
    let e = store
        .refresh(
            &snapshot(&repo, "c1"),
            &counters(2),
            &s1.id,
            &paths(&["a.ts"]),
            &new_a(),
        )
        .unwrap_err();
    assert!(e.to_string().contains("no longer current"), "{e}");
    let e = store
        .refresh(
            &snapshot(&repo, "c2"),
            &counters(2),
            &ok.id,
            &paths(&["a.ts"]),
            &new_a(),
        )
        .unwrap_err();
    assert!(e.to_string().contains("commit changed"), "{e}");
    let mut other = snapshot(&repo, "c1");
    other.parser_version = "pv2".into();
    let e = store
        .refresh(&other, &counters(2), &ok.id, &paths(&["a.ts"]), &new_a())
        .unwrap_err();
    assert!(e.to_string().contains("parser version"), "{e}");
    assert_eq!(fingerprint(&store), before, "refused");

    // Failures in the middle of the transaction, injected with triggers: after
    // the list and the files were written (journal insert), and after the new
    // snapshot became current (full-text rows).
    for (table, name) in [
        ("snapshot_changes", "journal"),
        ("search_current", "search"),
    ] {
        store
            .conn
            .execute_batch(&format!(
                "CREATE TRIGGER sabotage BEFORE INSERT ON {table}
                 BEGIN SELECT RAISE(ABORT, 'injected failure'); END;"
            ))
            .unwrap();
        let e = store
            .refresh(
                &snapshot(&repo, "c1"),
                &counters(2),
                &ok.id,
                &paths(&["a.ts"]),
                &new_a(),
            )
            .unwrap_err();
        assert!(e.to_string().contains("injected failure"), "{e}");
        assert_eq!(fingerprint(&store), before, "failure in the {name} step");
        store.conn.execute_batch("DROP TRIGGER sabotage").unwrap();
    }

    // The previous state is still readable, and a good refresh still works.
    assert_eq!(hash_in(&store, &s1.id, "a.ts").as_deref(), Some("a1"));
    refresh_run(&store, &repo, &ok.id, &["a.ts"], &new_a(), 2).unwrap();
}

/// A refresh of an unregistered repository leaves no full-text rows, whether
/// rows were left behind (they are removed) or not (nothing is scanned).
#[test]
fn refresh_of_an_unregistered_repository_keeps_the_full_text_index_empty() {
    let (_d, store, repo) = setup();
    let s1 = full_run(
        &store,
        &repo,
        "c1",
        &[file("a.ts", "a1", Some(extraction("a1")))],
    );
    assert_eq!(count(&store, "search_current"), 1);
    store
        .conn
        .execute("UPDATE repositories SET status = 'unregistered'", [])
        .unwrap();

    // Rows remain: removed.
    let s2 = refresh_run(
        &store,
        &repo,
        &s1.id,
        &["a.ts"],
        &[file("a.ts", "a2", Some(extraction("a2")))],
        1,
    )
    .unwrap();
    assert_eq!(count(&store, "search_current"), 0);
    assert_eq!(count(&store, "file_terms_fts"), 0);

    // No rows: stays empty.
    refresh_run(
        &store,
        &repo,
        &s2.id,
        &["a.ts"],
        &[file("a.ts", "a3", Some(extraction("a3")))],
        1,
    )
    .unwrap();
    assert_eq!(count(&store, "search_current"), 0);
    assert_eq!(count(&store, "file_terms_fts"), 0);
}

/// A path listed twice is refreshed once (the journal's primary key would
/// otherwise reject the second record).
#[test]
fn refresh_takes_a_repeated_path_once() {
    let (_d, store, repo) = setup();
    let s1 = full_run(
        &store,
        &repo,
        "c1",
        &[
            file("a.ts", "a1", Some(extraction("a1"))),
            file("b.ts", "b1", Some(extraction("b1"))),
        ],
    );
    let s2 = refresh_run(
        &store,
        &repo,
        &s1.id,
        &["a.ts", "a.ts"],
        &[file("a.ts", "a2", Some(extraction("a2")))],
        2,
    )
    .unwrap();
    assert_eq!(hash_in(&store, &s2.id, "a.ts").as_deref(), Some("a2"));
    assert_eq!(hash_in(&store, &s2.id, "b.ts").as_deref(), Some("b1"));
    assert_eq!(count(&store, "snapshot_changes"), 2);
}

/// A list is stored under its first snapshot's id: history pruning must not
/// delete that snapshot while later refreshes use the list (the rows would
/// cascade away).
#[test]
fn history_pruning_keeps_the_snapshot_that_owns_a_live_list() {
    let (_d, store, repo) = setup();
    let first = full_run(
        &store,
        &repo,
        "c1",
        &[file("a.ts", "a0", Some(extraction("a0")))],
    );
    let mut base = first.id;
    for n in 1..=(super::SNAPSHOT_HISTORY + 5) {
        let hash = format!("a{n}");
        base = refresh_run(
            &store,
            &repo,
            &base,
            &["a.ts"],
            &[file("a.ts", &hash, Some(extraction(&hash)))],
            1,
        )
        .unwrap()
        .id;
    }
    // History is bounded, the owner of the list is still there, and so are
    // the list's rows.
    assert!(count(&store, "index_snapshots") <= super::SNAPSHOT_HISTORY + 2);
    assert_eq!(count(&store, "snapshot_files"), 1);
    assert_eq!(paths_of(&store, &base), ["a.ts"]);
    let owner: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM index_snapshots WHERE id = ?1",
            [first.id.to_string()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(owner, 1);
    // The files of this list that are not referenced are gone.
    assert_eq!(count(&store, "files"), 2);
}

#[test]
fn maintenance_keeps_what_a_refresh_still_reads() {
    let (dir, store, repo) = setup();
    let db = dir.path().join("b.db");
    let s1 = full_run(
        &store,
        &repo,
        "c1",
        &[
            file("a.ts", "a1", Some(extraction("a1"))),
            file("b.ts", "b1", Some(extraction("b1"))),
        ],
    );
    let s2 = refresh_run(
        &store,
        &repo,
        &s1.id,
        &["a.ts"],
        &[file("a.ts", "a2", Some(extraction("a2")))],
        2,
    )
    .unwrap();
    let before = fingerprint(&store);
    let report = crate::maintenance::maintain(&db, false).unwrap();
    assert_eq!(
        (report.unreferenced_file_versions, report.snapshots),
        (0, 0),
        "{report:?}"
    );
    assert_eq!(fingerprint(&store), before);
    assert_eq!(hash_in(&store, &s1.id, "a.ts").as_deref(), Some("a1"));
    assert_eq!(hash_in(&store, &s2.id, "a.ts").as_deref(), Some("a2"));

    // Released with the repository: lists, journals and versions all go.
    store
        .conn
        .execute(
            "UPDATE repositories SET status = 'unregistered' WHERE id = ?1",
            [repo.as_str()],
        )
        .unwrap();
    let done = crate::maintenance::maintain(&db, false).unwrap();
    assert_eq!(done.unreferenced_file_versions, 3, "{done:?}");
    for table in [
        "files",
        "symbols",
        "snapshot_files",
        "snapshot_changes",
        "index_snapshots",
    ] {
        assert_eq!(count(&store, table), 0, "{table}");
    }
}

/// Files of a snapshot (path, content hash, extraction): what a reader sees.
fn observed(store: &SqliteStore, snap: &Uid) -> Vec<serde_json::Value> {
    store
        .snapshot_paths(snap)
        .unwrap()
        .into_iter()
        .map(|p| {
            let f = store.snapshot_file(snap, &p).unwrap().unwrap();
            serde_json::json!([p, f.content_hash, f.extraction])
        })
        .collect()
}

fn searchable_paths(store: &SqliteStore, repo: &RepositoryId) -> Vec<String> {
    let mut stmt = store
        .conn
        .prepare(
            "SELECT f.path FROM search_current c JOIN files f ON f.id = c.file_id
             WHERE c.repository_id = ?1 ORDER BY f.path",
        )
        .unwrap();
    stmt.query_map([repo.to_string()], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// A targeted refresh (the after-edit path) on a database upgraded from
/// schema 17 gives the same file list, full-text rows and previous state
/// ("changes") as indexing the same final state from scratch.
#[test]
fn a_targeted_refresh_on_a_database_upgraded_from_schema_17_matches_a_fresh_index() {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/databases/schema-v17-sample.db");
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("state/barnhouse.db");
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    std::fs::copy(&fixture, &db).unwrap();
    let upgraded = SqliteStore::open(&db, OpenMode::ExistingOnly).unwrap();
    let backend = RepositoryId::new("backend").unwrap();
    let shared = RepositoryId::new("shared").unwrap();

    // The upgraded database already has a current list for each repository.
    let base = upgraded.current_snapshot(&backend).unwrap().unwrap();
    let shared_before = searchable_paths(&upgraded, &shared);
    let old_paths = upgraded.snapshot_paths(&base.id).unwrap();
    assert!(old_paths.len() >= 2, "{old_paths:?}");
    let parser = base.parser_version.clone();
    let entry = |store: &SqliteStore, snap: &Uid, path: &str, hash: Option<&str>| {
        let f = store.snapshot_file(snap, path).unwrap().unwrap();
        SnapshotEntry::New(IndexedFile {
            path: path.into(),
            language: f.language,
            content_hash: hash.map_or(f.content_hash, str::to_owned),
            size_bytes: f.size_bytes,
            mtime_ns: Some(1),
            status: f.status,
            parser_version: parser.clone(),
            error: f.error,
            extraction: Some(f.extraction),
        })
    };
    let old_entries: Vec<SnapshotEntry> = old_paths
        .iter()
        .map(|p| entry(&upgraded, &base.id, p, None))
        .collect();
    let edited = old_paths[0].clone();
    let removed = old_paths[1].clone();
    let added = "src/added.ts".to_owned();
    let new_edited = entry(&upgraded, &base.id, &edited, Some("edited-hash"));
    let mut new_added = entry(&upgraded, &base.id, &edited, Some("added-hash"));
    if let SnapshotEntry::New(f) = &mut new_added {
        f.path = added.clone();
    }

    // Targeted refresh on the upgraded database.
    let mut refreshed = snapshot(&backend, base.commit_sha.as_deref().unwrap());
    refreshed.parser_version = base.parser_version.clone();
    let total = old_paths.len() as u64;
    upgraded
        .refresh(
            &refreshed,
            &counters(total),
            &base.id,
            &[edited.clone(), removed.clone(), added.clone()],
            &[new_edited.clone(), new_added.clone()],
        )
        .unwrap();

    // The same two states indexed from scratch.
    let (_d, fresh, repo) = setup();
    let old = full_run(&fresh, &repo, "c1", &old_entries);
    let final_entries: Vec<SnapshotEntry> = old_entries
        .iter()
        .filter(|e| matches!(e, SnapshotEntry::New(f) if f.path != removed && f.path != edited))
        .cloned()
        .chain([new_edited, new_added])
        .collect();
    let new = full_run(&fresh, &repo, "c1", &final_entries);

    // Current state: file list, content and full-text rows.
    let up_now = upgraded.current_snapshot(&backend).unwrap().unwrap();
    assert_eq!(up_now.id, refreshed.id);
    assert_eq!(up_now.file_count, final_entries.len() as u64);
    let mut want = old_paths.clone();
    want.retain(|p| *p != removed);
    want.push(added.clone());
    want.sort();
    assert_eq!(upgraded.snapshot_paths(&up_now.id).unwrap(), want);
    assert_eq!(observed(&upgraded, &up_now.id), observed(&fresh, &new.id));
    assert_eq!(
        searchable_paths(&upgraded, &backend),
        searchable_paths(&fresh, &repo)
    );
    // The other repository is untouched.
    assert_eq!(searchable_paths(&upgraded, &shared), shared_before);

    // Previous state (what `changes` compares with): the list before the
    // refresh, equal to the fresh index's previous snapshot.
    let up_prev = upgraded.previous_snapshot(&backend).unwrap().unwrap();
    assert_eq!(up_prev.id, base.id);
    let fresh_prev = fresh.previous_snapshot(&repo).unwrap().unwrap();
    assert_eq!(fresh_prev.id, old.id);
    assert_eq!(
        observed(&upgraded, &up_prev.id),
        observed(&fresh, &fresh_prev.id)
    );
    assert_eq!(
        upgraded.snapshot_paths(&up_prev.id).unwrap(),
        old_paths,
        "the old list is rebuilt from the journal"
    );

    // The upgraded database is healthy afterwards.
    let health = upgraded.health().unwrap();
    assert!(health.integrity_errors.is_empty());
    assert_eq!(health.foreign_key_violations, 0);
}

/// Phase 41g measurement (run on demand:
/// `cargo test -p barnhouse-database --release prune_history_cost -- --ignored --nocapture`).
///
/// Decision rule, written before measuring: add
/// `CREATE INDEX idx_index_jobs_snapshot ON index_jobs (snapshot_id)` only if
/// `prune_history` costs more than 1 ms at 1,000 `index_jobs` rows (median of
/// repeated runs, rolled back each time); otherwise keep the allowlist entry
/// in `migrations.rs` and record the numbers there.
///
/// Shape: one prunable snapshot (with one job) plus `n - 1` other jobs on
/// snapshots that are never pruned (status `running`), so the table has `n`
/// rows and the delete finds exactly one snapshot's job.
#[test]
#[ignore = "measurement, not a check"]
fn prune_history_cost_by_index_jobs_rows() {
    use std::time::Instant;

    fn median_ms(store: &SqliteStore, repo: &str) -> f64 {
        let mut samples = Vec::new();
        for _ in 0..41 {
            let tx = store.write_tx().unwrap();
            let t = Instant::now();
            super::prune_history(&tx, repo, "cur", Some("prev")).unwrap();
            samples.push(t.elapsed().as_secs_f64() * 1000.0);
            tx.rollback().unwrap();
        }
        samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
        samples[samples.len() / 2]
    }

    for n in [10_i64, 1_000, 10_000] {
        let (_d, store, repo) = setup();
        let repo = repo.to_string();
        let snap = |id: &str, status: &str, at: i64| {
            store
                .conn
                .execute(
                    "INSERT INTO index_snapshots (id, repository_id, dirty, status, parser_version, started_at)
                     VALUES (?1, ?2, 0, ?3, 'p', ?4)",
                    rusqlite::params![id, repo, status, format!("2026-01-01T00:00:{at:02}Z")],
                )
                .unwrap();
        };
        let job = |id: String, snapshot: &str| {
            store
                .conn
                .execute(
                    "INSERT INTO index_jobs (id, repository_id, snapshot_id, status, full_rebuild, started_at)
                     VALUES (?1, ?2, ?3, 'complete', 0, '2026-01-01T00:00:00Z')",
                    rusqlite::params![id, repo, snapshot],
                )
                .unwrap();
        };
        // The prunable one is the oldest finished; 20 newer finished ones fill the history window.
        snap("old", "complete", 0);
        job("job-old".into(), "old");
        for i in 0..22 {
            let id = if i == 0 {
                "prev".to_string()
            } else if i == 1 {
                "cur".to_string()
            } else {
                format!("keep{i}")
            };
            snap(&id, "complete", i + 1);
        }
        snap("running", "running", 59);
        for i in 0..(n - 1) {
            job(format!("job{i}"), "running");
        }
        let jobs: i64 = count(&store, "index_jobs");
        let without = median_ms(&store, &repo);
        let plan: Vec<String> = store
            .conn
            .prepare(
                "EXPLAIN QUERY PLAN DELETE FROM index_jobs WHERE snapshot_id IN (
                   SELECT s.id FROM index_snapshots s
                   WHERE s.repository_id = ?1 AND s.id <> ?2 AND s.id IS NOT ?3
                     AND s.status <> 'running'
                     AND s.id NOT IN (SELECT id FROM index_snapshots WHERE repository_id = ?1
                                      ORDER BY started_at DESC, rowid DESC LIMIT ?4)
                     AND NOT EXISTS (SELECT 1 FROM files f WHERE f.snapshot_id = s.id)
                     AND NOT EXISTS (SELECT 1 FROM snapshot_files sf WHERE sf.snapshot_id = s.id))",
            )
            .unwrap()
            .query_map(rusqlite::params![repo, "cur", "prev", 20], |r| {
                r.get::<_, String>(3)
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        store
            .conn
            .execute_batch("CREATE INDEX idx_index_jobs_snapshot ON index_jobs (snapshot_id)")
            .unwrap();
        let with = median_ms(&store, &repo);
        println!(
            "index_jobs={jobs} prune_history median: no index {without:.3} ms, with index {with:.3} ms\n  plan (no index): {plan:?}"
        );
    }
}

fn index_names(store: &SqliteStore) -> Vec<String> {
    let mut names: Vec<String> = store
        .conn
        .prepare(
            "SELECT name FROM sqlite_master
             WHERE type = 'index' AND name IN ('idx_symbol_calls_callee', 'idx_file_imports_stem')",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    names.sort();
    names
}

fn index_sql(store: &SqliteStore, name: &str) -> String {
    let sql: String = store
        .conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'index' AND name = ?1",
            [name],
            |r| r.get(0),
        )
        .unwrap();
    sql.split_whitespace().collect::<Vec<_>>().join(" ")
}

const BOTH_INDEXES: [&str; 2] = ["idx_file_imports_stem", "idx_symbol_calls_callee"];

#[test]
fn bulk_load_builds_the_hook_indexes_after_the_first_index() {
    use barnhouse_domain::ports::SearchStore;
    let (_d, store, repo) = setup();
    let migrated: Vec<String> = BOTH_INDEXES.iter().map(|n| index_sql(&store, n)).collect();

    // A fresh database: dropped for the load, rebuilt afterwards.
    assert!(store.begin_bulk_load().unwrap());
    assert!(index_names(&store).is_empty());
    let s1 = snapshot(&repo, "c1");
    store.begin_snapshot(&s1).unwrap();
    store
        .write_entries(
            &s1,
            &[
                file("src/a.ts", "ha", Some(extraction("a"))),
                file("src/b.ts", "hb", Some(extraction("b"))),
            ],
        )
        .unwrap();
    // Lookups stay correct without the indexes.
    let names = ["save".to_owned()];
    let before = store.current_calls_named(&repo, &names).unwrap();
    store.complete_snapshot(&s1, &counters(2)).unwrap();
    store.end_bulk_load().unwrap();
    assert_eq!(index_names(&store), BOTH_INDEXES);
    // The same definitions as the migration's, and the same answers.
    let rebuilt: Vec<String> = BOTH_INDEXES.iter().map(|n| index_sql(&store, n)).collect();
    assert_eq!(rebuilt, migrated);
    let after = store.current_calls_named(&repo, &names).unwrap();
    assert_eq!(after.len(), 2);
    assert!(before.is_empty(), "nothing is current before completion");
    let dep = ["dep".to_owned()];
    assert_eq!(
        store
            .current_imports_matching(&repo, &[], &dep)
            .unwrap()
            .len(),
        2
    );
    let plan: Vec<String> = store
        .conn
        .prepare("EXPLAIN QUERY PLAN SELECT id FROM file_imports WHERE specifier_stem = 'dep'")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(3))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(
        plan.iter().any(|s| s.contains("idx_file_imports_stem")),
        "{plan:?}"
    );

    // Ending twice is harmless.
    store.end_bulk_load().unwrap();
    assert_eq!(index_names(&store), BOTH_INDEXES);
}

#[test]
fn bulk_load_leaves_a_populated_database_alone_and_heals_missing_indexes() {
    let (_d, store, repo) = setup();
    let s1 = snapshot(&repo, "c1");
    store.begin_snapshot(&s1).unwrap();
    store
        .write_entries(&s1, &[file("src/a.ts", "ha", Some(extraction("a")))])
        .unwrap();
    store.complete_snapshot(&s1, &counters(1)).unwrap();

    // Data exists: nothing is dropped.
    assert!(!store.begin_bulk_load().unwrap());
    assert_eq!(index_names(&store), BOTH_INDEXES);

    // A run that died between begin and end left the indexes missing: the
    // next begin on a populated database rebuilds them.
    store
        .conn
        .execute_batch("DROP INDEX idx_symbol_calls_callee; DROP INDEX idx_file_imports_stem")
        .unwrap();
    assert!(!store.begin_bulk_load().unwrap());
    assert_eq!(index_names(&store), BOTH_INDEXES);
}

#[test]
fn bulk_load_is_skipped_when_another_repository_has_data() {
    let (_d, store, repo) = setup();
    let s1 = snapshot(&repo, "c1");
    store.begin_snapshot(&s1).unwrap();
    store
        .write_entries(&s1, &[file("src/a.ts", "ha", None)])
        .unwrap();
    // Even a markdown-only file means the database is not new.
    assert!(!store.begin_bulk_load().unwrap());
    assert_eq!(index_names(&store), BOTH_INDEXES);
}
