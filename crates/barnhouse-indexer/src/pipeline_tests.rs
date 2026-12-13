use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use barnhouse_database::SqliteStore;
use barnhouse_domain::ports::{IndexStore, OpenMode, RepositoryStore, WorkspaceStore};
use barnhouse_domain::{
    Event, EventType, FileStatus, Language, NewSnapshot, Repository, RepositoryId,
    RepositoryStatus, SnapshotStatus, SymbolKind, Workspace, WorkspaceId, WorkspaceName,
};
use barnhouse_shared::{CancelToken, Timestamp, Uid};

use super::*;

struct Fx {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    db: PathBuf,
    store: SqliteStore,
    repo: RepositoryId,
}

fn fx() -> Fx {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap().join("repo");
    fs::create_dir_all(&root).unwrap();
    let db = tmp.path().join("b.db");
    let store = SqliteStore::open(&db, OpenMode::CreateIfMissing).unwrap();
    let now = Timestamp::now();
    let ws = Workspace {
        id: WorkspaceId::new("w").unwrap(),
        name: WorkspaceName::new("W").unwrap(),
        root_path: tmp.path().to_owned(),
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
                path: root.clone(),
                remote_url: None,
                default_branch: None,
                current_branch: None,
                head_commit: None,
                indexed_commit: None,
                status: RepositoryStatus::Active,
                created_at: now,
                updated_at: now,
                last_inspected_at: None,
            },
            None,
        )
        .unwrap();
    Fx {
        _tmp: tmp,
        root,
        db,
        store,
        repo,
    }
}

fn write(root: &Path, rel: &str, content: &[u8]) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, content).unwrap();
}

/// Move every file's mtime into the past so mtime-based reuse applies.
fn age_files(root: &Path) {
    let old = SystemTime::now() - Duration::from_secs(3600);
    for entry in walk(root) {
        fs::File::options()
            .write(true)
            .open(&entry)
            .unwrap()
            .set_modified(old)
            .unwrap();
    }
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}

fn snap(repo: &RepositoryId) -> NewSnapshot {
    NewSnapshot {
        id: Uid::new(),
        job_id: Uid::new(),
        repository_id: repo.clone(),
        commit_sha: Some("c".into()),
        branch: Some("main".into()),
        dirty: false,
        parser_version: PARSER_VERSION.into(),
        full_rebuild: false,
        started_at: Timestamp::now(),
    }
}

fn opts() -> IndexOptions {
    IndexOptions {
        max_parallel_parsers: 2,
        max_file_size_bytes: 1_000,
        ignore_names: vec!["node_modules".into()],
        full_rebuild: false,
        batch_size: 3,
        ..IndexOptions::default()
    }
}

fn index(f: &Fx, o: &IndexOptions) -> IndexRun {
    index_repository(
        &f.store,
        &f.root,
        &snap(&f.repo),
        o,
        &CancelToken::new(),
        &|_| {},
    )
    .unwrap()
}

fn completed(run: &IndexRun) -> &barnhouse_domain::SnapshotSummary {
    match &run.outcome {
        RunOutcome::Completed(s) => s,
        RunOutcome::Cancelled => panic!("unexpectedly cancelled"),
    }
}

fn seed(root: &Path) {
    write(
        root,
        "src/user.ts",
        b"export class User {\n  name = '';\n  greet() { return 1; }\n}\n",
    );
    write(
        root,
        "src/api.ts",
        b"import { User } from './user';\nexport function list(): User[] { return []; }\n",
    );
    write(
        root,
        "src/legacy.js",
        b"const x = require('./x');\nmodule.exports = x;\n",
    );
    write(root, "README.md", b"# repo\n");
    write(root, "assets/logo.bin", b"\x89PNG\0\0\0binary");
    write(root, "big.ts", &vec![b'a'; 2_000]);
    write(root, ".env", b"TOKEN=secret");
    write(root, "node_modules/dep/index.js", b"module.exports = 1;");
}

#[test]
fn indexes_repository_and_persists_extraction() {
    let f = fx();
    seed(&f.root);
    let run = index(&f, &opts());
    let s = completed(&run);
    assert_eq!(s.status, SnapshotStatus::Complete);
    assert_eq!(s.file_count, 6, "node_modules and .env excluded");
    assert_eq!(run.counters.parsed, 3);
    assert_eq!(run.counters.skipped, 3);
    assert_eq!(run.counters.excluded, 1);
    assert_eq!(run.discovery.excluded_secrets, 1);

    let user = f
        .store
        .snapshot_file(&s.id, "src/user.ts")
        .unwrap()
        .unwrap();
    assert_eq!(user.status, FileStatus::Parsed);
    let names: Vec<_> = user
        .extraction
        .symbols
        .iter()
        .map(|x| x.qualified_name.as_str())
        .collect();
    assert_eq!(names, vec!["User", "User.name", "User.greet"]);
    let api = f.store.snapshot_file(&s.id, "src/api.ts").unwrap().unwrap();
    assert_eq!(api.extraction.imports[0].specifier, "./user");
    assert_eq!(
        f.store
            .snapshot_file(&s.id, "README.md")
            .unwrap()
            .unwrap()
            .status,
        FileStatus::Unsupported
    );
    assert_eq!(
        f.store
            .snapshot_file(&s.id, "assets/logo.bin")
            .unwrap()
            .unwrap()
            .status,
        FileStatus::SkippedBinary
    );
    let big = f.store.snapshot_file(&s.id, "big.ts").unwrap().unwrap();
    assert_eq!(big.status, FileStatus::SkippedLarge);
    assert_eq!(big.content_hash.len(), 64, "large files are still hashed");
    assert!(f.store.snapshot_file(&s.id, ".env").unwrap().is_none());

    let cov = f.store.coverage(&s.id).unwrap();
    let ts = cov
        .iter()
        .find(|c| c.language == Language::TypeScript)
        .unwrap();
    assert_eq!((ts.files, ts.parsed, ts.skipped), (3, 2, 1));
}

#[test]
fn unchanged_files_are_reused_without_reparsing() {
    let f = fx();
    seed(&f.root);
    age_files(&f.root);
    index(&f, &opts());
    let run = index(&f, &opts());
    assert_eq!(run.counters.parsed, 0);
    assert_eq!(run.counters.reused, 6);
    assert_eq!(run.counters.deleted, 0);
}

#[test]
fn recent_mtimes_are_rehashed_but_still_reused() {
    let f = fx();
    seed(&f.root); // mtimes are "now": inside the racy window
    index(&f, &opts());
    let run = index(&f, &opts());
    assert_eq!(run.counters.parsed, 0);
    assert_eq!(run.counters.reused, 6);
}

#[test]
fn modification_is_detected_even_with_same_size_and_mtime() {
    let f = fx();
    seed(&f.root);
    index(&f, &opts());
    // Same length, different content, mtime within the racy window.
    write(
        &f.root,
        "src/user.ts",
        b"export class Usxr {\n  name = '';\n  greet() { return 1; }\n}\n",
    );
    let run = index(&f, &opts());
    assert_eq!(run.counters.parsed, 1);
    let s = completed(&run);
    let user = f
        .store
        .snapshot_file(&s.id, "src/user.ts")
        .unwrap()
        .unwrap();
    assert_eq!(user.extraction.symbols[0].name, "Usxr");
}

#[test]
fn deletions_and_renames() {
    let f = fx();
    seed(&f.root);
    index(&f, &opts());
    fs::remove_file(f.root.join("README.md")).unwrap();
    fs::rename(f.root.join("src/api.ts"), f.root.join("src/routes.ts")).unwrap();
    let run = index(&f, &opts());
    assert_eq!(run.counters.deleted, 2);
    let paths = f.store.snapshot_paths(&completed(&run).id).unwrap();
    assert!(paths.contains(&"src/routes.ts".to_owned()));
    assert!(!paths.contains(&"src/api.ts".to_owned()));
    assert!(!paths.contains(&"README.md".to_owned()));
}

#[test]
fn ignore_rule_changes_take_effect() {
    let f = fx();
    seed(&f.root);
    index(&f, &opts());
    write(&f.root, ".gitignore", b"src/legacy.js\n");
    let run = index(&f, &opts());
    let paths = f.store.snapshot_paths(&completed(&run).id).unwrap();
    assert!(!paths.contains(&"src/legacy.js".to_owned()));
    assert!(paths.contains(&".gitignore".to_owned()));
}

#[test]
fn parser_version_change_forces_reparse() {
    let f = fx();
    seed(&f.root);
    age_files(&f.root);
    index(&f, &opts());
    let conn = rusqlite::Connection::open(&f.db).unwrap();
    conn.execute("UPDATE files SET parser_version = 'old'", [])
        .unwrap();
    drop(conn);
    let run = index(&f, &opts());
    assert_eq!(run.counters.parsed, 3);
    assert_eq!(run.counters.reused, 0);
}

#[test]
fn full_rebuild_ignores_baseline() {
    let f = fx();
    seed(&f.root);
    age_files(&f.root);
    index(&f, &opts());
    let run = index(
        &f,
        &IndexOptions {
            full_rebuild: true,
            ..opts()
        },
    );
    assert_eq!(run.counters.reused, 0);
    assert_eq!(run.counters.parsed, 3);
}

#[test]
fn cancellation_preserves_last_good_snapshot_and_resumes() {
    let f = fx();
    seed(&f.root);
    let first = index(&f, &opts());
    let good = completed(&first).id;

    for i in 0..30 {
        write(
            &f.root,
            &format!("gen/f{i:02}.ts"),
            format!("export const v{i} = {i};\n").as_bytes(),
        );
    }
    let cancel = CancelToken::new();
    let c2 = cancel.clone();
    let run = index_repository(
        &f.store,
        &f.root,
        &snap(&f.repo),
        &IndexOptions {
            batch_size: 2,
            max_parallel_parsers: 1,
            in_place_max_changed: 0,
            ..opts()
        },
        &cancel,
        &move |p| {
            if p.seen >= 4 {
                c2.cancel();
            }
        },
    )
    .unwrap();
    assert_eq!(run.outcome, RunOutcome::Cancelled);
    assert_eq!(f.store.current_snapshot(&f.repo).unwrap().unwrap().id, good);
    assert_eq!(
        f.store.latest_snapshot(&f.repo).unwrap().unwrap().status,
        SnapshotStatus::Cancelled
    );

    // Resume: everything indexed before cancellation is reused (by a full
    // run; an in-place walk starts from the current list alone).
    let resumed = index(
        &f,
        &IndexOptions {
            in_place_max_changed: 0,
            ..opts()
        },
    );
    let s = completed(&resumed);
    assert_eq!(s.file_count, 36);
    assert!(
        resumed.counters.parsed < 30,
        "work from the cancelled run is reused"
    );
    let generated = f.store.snapshot_file(&s.id, "gen/f29.ts").unwrap().unwrap();
    assert_eq!(generated.extraction.symbols[0].kind, SymbolKind::Constant);
}

#[test]
fn syntax_errors_are_recorded_not_fatal() {
    let f = fx();
    write(&f.root, "bad.ts", b"export function ok() {}\nclass {{{\n");
    let run = index(&f, &opts());
    let s = completed(&run);
    let bad = f.store.snapshot_file(&s.id, "bad.ts").unwrap().unwrap();
    assert_eq!(bad.status, FileStatus::ParsedWithErrors);
    assert!(bad.extraction.error_count > 0);
    let cov = f.store.coverage(&s.id).unwrap();
    assert_eq!(cov[0].with_errors, 1);
}

#[test]
fn missing_root_is_an_error_and_leaves_no_snapshot() {
    let f = fx();
    fs::remove_dir_all(&f.root).unwrap();
    let err = index_repository(
        &f.store,
        &f.root,
        &snap(&f.repo),
        &opts(),
        &CancelToken::new(),
        &|_| {},
    )
    .unwrap_err();
    assert!(matches!(err, IndexError::RootMissing { .. }));
    assert!(f.store.latest_snapshot(&f.repo).unwrap().is_none());
}

#[test]
fn single_worker_produces_same_result() {
    let f = fx();
    seed(&f.root);
    let run = index(
        &f,
        &IndexOptions {
            max_parallel_parsers: 1,
            batch_size: 1,
            ..opts()
        },
    );
    assert_eq!(completed(&run).file_count, 6);
}

fn refresh(f: &Fx, paths: &[&str]) -> RefreshRun {
    let paths: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
    refresh_paths(
        &f.store,
        &f.root,
        &snap(&f.repo),
        &opts(),
        &paths,
        &CancelToken::new(),
    )
    .unwrap()
}

fn symbols_of(f: &Fx, path: &str) -> Vec<String> {
    let cur = f.store.current_snapshot(&f.repo).unwrap().unwrap();
    f.store
        .snapshot_file(&cur.id, path)
        .unwrap()
        .map(|s| s.extraction.symbols.into_iter().map(|s| s.name).collect())
        .unwrap_or_default()
}

#[test]
fn refresh_reparses_only_requested_paths() {
    let f = fx();
    write(&f.root, "a.ts", b"export function one() {}\n");
    write(&f.root, "b.ts", b"export function two() {}\n");
    write(&f.root, "gone.ts", b"export function gone() {}\n");
    index(&f, &opts());
    // An unrequested change is not picked up; requested ones are.
    write(&f.root, "a.ts", b"export function uno() {}\n");
    write(&f.root, "b.ts", b"export function dos() {}\n");
    write(&f.root, "new.ts", b"export function nuevo() {}\n");
    fs::remove_file(f.root.join("gone.ts")).unwrap();
    let run = refresh(
        &f,
        &["b.ts", "new.ts", "gone.ts", "../escape.ts", "/abs.ts"],
    );
    assert!(matches!(run.outcome, RunOutcome::Completed(_)));
    assert_eq!(run.refreshed, vec!["b.ts", "new.ts"]);
    assert_eq!(run.removed, vec!["gone.ts"]);
    assert_eq!(run.rejected, vec!["../escape.ts", "/abs.ts"]);
    assert_eq!(
        (
            run.counters.parsed,
            run.counters.reused,
            run.counters.deleted
        ),
        (2, 1, 1)
    );
    assert_eq!(symbols_of(&f, "a.ts"), vec!["one"]);
    assert_eq!(symbols_of(&f, "b.ts"), vec!["dos"]);
    assert_eq!(symbols_of(&f, "new.ts"), vec!["nuevo"]);
    let cur = f.store.current_snapshot(&f.repo).unwrap().unwrap();
    assert_eq!(
        f.store.snapshot_paths(&cur.id).unwrap(),
        vec!["a.ts", "b.ts", "new.ts"]
    );
}

#[test]
fn refresh_applies_discovery_rules_to_requested_paths() {
    let f = fx();
    write(&f.root, ".gitignore", b"dist/\n");
    write(&f.root, "a.ts", b"export const a = 1;\n");
    index(&f, &opts());
    write(&f.root, "dist/out.ts", b"export const o = 1;\n");
    write(&f.root, "node_modules/p/i.ts", b"export const p = 1;\n");
    write(&f.root, ".env", b"TOKEN=1\n");
    let run = refresh(&f, &["dist/out.ts", "node_modules/p/i.ts", ".env"]);
    assert!(run.refreshed.is_empty());
    assert_eq!(run.counters.deleted, 0);
    let cur = f.store.current_snapshot(&f.repo).unwrap().unwrap();
    assert_eq!(
        f.store.snapshot_paths(&cur.id).unwrap(),
        vec![".gitignore", "a.ts"]
    );
}

#[test]
fn refresh_unchanged_file_reuses_its_version() {
    let f = fx();
    write(&f.root, "a.ts", b"export const a = 1;\n");
    index(&f, &opts());
    let run = refresh(&f, &["a.ts"]);
    assert_eq!((run.counters.parsed, run.counters.reused), (0, 1));
}

#[test]
fn refresh_without_a_snapshot_or_when_cancelled_keeps_current() {
    let f = fx();
    write(&f.root, "a.ts", b"export function one() {}\n");
    let err = refresh_paths(
        &f.store,
        &f.root,
        &snap(&f.repo),
        &opts(),
        &["a.ts".into()],
        &CancelToken::new(),
    )
    .unwrap_err();
    assert!(matches!(err, IndexError::NoCurrentSnapshot));
    index(&f, &opts());
    let before = f.store.current_snapshot(&f.repo).unwrap().unwrap();
    write(&f.root, "a.ts", b"export function uno() {}\n");
    let cancel = CancelToken::new();
    cancel.cancel();
    let run = refresh_paths(
        &f.store,
        &f.root,
        &snap(&f.repo),
        &opts(),
        &["a.ts".into()],
        &cancel,
    )
    .unwrap();
    assert_eq!(run.outcome, RunOutcome::Cancelled);
    assert_eq!(
        f.store.current_snapshot(&f.repo).unwrap().unwrap().id,
        before.id
    );
    assert_eq!(symbols_of(&f, "a.ts"), vec!["one"]);
}

/// Everything a reader can see of the current index, without row ids.
fn dump(f: &Fx) -> Vec<String> {
    let db = rusqlite::Connection::open(&f.db).unwrap();
    let cur = f.store.current_snapshot(&f.repo).unwrap().unwrap();
    let mut out = vec![format!(
        "files {} symbols {}",
        cur.file_count, cur.symbol_count
    )];
    for path in f.store.snapshot_paths(&cur.id).unwrap() {
        let file = f.store.snapshot_file(&cur.id, &path).unwrap().unwrap();
        out.push(format!("{file:?}"));
    }
    // Contentless FTS rows cannot be read back: join them to their owners
    // and compare what each term matches, with its rank.
    let mut query = |label: &str, sql: &str, term: &str| {
        let mut stmt = db.prepare(sql).unwrap();
        let rows = stmt
            .query_map([term], |r| r.get::<_, String>(0))
            .unwrap()
            .map(Result::unwrap);
        out.extend(rows.map(|r| format!("{label} {term}: {r}")));
    };
    for term in ["alpha", "beta", "gamma", "delta", "ts"] {
        query(
            "terms",
            "SELECT f.path || ' ' || printf('%.9f', bm25(file_terms_fts))
             FROM file_terms_fts JOIN files f ON f.id = file_terms_fts.rowid
             WHERE file_terms_fts MATCH ?1 ORDER BY 1",
            term,
        );
    }
    for term in ["alpha", "beta", "gamma", "delta", ".ts"] {
        let phrase = format!("\"{term}\"");
        query(
            "paths",
            "SELECT f.path || ' ' || printf('%.9f', bm25(paths_search_fts))
             FROM paths_search_fts JOIN files f ON f.id = paths_search_fts.rowid
             WHERE paths_search_fts MATCH ?1 ORDER BY 1",
            &phrase,
        );
        query(
            "symbols",
            "SELECT y.qualified_name || ' ' || printf('%.9f', bm25(symbols_search_fts))
             FROM symbols_search_fts JOIN symbols y ON y.id = symbols_search_fts.rowid
             WHERE symbols_search_fts MATCH ?1 ORDER BY 1",
            &phrase,
        );
    }
    // No row without an owner, and no owner kept without a reference (the
    // last refresh's journal is a reference: it keeps what that refresh
    // removed for the previous snapshot).
    for (label, sql) in [
        ("terms rows", "SELECT COUNT(*) FROM file_terms_fts"),
        ("path rows", "SELECT COUNT(*) FROM paths_search_fts"),
        ("symbol rows", "SELECT COUNT(*) FROM symbols_search_fts"),
        ("current rows", "SELECT COUNT(*) FROM search_current"),
        (
            "orphans",
            "SELECT COUNT(*) FROM files f
             WHERE NOT EXISTS (SELECT 1 FROM snapshot_files s WHERE s.file_id = f.id)
               AND NOT EXISTS (SELECT 1 FROM snapshot_changes c WHERE c.file_id = f.id)",
        ),
    ] {
        let n: i64 = db.query_row(sql, [], |r| r.get(0)).unwrap();
        out.push(format!("{label}: {n}"));
    }
    out
}

#[test]
fn a_refreshed_index_matches_a_fresh_one() {
    let patched = fx();
    let one = b"export function alpha() { beta(); }\n".as_slice();
    write(&patched.root, "alpha.ts", one);
    write(&patched.root, "beta.ts", b"export function beta() {}\n");
    write(&patched.root, "gone.ts", b"export function gamma() {}\n");
    write(&patched.root, "same.ts", b"export const delta = 1;\n");
    index(&patched, &opts());
    // Change, revert (an older version becomes current again), change
    // again, add and delete, one refresh at a time.
    let two = b"export class Gamma { delta() { alpha(); } }\n".as_slice();
    for content in [two, one, two] {
        write(&patched.root, "alpha.ts", content);
        refresh(&patched, &["alpha.ts", "same.ts"]);
    }
    write(
        &patched.root,
        "new/delta.ts",
        b"export function delta() {}\n",
    );
    refresh(&patched, &["new/delta.ts"]);
    fs::remove_file(patched.root.join("gone.ts")).unwrap();
    refresh(&patched, &["gone.ts"]);
    for body in ["alpha", "beta", "gamma"] {
        let text = format!("export function {body}() {{}}\n");
        write(&patched.root, "beta.ts", text.as_bytes());
        refresh(&patched, &["beta.ts"]);
    }

    let fresh = fx();
    write(&fresh.root, "alpha.ts", two);
    write(&fresh.root, "beta.ts", b"export function gamma() {}\n");
    write(&fresh.root, "same.ts", b"export const delta = 1;\n");
    write(&fresh.root, "new/delta.ts", b"export function delta() {}\n");
    index(&fresh, &opts());

    assert_eq!(dump(&patched), dump(&fresh));
    assert!(dump(&patched).contains(&"orphans: 0".to_owned()));
    // The journal is one refresh deep: only beta.ts's last edit is in it.
    let db = rusqlite::Connection::open(&patched.db).unwrap();
    let journal: Vec<(String, String)> = db
        .prepare(
            "SELECT c.op, f.path FROM snapshot_changes c JOIN files f ON f.id = c.file_id
             ORDER BY c.op, f.path",
        )
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        journal,
        vec![
            ("added".to_owned(), "beta.ts".to_owned()),
            ("removed".to_owned(), "beta.ts".to_owned())
        ]
    );
}

// --- Full walks that change the file list in place (ADR 0062) ---

fn raw(f: &Fx) -> rusqlite::Connection {
    rusqlite::Connection::open_with_flags(&f.db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap()
}

/// Whether the current snapshot changed the previous one's list in place.
fn in_place(f: &Fx) -> bool {
    raw(f)
        .query_row(
            "SELECT s.refreshed_from IS NOT NULL FROM index_snapshots s
             JOIN repositories r ON r.current_snapshot_id = s.id",
            [],
            |r| r.get(0),
        )
        .unwrap()
}

fn unverified(f: &Fx) -> i64 {
    raw(f)
        .query_row(
            "SELECT COUNT(*) FROM snapshot_files sf JOIN repositories r
               ON sf.snapshot_id = r.current_membership_id WHERE sf.unverified = 1",
            [],
            |r| r.get(0),
        )
        .unwrap()
}

/// Everything a reader sees of the current snapshot, and its previous one.
fn observed(f: &Fx) -> serde_json::Value {
    let cur = f.store.current_snapshot(&f.repo).unwrap().unwrap();
    let files = |id: &Uid| -> Vec<serde_json::Value> {
        f.store
            .snapshot_paths(id)
            .unwrap()
            .into_iter()
            .map(|p| {
                let s = f.store.snapshot_file(id, &p).unwrap().unwrap();
                serde_json::json!([p, s.content_hash, s.extraction])
            })
            .collect()
    };
    let conn = raw(f);
    let mut stmt = conn
        .prepare(
            "SELECT f.path FROM search_current c JOIN files f ON f.id = c.file_id
             ORDER BY f.path",
        )
        .unwrap();
    let searchable: Vec<String> = stmt
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let previous = f
        .store
        .previous_snapshot(&f.repo)
        .unwrap()
        .map(|p| files(&p.id));
    serde_json::json!({
        "files": cur.file_count, "symbols": cur.symbol_count,
        "list": files(&cur.id), "searchable": searchable, "previous": previous,
    })
}

/// State A, then state B on top of it (`limit` is the in-place threshold).
fn a_then_b(limit: usize) -> Fx {
    let f = fx();
    seed(&f.root);
    write(&f.root, "keep.ts", b"export const keep = 1;\n");
    write(&f.root, "edit.ts", b"export function before() {}\n");
    write(&f.root, "old.ts", b"export function old() {}\n");
    age_files(&f.root);
    let o = IndexOptions {
        in_place_max_changed: limit,
        ..opts()
    };
    index(&f, &o);
    write(
        &f.root,
        "edit.ts",
        b"export function after() { return 2; }\n",
    );
    write(&f.root, "new.ts", b"export function fresh() {}\n");
    fs::remove_file(f.root.join("old.ts")).unwrap();
    index(&f, &o);
    f
}

#[test]
fn an_in_place_walk_gives_what_a_full_run_and_a_fresh_index_give() {
    let in_place_run = a_then_b(IndexOptions::default().in_place_max_changed);
    assert!(
        in_place(&in_place_run),
        "the walk changed the list in place"
    );
    let full_run = a_then_b(0);
    assert!(!in_place(&full_run), "a limit of 0 writes a new list");

    let fresh = fx();
    seed(&fresh.root);
    write(&fresh.root, "keep.ts", b"export const keep = 1;\n");
    write(
        &fresh.root,
        "edit.ts",
        b"export function after() { return 2; }\n",
    );
    write(&fresh.root, "new.ts", b"export function fresh() {}\n");
    index(&fresh, &opts());

    let got = observed(&in_place_run);
    assert_eq!(
        got["previous"].as_array().map(Vec::len),
        Some(f_paths(&full_run))
    );
    assert_eq!(got, observed(&full_run));
    let (mut a, mut b) = (got.clone(), observed(&fresh));
    // A fresh index has no previous snapshot to compare.
    a["previous"] = serde_json::Value::Null;
    b["previous"] = serde_json::Value::Null;
    assert_eq!(a, b);
}

fn f_paths(f: &Fx) -> usize {
    let prev = f.store.previous_snapshot(&f.repo).unwrap().unwrap();
    f.store.snapshot_paths(&prev.id).unwrap().len()
}

#[test]
fn an_in_place_walk_counts_what_it_read_and_what_it_left() {
    let f = a_then_b(IndexOptions::default().in_place_max_changed);
    let before = f
        .store
        .current_snapshot(&f.repo)
        .unwrap()
        .unwrap()
        .file_count;
    let run = index(&f, &opts());
    assert_eq!((run.counters.parsed, run.counters.deleted), (0, 0));
    assert_eq!(run.counters.seen, before);
    assert_eq!(completed(&run).file_count, before);
}

#[test]
fn an_in_place_walk_may_describe_another_commit() {
    let f = fx();
    seed(&f.root);
    age_files(&f.root);
    index(&f, &opts());
    write(&f.root, "next.ts", b"export const next = 1;\n");
    let mut s = snap(&f.repo);
    s.commit_sha = Some("d".into());
    let run =
        index_repository(&f.store, &f.root, &s, &opts(), &CancelToken::new(), &|_| {}).unwrap();
    assert!(in_place(&f));
    assert_eq!(completed(&run).commit_sha.as_deref(), Some("d"));
    let current = f.store.current_snapshot(&f.repo).unwrap().unwrap();
    assert_eq!(current.commit_sha.as_deref(), Some("d"));
    assert!(
        f.store
            .snapshot_file(&current.id, "next.ts")
            .unwrap()
            .is_some()
    );
}

#[test]
fn an_in_place_walk_marks_files_git_now_vouches_for() {
    let f = fx();
    seed(&f.root);
    age_files(&f.root);
    index(&f, &opts());
    let all = unverified(&f);
    assert!(
        all > 0,
        "a run without Git's answer leaves every file unverified"
    );
    let paths = f
        .store
        .snapshot_paths(&f.store.current_snapshot(&f.repo).unwrap().unwrap().id);
    let verifiable = Verifiable {
        paths: paths
            .unwrap()
            .into_iter()
            .filter(|p| p != "src/user.ts")
            .collect(),
        taken_ns: unix_nanos_now(),
    };
    let o = IndexOptions {
        verifiable: Some(Arc::new(verifiable)),
        ..opts()
    };
    let run = index(&f, &o);
    assert!(in_place(&f));
    assert_eq!(run.counters.parsed, 0);
    assert_eq!(unverified(&f), 1, "only the file Git did not vouch for");
}

#[test]
fn a_walk_that_must_read_many_files_writes_a_new_list() {
    let f = fx();
    seed(&f.root);
    age_files(&f.root);
    let o = IndexOptions {
        in_place_max_changed: 2,
        ..opts()
    };
    index(&f, &o);
    for i in 0..5 {
        write(&f.root, &format!("many/f{i}.ts"), b"export const v = 1;\n");
    }
    let run = index(&f, &o);
    assert!(!in_place(&f));
    assert_eq!(run.counters.parsed, 5);
    assert_eq!(completed(&run).file_count, 11);
}

#[test]
fn a_cancelled_in_place_walk_keeps_the_current_snapshot() {
    let f = fx();
    seed(&f.root);
    age_files(&f.root);
    let good = completed(&index(&f, &opts())).id;
    write(&f.root, "late.ts", b"export const late = 1;\n");
    let cancel = CancelToken::new();
    cancel.cancel();
    let run =
        index_repository(&f.store, &f.root, &snap(&f.repo), &opts(), &cancel, &|_| {}).unwrap();
    assert_eq!(run.outcome, RunOutcome::Cancelled);
    assert_eq!(f.store.current_snapshot(&f.repo).unwrap().unwrap().id, good);
}
