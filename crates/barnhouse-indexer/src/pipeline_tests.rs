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

    // Resume: everything indexed before cancellation is reused.
    let resumed = index(&f, &opts());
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
