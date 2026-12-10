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
}
