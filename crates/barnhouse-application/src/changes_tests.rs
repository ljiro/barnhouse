use std::fs;

use barnhouse_database::SqliteStoreProvider;
use barnhouse_repositories::GitCli;

use super::*;
use crate::edit_context::tests::fixture;
use crate::index::{IndexRequest, IndexService, LocalIndexService};

fn svc() -> LocalChangeService<SqliteStoreProvider, GitCli> {
    LocalChangeService::new(SqliteStoreProvider, GitCli::new())
}

#[test]
fn symbol_level_changes_and_their_dependents() {
    let f = fixture();
    let first = svc()
        .changes(&f.layout, &ChangesRequest::default(), &CancelToken::new())
        .unwrap();
    assert!(first.iter().all(|r| r.files.is_empty()));
    assert!(
        first[0].warnings[0].contains("no previous index"),
        "{first:?}"
    );

    let backend = f.root.join("backend");
    fs::write(
        backend.join("src/users/service.ts"),
        "import { User } from './model';
export class UserService {
  find(id: string): User { return { id: id.trim() }; }
  count(): number { return 0; }
}
",
    )
    .unwrap();
    fs::write(
        backend.join("src/users/extra.ts"),
        "export const extra = 1;\n",
    )
    .unwrap();
    LocalIndexService::new(SqliteStoreProvider, GitCli::new())
        .index(
            &f.layout,
            &IndexRequest::default(),
            &CancelToken::new(),
            &|_, _| {},
        )
        .unwrap();

    let r = svc()
        .changes(
            &f.layout,
            &ChangesRequest {
                repositories: vec![RepositoryId::new("backend").unwrap()],
                dependents: true,
            },
            &CancelToken::new(),
        )
        .unwrap();
    assert_eq!(r.len(), 1);
    let c = &r[0];
    let files: Vec<(&str, Change)> = c
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.change))
        .collect();
    assert_eq!(
        files,
        vec![
            ("src/users/extra.ts", Change::Added),
            ("src/users/service.ts", Change::Modified)
        ]
    );
    let symbols: Vec<(&str, Change)> = c
        .symbols
        .iter()
        .filter(|s| s.path == "src/users/service.ts")
        .map(|s| (s.qualified_name.as_str(), s.change))
        .collect();
    for want in [
        ("UserService.find", Change::Modified),
        ("UserService.count", Change::Added),
        ("UserService.list", Change::Removed),
    ] {
        assert!(symbols.contains(&want), "{want:?} not in {symbols:?}");
    }
    // The class changed only through its members.
    assert!(
        !symbols.contains(&("UserService", Change::Modified)),
        "{symbols:?}"
    );
    assert!(
        c.dependents
            .iter()
            .any(|d| d.path == "src/server.ts" && d.relationship == "calls"),
        "{:?}",
        c.dependents
    );
    // `UserService.list` was removed: its callers cannot be traced, and the
    // report says so instead of looking complete.
    assert!(
        c.warnings
            .iter()
            .any(|w| w
                .contains("dependents of removed code are not traced (1 symbol(s), 0 file(s))")),
        "{:?}",
        c.warnings
    );
}

#[test]
fn removed_files_and_unregistered_repositories() {
    let f = fixture();
    fs::remove_file(f.root.join("backend/src/users/model.ts")).unwrap();
    LocalIndexService::new(SqliteStoreProvider, GitCli::new())
        .index(
            &f.layout,
            &IndexRequest::default(),
            &CancelToken::new(),
            &|_, _| {},
        )
        .unwrap();
    let r = svc()
        .changes(
            &f.layout,
            &ChangesRequest {
                repositories: vec![RepositoryId::new("backend").unwrap()],
                dependents: false,
            },
            &CancelToken::new(),
        )
        .unwrap();
    let c = &r[0];
    assert_eq!(
        c.files,
        vec![FileDelta {
            path: "src/users/model.ts".into(),
            change: Change::Removed
        }]
    );
    assert!(
        c.symbols
            .iter()
            .any(|s| s.qualified_name == "User" && s.change == Change::Removed),
        "{:?}",
        c.symbols
    );
    // Without --dependents nothing is traced and no warning about it is given.
    assert!(c.dependents.is_empty() && c.warnings.is_empty(), "{c:?}");

    let err = svc()
        .changes(
            &f.layout,
            &ChangesRequest {
                repositories: vec![RepositoryId::new("nope").unwrap()],
                dependents: false,
            },
            &CancelToken::new(),
        )
        .unwrap_err();
    assert!(matches!(err, AppError::InvalidInput(_)), "{err:?}");
}

#[test]
fn cancelled_trace_is_reported_as_incomplete() {
    let f = fixture();
    fs::write(
        f.root.join("backend/src/users/model.ts"),
        "export interface User { id: string; name: string }\n",
    )
    .unwrap();
    LocalIndexService::new(SqliteStoreProvider, GitCli::new())
        .index(
            &f.layout,
            &IndexRequest::default(),
            &CancelToken::new(),
            &|_, _| {},
        )
        .unwrap();
    let cancel = CancelToken::new();
    cancel.cancel();
    let r = svc()
        .changes(
            &f.layout,
            &ChangesRequest {
                repositories: vec![RepositoryId::new("backend").unwrap()],
                dependents: true,
            },
            &cancel,
        )
        .unwrap();
    assert!(r[0].files.is_empty());
    assert_eq!(
        r[0].warnings,
        vec!["cancelled before comparing".to_string()]
    );
}

fn reindex(f: &crate::edit_context::tests::Fx) {
    LocalIndexService::new(SqliteStoreProvider, GitCli::new())
        .index(
            &f.layout,
            &IndexRequest::default(),
            &CancelToken::new(),
            &|_, _| {},
        )
        .unwrap();
}

fn backend_changes(f: &crate::edit_context::tests::Fx) -> RepositoryChanges {
    svc()
        .changes(
            &f.layout,
            &ChangesRequest {
                repositories: vec![RepositoryId::new("backend").unwrap()],
                dependents: false,
            },
            &CancelToken::new(),
        )
        .unwrap()
        .remove(0)
}

#[test]
fn an_unchanged_reindex_reports_nothing() {
    let f = fixture();
    reindex(&f);
    let c = backend_changes(&f);
    assert!(c.from.is_some() && c.to.is_some(), "{c:?}");
    assert!(
        c.files.is_empty() && c.symbols.is_empty() && c.warnings.is_empty(),
        "{c:?}"
    );
}

#[test]
fn a_type_whose_declaration_changed_is_reported_with_its_member() {
    let f = fixture();
    fs::write(
        f.root.join("backend/src/users/service.ts"),
        "import { User } from './model';
export class UserService implements Iterable<User> {
  find(id: string): User { return { id: id.trim() }; }
  list(): User[] { return []; }
}
",
    )
    .unwrap();
    reindex(&f);
    let c = backend_changes(&f);
    let names: Vec<(&str, Change)> = c
        .symbols
        .iter()
        .map(|s| (s.qualified_name.as_str(), s.change))
        .collect();
    assert!(
        names.contains(&("UserService", Change::Modified)),
        "{names:?}"
    );
    assert!(
        names.contains(&("UserService.find", Change::Modified)),
        "{names:?}"
    );
}

/// Unregister, compact, register again, index: the index from before is
/// gone with its file list. That must not read as "every file was added".
#[test]
fn a_released_index_is_not_compared() {
    use crate::database::{DatabaseService, LocalDatabaseService};
    use crate::repository::{LocalRepositoryService, RegisterRepository, RepositoryService};
    let f = fixture();
    let repos = LocalRepositoryService::new(SqliteStoreProvider, GitCli::new());
    repos.unregister(&f.layout, "backend").unwrap();
    LocalDatabaseService::new(SqliteStoreProvider)
        .maintain(&f.layout, false)
        .unwrap();
    repos
        .register(
            &f.layout,
            RegisterRepository {
                path: f.root.join("backend"),
                ..Default::default()
            },
        )
        .unwrap();
    reindex(&f);
    let c = backend_changes(&f);
    assert!(c.files.is_empty(), "{:?}", c.files);
    assert!(
        c.warnings[0].contains("no previous index")
            || c.warnings[0].contains("no longer keeps its file list"),
        "{:?}",
        c.warnings
    );
}

/// After targeted refreshes (the hooks' path) "previous" is the state before
/// the last refresh, rebuilt from the journal: `changes` reports that
/// refresh only, and an unchanged tree after it reports nothing new.
#[test]
fn changes_after_refreshes_describe_the_last_refresh() {
    use crate::edit_context::tests::edit_and_refresh;
    let f = fixture();
    let service = "backend/src/users/service.ts";
    edit_and_refresh(
        &f,
        service,
        "import { User } from './model';
export class UserService {
  find(id: string): User { return { id: id.trim() }; }
  count(): number { return 0; }
}
",
    );
    let c = backend_changes(&f);
    let files: Vec<(&str, Change)> = c
        .files
        .iter()
        .map(|d| (d.path.as_str(), d.change))
        .collect();
    assert_eq!(
        files,
        vec![("src/users/service.ts", Change::Modified)],
        "{c:?}"
    );
    let symbols: Vec<(&str, Change)> = c
        .symbols
        .iter()
        .map(|s| (s.qualified_name.as_str(), s.change))
        .collect();
    for want in [
        ("UserService.find", Change::Modified),
        ("UserService.count", Change::Added),
        ("UserService.list", Change::Removed),
    ] {
        assert!(symbols.contains(&want), "{want:?} not in {symbols:?}");
    }

    // A second refresh of another file: only that one is the last change.
    edit_and_refresh(
        &f,
        "backend/src/users/extra.ts",
        "export const extra = 1;\n",
    );
    let c = backend_changes(&f);
    let files: Vec<(&str, Change)> = c
        .files
        .iter()
        .map(|d| (d.path.as_str(), d.change))
        .collect();
    assert_eq!(files, vec![("src/users/extra.ts", Change::Added)], "{c:?}");
}
