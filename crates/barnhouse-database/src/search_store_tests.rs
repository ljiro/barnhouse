use std::path::PathBuf;

use barnhouse_domain::ports::{IndexStore, OpenMode, RepositoryStore, SearchStore, WorkspaceStore};
use barnhouse_domain::search::StoreSearch;
use barnhouse_domain::{
    Event, EventType, ExtractedApiCall, ExtractedImport, ExtractedSymbol, Extraction,
    ExtractionMethod, FileStatus, ImportKind, IndexCounters, IndexedFile, Language, NewSnapshot,
    Repository, RepositoryId, RepositoryStatus, SnapshotEntry, SymbolKind, Workspace, WorkspaceId,
    WorkspaceName,
};
use barnhouse_shared::{Timestamp, Uid};

use crate::SqliteStore;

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
            .upsert_repository(
                &Repository {
                    id: RepositoryId::new(id).unwrap(),
                    workspace_id: ws.id.clone(),
                    name: id.into(),
                    path: PathBuf::from(format!("/w/{id}")),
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
    }
    (dir, store)
}

fn sym(id: u32, parent: Option<u32>, name: &str, q: &str, kind: SymbolKind) -> ExtractedSymbol {
    ExtractedSymbol {
        local_id: id,
        parent,
        name: name.into(),
        qualified_name: q.into(),
        kind,
        start_line: id + 1,
        end_line: id + 3,
        signature: Some(format!("{name}()")),
        content_hash: format!("h{id}"),
        method: ExtractionMethod::Syntactic,
        confidence: 1.0,
        metadata: serde_json::Value::Null,
    }
}

fn file(path: &str, hash: &str, symbols: Vec<ExtractedSymbol>, imports: &[&str]) -> SnapshotEntry {
    let first_call = symbols.first().map(|s| barnhouse_domain::ExtractedCall {
        caller: Some(s.local_id),
        name: "helper".into(),
        receiver: None,
        line: s.start_line,
    });
    SnapshotEntry::New(IndexedFile {
        path: path.into(),
        language: Language::TypeScript,
        content_hash: hash.into(),
        size_bytes: 1,
        mtime_ns: None,
        status: FileStatus::Parsed,
        parser_version: "pv".into(),
        error: None,
        extraction: Some(Extraction {
            symbols,
            imports: imports
                .iter()
                .map(|s| ExtractedImport {
                    specifier: (*s).into(),
                    kind: ImportKind::Static,
                    type_only: false,
                    bindings: vec![],
                    line: 1,
                    method: ExtractionMethod::Syntactic,
                    confidence: 1.0,
                })
                .collect(),
            exports: vec![],
            api_calls: vec![ExtractedApiCall {
                http_method: "GET".into(),
                pattern: "/api/users/{}".into(),
                client: "fetch".into(),
                line: 2,
                method: ExtractionMethod::Heuristic,
                confidence: 0.5,
            }],
            error_count: 0,
            terms: format!("{} shared words", hash),
            calls: first_call.into_iter().collect(),
        }),
    })
}

fn index(store: &SqliteStore, repo: &str, entries: Vec<SnapshotEntry>) -> Uid {
    let s = NewSnapshot {
        id: Uid::new(),
        job_id: Uid::new(),
        repository_id: RepositoryId::new(repo).unwrap(),
        commit_sha: Some("c1".into()),
        branch: Some("main".into()),
        dirty: false,
        parser_version: "pv".into(),
        full_rebuild: false,
        started_at: Timestamp::now(),
    };
    store.begin_snapshot(&s).unwrap();
    let n = entries.len() as u64;
    store.write_entries(&s, &entries).unwrap();
    store
        .complete_snapshot(
            &s,
            &IndexCounters {
                seen: n,
                ..IndexCounters::default()
            },
        )
        .unwrap();
    s.id
}

fn seed(store: &SqliteStore) {
    index(
        store,
        "backend",
        vec![
            file(
                "src/users/service.ts",
                "a",
                vec![
                    sym(0, None, "UserService", "UserService", SymbolKind::Class),
                    sym(
                        1,
                        Some(0),
                        "findUser",
                        "UserService.findUser",
                        SymbolKind::Method,
                    ),
                ],
                &["./repo"],
            ),
            file(
                "src/users/repo.ts",
                "b",
                vec![sym(0, None, "User", "User", SymbolKind::Interface)],
                &[],
            ),
        ],
    );
    index(
        store,
        "frontend",
        vec![file(
            "src/api/users.ts",
            "c",
            vec![sym(
                0,
                None,
                "fetchUserById",
                "fetchUserById",
                SymbolKind::Function,
            )],
            &["../http"],
        )],
    );
}

fn q(text: &str) -> StoreSearch {
    StoreSearch {
        terms: text.split_whitespace().map(str::to_owned).collect(),
        exact: text.into(),
        limit: 50,
        ..StoreSearch::default()
    }
}

fn names(hits: &[barnhouse_domain::search::SymbolHit]) -> Vec<&str> {
    hits.iter().map(|h| h.qualified_name.as_str()).collect()
}

#[test]
fn substring_search_ranks_exact_names_first() {
    let (_d, store) = store();
    seed(&store);
    let hits = store.search_symbols(&q("user")).unwrap();
    let found = names(&hits);
    assert_eq!(found[0], "User", "exact name match first: {found:?}");
    for expected in ["UserService", "UserService.findUser", "fetchUserById"] {
        assert!(
            found.contains(&expected),
            "{expected} missing from {found:?}"
        );
    }
    let h = &hits[0];
    assert_eq!(h.snapshot.repository_id.as_str(), "backend");
    assert_eq!(h.path, "src/users/repo.ts");
    assert_eq!(h.snapshot.commit_sha.as_deref(), Some("c1"));
}

#[test]
fn filters_by_kind_repository_language_and_path() {
    let (_d, store) = store();
    seed(&store);
    let mut query = q("user");
    query.kinds = vec![SymbolKind::Function];
    assert_eq!(
        names(&store.search_symbols(&query).unwrap()),
        vec!["fetchUserById"]
    );

    let mut query = q("user");
    query.repositories = vec![RepositoryId::new("frontend").unwrap()];
    assert_eq!(
        names(&store.search_symbols(&query).unwrap()),
        vec!["fetchUserById"]
    );

    let mut query = q("user");
    query.path_prefix = Some("src/users/repo".into());
    assert_eq!(names(&store.search_symbols(&query).unwrap()), vec!["User"]);

    let mut query = q("user");
    query.languages = vec![Language::Python];
    assert!(store.search_symbols(&query).unwrap().is_empty());
}

#[test]
fn equal_symbol_hits_are_ordered_by_location_not_insertion() {
    // Same name everywhere, so hits tie on everything but the tie-breaker.
    let entries = |reversed: bool| {
        let handle = |line: u32| sym(line, None, "handle", "handle", SymbolKind::Function);
        let mut out: Vec<SnapshotEntry> = ["src/a.ts", "src/b.ts", "src/c.ts"]
            .iter()
            .map(|p| {
                let mut syms = vec![handle(0), handle(4)];
                if reversed {
                    syms.reverse();
                }
                file(p, p, syms, &[])
            })
            .collect();
        if reversed {
            out.reverse();
        }
        out
    };
    let order = |reversed: bool| {
        let (_d, store) = store();
        index(&store, "backend", entries(reversed));
        store
            .search_symbols(&q("handle"))
            .unwrap()
            .into_iter()
            .map(|h| (h.path, h.start_line))
            .collect::<Vec<_>>()
    };
    let forward = order(false);
    assert_eq!(forward, order(true));
    let expected: Vec<(String, u32)> = ["src/a.ts", "src/b.ts", "src/c.ts"]
        .iter()
        .flat_map(|p| [((*p).to_owned(), 1), ((*p).to_owned(), 5)])
        .collect();
    assert_eq!(forward, expected);
}

#[test]
fn multiple_terms_short_terms_and_paging() {
    let (_d, store) = store();
    seed(&store);
    assert_eq!(
        names(&store.search_symbols(&q("user find")).unwrap()),
        vec!["UserService.findUser"]
    );
    // Terms shorter than three characters fall back to substring matching.
    let hits = store.search_symbols(&q("By")).unwrap();
    assert_eq!(names(&hits), vec!["fetchUserById"]);

    let mut page = q("user");
    page.limit = 2;
    let first = store.search_symbols(&page).unwrap();
    page.offset = 2;
    let second = store.search_symbols(&page).unwrap();
    assert_eq!(first.len(), 2);
    assert!(second.iter().all(|h| !first.contains(h)));
}

#[test]
fn fts_syntax_cannot_be_injected() {
    let (_d, store) = store();
    seed(&store);
    for hostile in [
        "\"",
        "user\" OR \"",
        "NEAR(user",
        "*",
        "user)",
        "-user",
        "^user",
    ] {
        let r = store.search_symbols(&q(hostile));
        assert!(r.is_ok(), "{hostile}: {r:?}");
    }
    assert!(
        store
            .search_symbols(&q("user\" OR \"x"))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn only_current_snapshots_are_searched_and_fts_stays_consistent() {
    let (_d, store) = store();
    seed(&store);
    // backend: remove repo.ts and rename the class.
    index(
        &store,
        "backend",
        vec![file(
            "src/users/service.ts",
            "a2",
            vec![sym(
                0,
                None,
                "AccountService",
                "AccountService",
                SymbolKind::Class,
            )],
            &[],
        )],
    );
    let found = names(&store.search_symbols(&q("user")).unwrap()).join(",");
    assert!(!found.contains("UserService"), "{found}");
    assert!(!found.contains("User,") && found != "User", "{found}");
    assert_eq!(
        names(&store.search_symbols(&q("account")).unwrap()),
        vec!["AccountService"]
    );
    // A third snapshot prunes the first; FTS must not hold dangling rows.
    index(&store, "backend", vec![file("src/x.ts", "x", vec![], &[])]);
    for table in ["symbols_search_fts", "paths_search_fts", "file_terms_fts"] {
        store
            .conn
            .execute(
                &format!("INSERT INTO {table} ({table}) VALUES ('integrity-check')"),
                [],
            )
            .unwrap_or_else(|e| panic!("{table}: {e}"));
    }
    assert_fts_rows_are_current(&store);
}

fn count(store: &SqliteStore, sql: &str) -> i64 {
    store.conn.query_row(sql, [], |r| r.get(0)).unwrap()
}

/// Each full-text table holds one row per current file version (or symbol).
fn assert_fts_rows_are_current(store: &SqliteStore) {
    let current_files = "SELECT f.id FROM files f JOIN snapshot_files sf ON sf.file_id = f.id
         JOIN repositories r ON r.current_membership_id = sf.snapshot_id";
    let files = count(store, &format!("SELECT COUNT(*) FROM ({current_files})"));
    let symbols = count(
        store,
        &format!("SELECT COUNT(*) FROM symbols WHERE file_id IN ({current_files})"),
    );
    assert!(count(store, "SELECT COUNT(*) FROM files") >= files);
    for (table, expected) in [
        ("file_terms_fts", files),
        ("paths_search_fts", files),
        ("search_current", files),
        ("symbols_search_fts", symbols),
    ] {
        assert_eq!(
            count(store, &format!("SELECT COUNT(*) FROM {table}")),
            expected,
            "{table}"
        );
    }
    // The rows are those of current versions, not just as many.
    for (table, ids) in [
        ("file_terms_fts", current_files.to_owned()),
        ("paths_search_fts", current_files.to_owned()),
        (
            "symbols_search_fts",
            format!("SELECT id FROM symbols WHERE file_id IN ({current_files})"),
        ),
    ] {
        let stray = count(
            store,
            &format!("SELECT COUNT(*) FROM {table} WHERE rowid NOT IN ({ids})"),
        );
        assert_eq!(stray, 0, "{table}");
    }
}

/// Every search result of a store, with exact content scores and without
/// store-specific ids (snapshot ids, row ids).
#[allow(clippy::type_complexity)]
fn search_results(
    store: &SqliteStore,
) -> (
    Vec<(String, String, f64)>,
    Vec<(String, String, String, u32)>,
    Vec<(String, String)>,
) {
    use barnhouse_domain::search::ContentQuery;
    let mut content = Vec::new();
    let mut symbols = Vec::new();
    let mut files = Vec::new();
    for text in ["user", "service", "stack parse", "words", "account find"] {
        let terms: Vec<String> = text.split_whitespace().map(str::to_owned).collect();
        for h in store
            .search_content(&ContentQuery {
                terms: terms.clone(),
                repositories: vec![],
                limit: 50,
            })
            .unwrap()
        {
            let repo = h.file.snapshot.repository_id.as_str().to_owned();
            content.push((repo, h.file.path, h.score));
        }
        for h in store.search_symbols(&q(text)).unwrap() {
            let repo = h.snapshot.repository_id.as_str().to_owned();
            symbols.push((repo, h.path, h.qualified_name, h.start_line));
        }
        for h in store.search_files(&q(text)).unwrap() {
            files.push((h.snapshot.repository_id.as_str().to_owned(), h.path));
        }
    }
    (content, symbols, files)
}

#[test]
fn incremental_and_fresh_indexes_search_identically() {
    let with_terms = |path: &str, hash: &str, syms: Vec<ExtractedSymbol>, terms: &str| {
        let mut entry = file(path, hash, syms, &[]);
        if let SnapshotEntry::New(f) = &mut entry {
            f.extraction.as_mut().unwrap().terms = terms.into();
        }
        entry
    };
    let service = |hash: &str, edited: bool| {
        let mut syms = vec![
            sym(0, None, "UserService", "UserService", SymbolKind::Class),
            sym(
                1,
                Some(0),
                "findUser",
                "UserService.findUser",
                SymbolKind::Method,
            ),
        ];
        let mut terms = "user service find stack".to_owned();
        if edited {
            syms.push(sym(
                2,
                Some(0),
                "parseUser",
                "UserService.parseUser",
                SymbolKind::Method,
            ));
            syms.push(sym(
                3,
                None,
                "AccountService",
                "AccountService",
                SymbolKind::Class,
            ));
            terms.push_str(" parse parse stack stack words words account find user user");
        }
        with_terms("src/users/service.ts", hash, syms, &terms)
    };
    let others = || {
        vec![
            with_terms(
                "src/users/repo.ts",
                "repo",
                vec![sym(0, None, "User", "User", SymbolKind::Interface)],
                "user repo words",
            ),
            with_terms(
                "src/core/stack.ts",
                "stack",
                vec![sym(
                    0,
                    None,
                    "parseStack",
                    "parseStack",
                    SymbolKind::Function,
                )],
                "stack parse unwind words service",
            ),
        ]
    };
    let snapshot = |edited: bool| {
        let mut entries = others();
        entries.push(service(if edited { "svc-b" } else { "svc-a" }, edited));
        entries
    };
    let frontend = || {
        vec![with_terms(
            "src/api/users.ts",
            "front",
            vec![sym(0, None, "fetchUser", "fetchUser", SymbolKind::Function)],
            "fetch user service",
        )]
    };

    // X: A, then B (service.ts edited), then C (the edit reverted: A's
    // version of service.ts is current again).
    let (_dx, x) = store();
    index(&x, "frontend", frontend());
    index(&x, "backend", snapshot(false));
    index(&x, "backend", snapshot(true));
    index(&x, "backend", snapshot(false));
    // Y: C only.
    let (_dy, y) = store();
    index(&y, "frontend", frontend());
    index(&y, "backend", snapshot(false));

    // The edited version is still stored in X (for `changes`).
    assert_eq!(
        count(
            &x,
            "SELECT COUNT(*) FROM files WHERE content_hash = 'svc-b'"
        ),
        1
    );
    assert_fts_rows_are_current(&x);
    assert_fts_rows_are_current(&y);
    let (xc, xs, xf) = search_results(&x);
    let (yc, ys, yf) = search_results(&y);
    assert!(!xc.is_empty() && !xs.is_empty() && !xf.is_empty());
    assert_eq!(xc, yc, "content hits and scores");
    assert_eq!(xs, ys, "symbol hits");
    assert_eq!(xf, yf, "file hits");
}

#[test]
fn file_search_lookup_and_listings() {
    let (_d, store) = store();
    seed(&store);
    let files: Vec<String> = store
        .search_files(&q("users"))
        .unwrap()
        .into_iter()
        .map(|f| f.path)
        .collect();
    assert_eq!(files.len(), 3);
    assert!(files.contains(&"src/api/users.ts".to_owned()));
    let files = store.search_files(&q("repo.ts")).unwrap();
    assert_eq!(files[0].path, "src/users/repo.ts");

    let hits = store.lookup_symbol("UserService.findUser", None).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].kind, SymbolKind::Method);
    assert!(
        store
            .lookup_symbol("userservice.finduser", None)
            .unwrap()
            .is_empty()
    );
    let other = RepositoryId::new("frontend").unwrap();
    assert!(
        store
            .lookup_symbol("UserService", Some(&other))
            .unwrap()
            .is_empty()
    );

    let backend = RepositoryId::new("backend").unwrap();
    let files = store.current_files(&backend).unwrap();
    assert_eq!(files.len(), 2);
    for f in &files {
        let one = store.current_file(&backend, &f.path).unwrap();
        assert_eq!(one.as_ref(), Some(f), "one file equals its row of the list");
    }
    assert!(
        store
            .current_file(&backend, "missing.ts")
            .unwrap()
            .is_none()
    );
    assert!(
        store
            .current_file(&other, &files[0].path)
            .unwrap()
            .is_none()
    );
    let imports = store.current_imports(&backend).unwrap();
    assert_eq!(imports.len(), 1);
    assert_eq!(
        (imports[0].path.as_str(), imports[0].specifier.as_str()),
        ("src/users/service.ts", "./repo")
    );
}

#[test]
fn api_calls_round_trip() {
    let (_d, store) = store();
    let snap = index(&store, "frontend", vec![file("a.ts", "h", vec![], &[])]);
    let f = store.snapshot_file(&snap, "a.ts").unwrap().unwrap();
    assert_eq!(f.extraction.api_calls.len(), 1);
    assert_eq!(f.extraction.api_calls[0].pattern, "/api/users/{}");
    assert_eq!(
        f.extraction.api_calls[0].method,
        ExtractionMethod::Heuristic
    );
}

#[test]
fn endpoints_and_api_calls_of_the_current_snapshot() {
    let (_d, store) = store();
    let mut route = sym(
        0,
        None,
        "GET /users/:id",
        "GET /users/:id",
        SymbolKind::ApiEndpoint,
    );
    route.metadata = serde_json::json!({ "http_method": "GET", "route_pattern": "/users/{}" });
    // An endpoint without usable metadata is skipped.
    let bare = sym(1, None, "POST /x", "POST /x", SymbolKind::ApiEndpoint);
    index(
        &store,
        "backend",
        vec![file("routes.ts", "h1", vec![route, bare], &[])],
    );
    let backend = RepositoryId::new("backend").unwrap();
    let eps = store.current_endpoints(&backend).unwrap();
    assert_eq!(eps.len(), 1);
    assert_eq!(
        (
            eps[0].path.as_str(),
            eps[0].line,
            eps[0].http_method.as_str(),
            eps[0].pattern.as_str()
        ),
        ("routes.ts", 1, "GET", "/users/{}")
    );
    let calls = store.current_api_calls(&backend).unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].client, "fetch");
    assert_eq!(calls[0].pattern, "/api/users/{}");
    assert!(
        store
            .current_endpoints(&RepositoryId::new("other").unwrap())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn content_search_ranks_files_by_their_terms() {
    use barnhouse_domain::search::ContentQuery;
    let (_d, store) = store();
    let mut memo = file("src/core/memoizer.ts", "memoizer stack unwind", vec![], &[]);
    let mut other = file("src/util/strings.ts", "trim words", vec![], &[]);
    // `file()` puts the hash into the body terms; give the second file the
    // word "stack" once and the first one several times.
    if let SnapshotEntry::New(f) = &mut memo {
        f.extraction.as_mut().unwrap().terms = "memoizer stack stack unwind parse".into();
    }
    if let SnapshotEntry::New(f) = &mut other {
        f.extraction.as_mut().unwrap().terms = "trim stack words".into();
    }
    index(&store, "backend", vec![memo, other]);
    index(
        &store,
        "frontend",
        vec![file("source/stack.ts", "x", vec![], &[])],
    );
    let q = |terms: &[&str], repos: &[&str]| ContentQuery {
        terms: terms.iter().map(|t| (*t).to_owned()).collect(),
        repositories: repos
            .iter()
            .map(|r| RepositoryId::new(*r).unwrap())
            .collect(),
        limit: 10,
    };
    let hits = store
        .search_content(&q(&["memoizer", "stack"], &[]))
        .unwrap();
    let paths: Vec<&str> = hits.iter().map(|h| h.file.path.as_str()).collect();
    assert_eq!(paths[0], "src/core/memoizer.ts", "{paths:?}");
    assert!(
        paths.contains(&"source/stack.ts"),
        "path terms match too: {paths:?}"
    );
    assert!(hits.windows(2).all(|w| w[0].score >= w[1].score));
    // Porter stemming: "memoizers" finds "memoizer".
    assert!(
        !store
            .search_content(&q(&["memoizers"], &[]))
            .unwrap()
            .is_empty()
    );
    let zod_only = store.search_content(&q(&["stack"], &["backend"])).unwrap();
    assert!(!zod_only.is_empty());
    assert!(
        zod_only
            .iter()
            .all(|h| h.file.snapshot.repository_id.as_str() == "backend")
    );
    assert!(store.search_content(&q(&[], &[])).unwrap().is_empty());
}

#[test]
fn content_search_candidates_are_current_files_only() {
    use barnhouse_domain::search::ContentQuery;
    let (_d, store) = store();
    // More matching files than the candidate limit, all scoring higher
    // (the term is in their paths) than the file indexed next.
    let stale: Vec<SnapshotEntry> = (0..=super::CONTENT_CANDIDATES)
        .map(|i| file(&format!("needle/n{i}.ts"), &format!("s{i}"), vec![], &[]))
        .collect();
    index(&store, "backend", stale);
    // The next snapshot replaces them with one weaker match; the old
    // versions stay in the database for the previous snapshot.
    let mut current = file("src/a.ts", "c", vec![], &[]);
    if let SnapshotEntry::New(f) = &mut current {
        f.extraction.as_mut().unwrap().terms = "one needle among words".into();
    }
    index(&store, "backend", vec![current]);
    let stale_rows: i64 = store
        .conn
        .query_row(
            "SELECT count(*) FROM files WHERE path LIKE 'needle/%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(stale_rows > super::CONTENT_CANDIDATES as i64);
    for repos in [vec![], vec![RepositoryId::new("backend").unwrap()]] {
        let hits = store
            .search_content(&ContentQuery {
                terms: vec!["needle".into()],
                repositories: repos,
                limit: 10,
            })
            .unwrap();
        let paths: Vec<&str> = hits.iter().map(|h| h.file.path.as_str()).collect();
        assert_eq!(paths, vec!["src/a.ts"]);
    }
}

#[test]
fn calls_symbols_and_import_bindings_of_the_current_snapshot() {
    let (_d, store) = store();
    let entry = file(
        "src/a.ts",
        "h-calls",
        vec![sym(0, None, "run", "run", SymbolKind::Function)],
        &["./b"],
    );
    index(&store, "backend", vec![entry]);
    let backend = RepositoryId::new("backend").unwrap();
    let calls = store.current_calls(&backend).unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].caller.as_deref(), Some("run"));
    assert_eq!(calls[0].callee, "helper");
    let symbols = store.current_symbols(&backend).unwrap();
    assert_eq!(symbols.len(), 1);
    assert_eq!(symbols[0].qualified_name, "run");
    let imports = store.current_imports(&backend).unwrap();
    assert_eq!(imports[0].specifier, "./b");
    assert!(imports[0].bindings.is_empty());
}

/// A store that delegates everything but `current_go_modules`, so the
/// port's default implementation runs.
struct DefaultGoModules<'a>(&'a SqliteStore);

impl SearchStore for DefaultGoModules<'_> {
    fn current_calls_named(
        &self,
        r: &RepositoryId,
        n: &[String],
    ) -> Result<Vec<barnhouse_domain::search::CallRow>, barnhouse_domain::ports::StoreError> {
        self.0.current_calls_named(r, n)
    }
    fn current_symbols_named(
        &self,
        r: &RepositoryId,
        n: &[String],
    ) -> Result<Vec<barnhouse_domain::search::SymbolHit>, barnhouse_domain::ports::StoreError> {
        self.0.current_symbols_named(r, n)
    }
    fn current_imports_matching(
        &self,
        r: &RepositoryId,
        i: &[String],
        n: &[String],
    ) -> Result<Vec<barnhouse_domain::search::ImportRow>, barnhouse_domain::ports::StoreError> {
        self.0.current_imports_matching(r, i, n)
    }
    fn current_imports_binding(
        &self,
        r: &RepositoryId,
        n: &[String],
    ) -> Result<Vec<barnhouse_domain::search::ImportRow>, barnhouse_domain::ports::StoreError> {
        self.0.current_imports_binding(r, n)
    }
    fn current_paths_among(
        &self,
        r: &RepositoryId,
        p: &[String],
    ) -> Result<Vec<String>, barnhouse_domain::ports::StoreError> {
        self.0.current_paths_among(r, p)
    }
    fn search_symbols(
        &self,
        q: &StoreSearch,
    ) -> Result<Vec<barnhouse_domain::search::SymbolHit>, barnhouse_domain::ports::StoreError> {
        self.0.search_symbols(q)
    }
    fn search_files(
        &self,
        q: &StoreSearch,
    ) -> Result<Vec<barnhouse_domain::search::FileHit>, barnhouse_domain::ports::StoreError> {
        self.0.search_files(q)
    }
    fn lookup_symbol(
        &self,
        q: &str,
        r: Option<&RepositoryId>,
    ) -> Result<Vec<barnhouse_domain::search::SymbolHit>, barnhouse_domain::ports::StoreError> {
        self.0.lookup_symbol(q, r)
    }
    fn current_files(
        &self,
        r: &RepositoryId,
    ) -> Result<Vec<barnhouse_domain::search::FileHit>, barnhouse_domain::ports::StoreError> {
        self.0.current_files(r)
    }
    fn current_file(
        &self,
        r: &RepositoryId,
        p: &str,
    ) -> Result<Option<barnhouse_domain::search::FileHit>, barnhouse_domain::ports::StoreError>
    {
        self.0.current_file(r, p)
    }
    fn current_imports(
        &self,
        r: &RepositoryId,
    ) -> Result<Vec<barnhouse_domain::search::ImportRow>, barnhouse_domain::ports::StoreError> {
        self.0.current_imports(r)
    }
    fn search_content(
        &self,
        q: &barnhouse_domain::search::ContentQuery,
    ) -> Result<Vec<barnhouse_domain::search::ContentHit>, barnhouse_domain::ports::StoreError>
    {
        self.0.search_content(q)
    }
    fn current_calls(
        &self,
        r: &RepositoryId,
    ) -> Result<Vec<barnhouse_domain::search::CallRow>, barnhouse_domain::ports::StoreError> {
        self.0.current_calls(r)
    }
    fn current_symbols(
        &self,
        r: &RepositoryId,
    ) -> Result<Vec<barnhouse_domain::search::SymbolHit>, barnhouse_domain::ports::StoreError> {
        self.0.current_symbols(r)
    }
    fn current_endpoints(
        &self,
        r: &RepositoryId,
    ) -> Result<Vec<barnhouse_domain::search::EndpointRow>, barnhouse_domain::ports::StoreError>
    {
        self.0.current_endpoints(r)
    }
    fn current_api_calls(
        &self,
        r: &RepositoryId,
    ) -> Result<Vec<barnhouse_domain::search::ApiCallRow>, barnhouse_domain::ports::StoreError>
    {
        self.0.current_api_calls(r)
    }
}

#[test]
fn go_modules_equal_the_filtered_current_symbols() {
    let (_d, store) = store();
    let module = |q: &str| vec![sym(0, None, q, q, SymbolKind::Module)];
    // A go.mod only in an older snapshot must not show up.
    index(
        &store,
        "backend",
        vec![file("old/go.mod", "g9", module("example.com/old"), &[])],
    );
    index(
        &store,
        "backend",
        vec![
            file("go.mod", "g0", module("example.com/root"), &[]),
            file("svc/go.mod", "g1", module("example.com/svc"), &[]),
            file("svc/deep/go.mod", "g2", module("example.com/svc/deep"), &[]),
            // Not module files: wrong name, wrong case, wrong kind.
            file("notgo.mod", "g3", module("example.com/no"), &[]),
            file("x/GO.MOD", "g4", module("example.com/upper"), &[]),
            file(
                "x/go.mod",
                "g5",
                vec![sym(0, None, "f", "f", SymbolKind::Function)],
                &[],
            ),
            file("src/a.ts", "g6", module("a"), &[]),
        ],
    );
    index(
        &store,
        "frontend",
        vec![file("go.mod", "g7", module("example.com/other"), &[])],
    );
    for id in ["backend", "frontend"] {
        let repo = RepositoryId::new(id).unwrap();
        let want: Vec<(String, String)> = store
            .current_symbols(&repo)
            .unwrap()
            .into_iter()
            .filter(|s| {
                s.kind == SymbolKind::Module && (s.path == "go.mod" || s.path.ends_with("/go.mod"))
            })
            .map(|s| (s.path, s.qualified_name))
            .collect();
        assert!(!want.is_empty());
        assert_eq!(store.current_go_modules(&repo).unwrap(), want);
    }
    let backend = RepositoryId::new("backend").unwrap();
    let sql = store.current_go_modules(&backend).unwrap();
    assert_eq!(sql.len(), 3);
    assert!(sql.iter().all(|(p, _)| p != "old/go.mod"));
    // The port's default implementation (a store that does not override it)
    // gives the same rows as the SQL one.
    let plain = DefaultGoModules(&store);
    for id in ["backend", "frontend"] {
        let repo = RepositoryId::new(id).unwrap();
        assert_eq!(
            plain.current_go_modules(&repo).unwrap(),
            store.current_go_modules(&repo).unwrap()
        );
    }
    // Symbols are reached through `idx_symbols_file`, never scanned.
    let p = plan(
        &store,
        &format!(
            "SELECT f.path, y.qualified_name
             FROM files f {} CROSS JOIN symbols y ON y.file_id = f.id
             WHERE r.id = 'backend' AND y.kind = 'module'
               AND (f.path = 'go.mod' OR substr(f.path, -7) = '/go.mod')
             ORDER BY f.path, y.start_line, y.id",
            super::CURRENT
        ),
    );
    assert!(
        p.iter().any(|l| l.contains("idx_symbols_file")) && !p.iter().any(|l| l == "SCAN y"),
        "{p:?}"
    );
}

fn plan(store: &SqliteStore, sql: &str) -> Vec<String> {
    store
        .conn
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .unwrap()
        .query_map([], |r| r.get::<_, String>(3))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn calls_named_searches_by_callee_and_tolerates_no_names() {
    let (_d, store) = store();
    let entry = file(
        "src/a.ts",
        "h-named",
        vec![sym(0, None, "run", "run", SymbolKind::Function)],
        &[],
    );
    index(&store, "backend", vec![entry]);
    let backend = RepositoryId::new("backend").unwrap();
    let hit = store
        .current_calls_named(&backend, &["helper".to_owned(), "other".to_owned()])
        .unwrap();
    assert_eq!(hit.len(), 1);
    assert_eq!(hit[0].callee, "helper");
    assert!(
        store
            .current_calls_named(&backend, &["other".to_owned()])
            .unwrap()
            .is_empty()
    );
    assert!(store.current_calls_named(&backend, &[]).unwrap().is_empty());
    // The hook's lookup must not scan every call site.
    let steps = plan(
        &store,
        "SELECT c.id FROM symbol_calls c CROSS JOIN files f ON f.id = c.file_id
         WHERE c.callee IN (SELECT value FROM json_each('[\"helper\"]'))",
    );
    assert!(
        steps.iter().any(|s| s.contains("idx_symbol_calls_callee")),
        "{steps:?}"
    );
}

#[test]
fn imports_matching_finds_relative_imports_by_last_segment_stem() {
    let (_d, store) = store();
    let entry = file(
        "src/a.ts",
        "h-stem",
        vec![sym(0, None, "run", "run", SymbolKind::Function)],
        &[
            "./b",
            "../lib/b.js",
            "./b/",
            "./v1.2/",
            "./c",
            "./about",
            "..",
            "pkg/b",
        ],
    );
    index(&store, "backend", vec![entry]);
    let backend = RepositoryId::new("backend").unwrap();
    let specs = |needles: &[&str]| -> Vec<String> {
        let needles: Vec<String> = needles.iter().map(|n| (*n).to_owned()).collect();
        let mut got: Vec<String> = store
            .current_imports_matching(&backend, &[], &needles)
            .unwrap()
            .into_iter()
            .map(|i| i.specifier)
            .collect();
        got.sort();
        got
    };
    // `..` always (its directory comes from the importer); never `./about`
    // or a bare package for `b`.
    assert_eq!(specs(&["b"]), ["..", "../lib/b.js", "./b", "./b/"]);
    // A directory named with a dot is found by the needle's own name.
    assert_eq!(specs(&["v1.2"]), ["..", "./v1.2/"]);
    assert_eq!(specs(&[]), [".."]);
    let steps = plan(
        &store,
        "SELECT i.id FROM json_each('[\"b\"]') n CROSS JOIN file_imports i
             ON i.specifier_stem = substr(n.value, 1, instr(n.value || '.', '.') - 1)",
    );
    assert!(
        steps.iter().any(|s| s.contains("idx_file_imports_stem")),
        "{steps:?}"
    );
}
