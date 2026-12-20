use std::fs;

use barnhouse_database::SqliteStoreProvider;
use barnhouse_repositories::GitCli;

use super::*;
use crate::edit_context::tests::{approved_memory, fixture, git};

fn svc() -> LocalCheckService<SqliteStoreProvider, GitCli> {
    LocalCheckService::new(SqliteStoreProvider, GitCli::new())
}

fn run(f: &crate::edit_context::tests::Fx, req: CheckRequest) -> CheckReport {
    svc().check(&f.layout, &req, &CancelToken::new()).unwrap()
}

fn summary(r: &CheckReport) -> Vec<(Severity, FindingKind, String, Option<CitedState>)> {
    r.findings
        .iter()
        .map(|x| {
            (
                x.severity,
                x.kind,
                format!("{}:{}", x.repository_id, x.path),
                x.memory.as_ref().map(|m| m.cited),
            )
        })
        .collect()
}

#[test]
fn reports_cited_memories_and_consumers_of_a_branch() {
    let f = fixture();
    approved_memory(
        &f,
        "Lookups take an id",
        "UserService.find takes an id only.",
        "backend:src/users/service.ts",
    );
    let backend = f.root.join("backend");
    git(&backend, &["checkout", "-q", "-b", "feature"]);
    fs::write(
        backend.join("src/users/service.ts"),
        "export class UserService { find(email: string) { return email; } }\n",
    )
    .unwrap();
    git(&backend, &["commit", "-q", "-am", "by email"]);
    // Uncommitted: the route file changes too.
    let server = fs::read_to_string(backend.join("src/server.ts")).unwrap();
    fs::write(backend.join("src/server.ts"), format!("{server}// v2\n")).unwrap();

    let r = run(
        &f,
        CheckRequest {
            base: Some("main".into()),
            consumers: true,
            ..CheckRequest::default()
        },
    );
    assert_eq!(
        summary(&r),
        vec![
            (
                Severity::High,
                FindingKind::Memory,
                "backend:src/users/service.ts".into(),
                Some(CitedState::Changed)
            ),
            (
                Severity::Medium,
                FindingKind::Consumers,
                "backend:src/server.ts".into(),
                None
            ),
        ],
        "{r:#?}"
    );
    let consumers = &r.findings[1].consumers;
    assert!(
        consumers
            .iter()
            .all(|d| d.repository_id == "frontend" && d.relationship == "http"),
        "{consumers:?}"
    );
    assert_eq!(r.counts.high, 1);
    assert_eq!(r.at_least(Severity::Medium), 2);
    assert_eq!(r.at_least(Severity::High), 1);
    let backend_report = r
        .repositories
        .iter()
        .find(|x| x.repository_id.as_str() == "backend")
        .unwrap();
    assert_eq!(backend_report.changed.len(), 2);
    assert!(
        r.repositories
            .iter()
            .any(|x| x.repository_id.as_str() == "frontend" && x.changed.is_empty())
    );

    // Without a base: only the uncommitted change; no consumers requested.
    let r = run(&f, CheckRequest::default());
    assert!(r.findings.is_empty(), "{r:#?}");
}

#[test]
fn memory_files_count_as_approved_and_deletions_are_reported() {
    let f = fixture();
    let lineage = approved_memory(
        &f,
        "The model is shared",
        "User comes from model.ts; never redefine it.",
        "backend:src/users/model.ts",
    );
    let dir = f.root.join("shared-memories");
    fs::create_dir_all(&dir).unwrap();
    // The same memory exported (deduplicated) and one only in a file.
    fs::write(
        dir.join(format!("{lineage}.md")),
        format!(
            "+++\nid = \"{lineage}\"\ntype = \"technical_constraint\"\ncategory = \"learned\"\nscope = \"workspace\"\n\n[[sources]]\nkind = \"file\"\nrepository = \"backend\"\npath = \"src/users/model.ts\"\n+++\n\n# The model is shared\n\nUser comes from model.ts.\n"
        ),
    )
    .unwrap();
    fs::write(
        dir.join("routes.md"),
        "+++\ntype = \"implementation_learning\"\ncategory = \"learned\"\nscope = \"repository\"\nrepository = \"backend\"\n\n[[sources]]\nkind = \"symbol\"\nrepository = \"backend\"\nsymbol = \"UserService\"\n+++\n\n# Service lookups are cached\n\nCache entries expire after a minute.\n",
    )
    .unwrap();
    fs::write(dir.join("broken.md"), "+++\ntype = 3\n+++\n").unwrap();
    let backend = f.root.join("backend");
    fs::remove_file(backend.join("src/users/model.ts")).unwrap();
    fs::write(
        backend.join("src/users/service.ts"),
        "export class UserService { find() { return 1; } }\n",
    )
    .unwrap();

    let r = run(
        &f,
        CheckRequest {
            memory_dirs: vec![dir.clone()],
            ..CheckRequest::default()
        },
    );
    assert_eq!(
        summary(&r),
        vec![
            (
                Severity::High,
                FindingKind::Memory,
                "backend:src/users/model.ts".into(),
                Some(CitedState::Deleted)
            ),
            (
                Severity::Low,
                FindingKind::Memory,
                "backend:src/users/service.ts".into(),
                Some(CitedState::Unknown)
            ),
        ],
        "{r:#?}"
    );
    assert_eq!(r.findings[0].memory.as_ref().unwrap().from, "workspace");
    assert_eq!(r.findings[1].memory.as_ref().unwrap().from, "routes.md");
    assert!(r.warnings.iter().any(|w| w.contains("broken.md")));
}

#[test]
fn a_bad_base_is_reported_per_repository() {
    let f = fixture();
    let r = run(
        &f,
        CheckRequest {
            base: Some("no-such-branch".into()),
            ..CheckRequest::default()
        },
    );
    assert!(r.any_repository_failed());
    assert!(r.findings.is_empty());
    let err = svc()
        .check(
            &f.layout,
            &CheckRequest {
                repositories: vec![RepositoryId::new("nope").unwrap()],
                ..CheckRequest::default()
            },
            &CancelToken::new(),
        )
        .unwrap_err();
    assert!(err.to_string().contains("not registered"));
}

/// The pre-42Q2 body of `shorten`, inlined.
fn old_shorten(text: &str, max: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        flat
    } else {
        format!("{}…", flat.chars().take(max - 1).collect::<String>())
    }
}

#[test]
fn shorten_matches_the_old_body_and_flattens_escapes() {
    let inputs = [
        String::new(),
        "  a\n b\t\tc  ".into(),
        "é".repeat(299),
        "é".repeat(300),
        "é".repeat(301),
        "日本 語\n".repeat(200),
    ];
    for i in &inputs {
        for max in [1, 2, 10, 300] {
            assert_eq!(shorten(i, max), old_shorten(i, max), "{i:?} {max}");
        }
    }
    assert_eq!(shorten("a\x1b[31m b\0c", 300), "a [31m b c");
}
