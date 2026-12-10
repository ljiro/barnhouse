use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use barnhouse_database::SqliteStoreProvider;
use barnhouse_domain::memory::*;
use barnhouse_repositories::GitCli;
use barnhouse_shared::CancelToken;
use barnhouse_workspace::WorkspaceLayout;

use super::*;
use crate::ErrorKind;
use crate::index::{IndexRequest, IndexService, LocalIndexService};
use crate::repository::{LocalRepositoryService, RegisterRepository, RepositoryService};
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

pub(super) struct Fx {
    _tmp: tempfile::TempDir,
    pub(super) root: PathBuf,
    pub(super) layout: WorkspaceLayout,
}

pub(super) fn reindex(f: &Fx) {
    LocalIndexService::new(SqliteStoreProvider, GitCli::new())
        .index(
            &f.layout,
            &IndexRequest::default(),
            &CancelToken::new(),
            &|_, _| {},
        )
        .unwrap();
}

pub(super) fn fixture() -> Fx {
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
    let dir = root.join("backend");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(
        dir.join("src/users.ts"),
        "export class UserService { find(id: string) { return id; } }\n",
    )
    .unwrap();
    fs::write(dir.join("src/db.ts"), "export const pool = 1;\n").unwrap();
    git(&dir, &["init", "-q"]);
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "init"]);
    LocalRepositoryService::new(SqliteStoreProvider, GitCli::new())
        .register(
            &layout,
            RegisterRepository {
                path: dir,
                ..Default::default()
            },
        )
        .unwrap();
    let f = Fx {
        _tmp: tmp,
        root,
        layout,
    };
    reindex(&f);
    f
}

pub(super) fn svc() -> LocalMemoryService<SqliteStoreProvider> {
    LocalMemoryService::new(SqliteStoreProvider)
}

fn agent() -> Actor {
    Actor {
        kind: ActorKind::Agent,
        id: "claude-code".into(),
        session: Some("s1".into()),
    }
}

pub(super) fn human() -> Actor {
    Actor::human("lead")
}

fn draft(title: &str) -> MemoryDraft {
    MemoryDraft {
        scope: MemoryScope::Workspace,
        memory_type: MemoryType::ArchitectureDecision,
        category: MemoryCategory::Learned,
        title: title.into(),
        content: "All services authenticate through auth-service tokens.".into(),
        confidence: None,
        sources: vec![],
        supersedes: None,
    }
}

fn approved(f: &Fx, text: Option<&str>) -> Vec<MemoryRecord> {
    svc()
        .search(
            &f.layout,
            MemoryQuery {
                text: text.map(str::to_owned),
                limit: 50,
                ..MemoryQuery::default()
            },
            None,
        )
        .unwrap()
        .items
}

#[test]
fn parses_sources_and_scopes() {
    let s = parse_source("backend:src/a.ts:10-20").unwrap();
    assert_eq!(
        (s.kind(), s.path.as_deref(), s.lines),
        (SourceKind::File, Some("src/a.ts"), Some((10, 20)))
    );
    assert_eq!(
        parse_source("backend:src/a.ts:7").unwrap().lines,
        Some((7, 7))
    );
    let s = parse_source("backend:src/a.ts#UserService.find").unwrap();
    assert_eq!(
        (s.kind(), s.symbol.as_deref()),
        (SourceKind::Symbol, Some("UserService.find"))
    );
    assert_eq!(
        parse_source("backend@abc1234").unwrap().kind(),
        SourceKind::Commit
    );
    assert_eq!(
        parse_source("https://example.com/adr/1").unwrap().kind(),
        SourceKind::Url
    );
    assert_eq!(
        parse_source("memory:0190-abc").unwrap().kind(),
        SourceKind::Memory
    );
    for bad in ["nope", "backend:", "Bad Repo:x"] {
        assert!(parse_source(bad).is_err(), "{bad}");
    }
    assert_eq!(
        build_scope(None, None, None, None, None).unwrap(),
        MemoryScope::Workspace
    );
    assert_eq!(
        build_scope(None, Some("backend"), None, None, None)
            .unwrap()
            .kind_str(),
        "repository"
    );
    assert_eq!(
        build_scope(None, Some("backend"), Some("src"), None, None)
            .unwrap()
            .kind_str(),
        "package"
    );
    assert!(build_scope(Some("package"), Some("backend"), None, None, None).is_err());
    assert!(build_scope(Some("galaxy"), None, None, None, None).is_err());
}

#[test]
fn agent_proposals_need_human_approval() {
    let f = fixture();
    let out = svc()
        .propose(&f.layout, &agent(), draft("Authenticate via auth-service"))
        .unwrap();
    assert_eq!(out.memory.status, MemoryStatus::Proposed);
    assert_eq!(out.memory.verification, MemoryVerification::Unverified);
    assert!(
        approved(&f, None).is_empty(),
        "proposals are not returned by default"
    );

    let id = out.memory.id.to_string();
    let err = svc()
        .decide(&f.layout, &agent(), &id, DecisionKind::Approve, None)
        .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::InvalidInput);
    let short = &id[id.len() - 8..];
    let a = svc()
        .decide(
            &f.layout,
            &human(),
            short,
            DecisionKind::Approve,
            Some("agreed".into()),
        )
        .unwrap();
    assert_eq!(a.status, MemoryStatus::Approved);
    assert_eq!(approved(&f, Some("authenticate")).len(), 1);

    let again = svc()
        .decide(&f.layout, &human(), &id, DecisionKind::Approve, None)
        .unwrap_err();
    assert_eq!(again.kind(), ErrorKind::AlreadyExists);
}

#[test]
fn observed_memories_cite_indexed_sources() {
    let f = fixture();
    let mut d = draft("UserService.find returns ids unchanged");
    d.memory_type = MemoryType::ImplementationLearning;
    d.category = MemoryCategory::Observed;
    d.scope = MemoryScope::Repository {
        repository_id: barnhouse_domain::RepositoryId::new("backend").unwrap(),
    };
    d.sources = vec![parse_source("backend:src/users.ts#UserService.find").unwrap()];
    let out = svc().propose(&f.layout, &agent(), d.clone()).unwrap();
    assert_eq!(out.memory.verification, MemoryVerification::Verified);
    assert_eq!(
        out.memory.sources[0].content_hash.as_ref().map(String::len),
        Some(64)
    );

    d.sources = vec![parse_source("backend:src/missing.ts").unwrap()];
    let err = svc().propose(&f.layout, &agent(), d.clone()).unwrap_err();
    assert!(
        err.to_string().contains("not in the current index"),
        "{err}"
    );

    // Learned memories may cite unindexed paths, with a warning.
    d.category = MemoryCategory::Learned;
    let out = svc().propose(&f.layout, &agent(), d).unwrap();
    let unindexed = out
        .warnings
        .iter()
        .filter(|w| w.contains("not in the current index"));
    assert_eq!(unindexed.count(), 1, "{:?}", out.warnings);
}

#[test]
fn rejects_unregistered_scopes_and_secrets() {
    let f = fixture();
    let mut d = draft("x");
    d.scope = MemoryScope::Repository {
        repository_id: barnhouse_domain::RepositoryId::new("ghost").unwrap(),
    };
    assert_eq!(
        svc().propose(&f.layout, &agent(), d).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    let mut d = draft("Staging access");
    d.content = "Use password=Sup3rS3cretValue on staging".into();
    let err = svc().propose(&f.layout, &agent(), d).unwrap_err();
    assert!(err.to_string().contains("credentials"), "{err}");
}

#[test]
fn updates_create_new_versions_and_detect_conflicts() {
    let f = fixture();
    let v1 = svc()
        .propose(&f.layout, &human(), draft("Token lifetime"))
        .unwrap()
        .memory;
    svc()
        .decide(
            &f.layout,
            &human(),
            &v1.id.to_string(),
            DecisionKind::Approve,
            None,
        )
        .unwrap();
    let lineage = v1.lineage_id.to_string();

    let changes = |content: &str| MemoryChanges {
        content: Some(content.into()),
        ..MemoryChanges::default()
    };
    let v2 = svc()
        .update(
            &f.layout,
            &agent(),
            &lineage,
            changes("Tokens expire after 15 minutes."),
        )
        .unwrap()
        .memory;
    let v3 = svc()
        .update(
            &f.layout,
            &agent(),
            &lineage,
            changes("Tokens expire after 30 minutes."),
        )
        .unwrap()
        .memory;
    assert_eq!((v2.version, v3.version), (2, 3));
    assert_eq!(v2.base_version_id, Some(v1.id));
    // The approved version is untouched until a human approves a successor.
    assert_eq!(approved(&f, None)[0].id, v1.id);

    svc()
        .decide(
            &f.layout,
            &human(),
            &v2.id.to_string(),
            DecisionKind::Approve,
            None,
        )
        .unwrap();
    let err = svc()
        .decide(
            &f.layout,
            &human(),
            &v3.id.to_string(),
            DecisionKind::Approve,
            None,
        )
        .unwrap_err();
    assert_eq!(err.kind(), ErrorKind::AlreadyExists);
    assert!(err.to_string().contains("propose again"), "{err}");

    let detail = svc().get(&f.layout, &lineage).unwrap();
    assert_eq!(detail.approved_version_id, Some(v2.id));
    let statuses: Vec<MemoryStatus> = detail.history.iter().map(|r| r.status).collect();
    assert_eq!(
        statuses,
        vec![
            MemoryStatus::Superseded,
            MemoryStatus::Approved,
            MemoryStatus::Proposed
        ]
    );

    assert_eq!(
        svc()
            .update(
                &f.layout,
                &agent(),
                &lineage,
                changes("Tokens expire after 15 minutes.")
            )
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidInput,
        "no-op updates are rejected"
    );
}

#[test]
fn superseding_another_memory_and_rejecting() {
    let f = fixture();
    let rest = svc()
        .propose(&f.layout, &human(), draft("Use REST internally"))
        .unwrap()
        .memory;
    svc()
        .decide(
            &f.layout,
            &human(),
            &rest.id.to_string(),
            DecisionKind::Approve,
            None,
        )
        .unwrap();
    let mut d = draft("Use gRPC internally");
    d.supersedes = Some(rest.lineage_id);
    let grpc = svc().propose(&f.layout, &human(), d).unwrap().memory;
    svc()
        .decide(
            &f.layout,
            &human(),
            &grpc.id.to_string(),
            DecisionKind::Approve,
            None,
        )
        .unwrap();
    let titles: Vec<String> = approved(&f, None).into_iter().map(|m| m.title).collect();
    assert_eq!(titles, vec!["Use gRPC internally"]);

    let bad = svc()
        .propose(&f.layout, &agent(), draft("Drop auth"))
        .unwrap()
        .memory;
    let r = svc()
        .decide(
            &f.layout,
            &human(),
            &bad.id.to_string(),
            DecisionKind::Reject,
            Some("unsafe".into()),
        )
        .unwrap();
    assert_eq!(r.status, MemoryStatus::Rejected);
}

#[test]
fn verification_detects_changed_sources() {
    let f = fixture();
    let mut d = draft("Pool is a constant");
    d.category = MemoryCategory::Observed;
    d.sources = vec![parse_source("backend:src/db.ts").unwrap()];
    let pool = svc().propose(&f.layout, &human(), d).unwrap().memory;
    let mut d = draft("UserService exists");
    d.category = MemoryCategory::Observed;
    d.sources = vec![parse_source("backend:src/users.ts#UserService").unwrap()];
    let users = svc().propose(&f.layout, &human(), d).unwrap().memory;
    svc()
        .propose(&f.layout, &human(), draft("Unverifiable learning"))
        .unwrap();

    let report = svc().verify(&f.layout).unwrap();
    assert_eq!(
        (
            report.checked,
            report.verified,
            report.unverifiable,
            report.stale.len()
        ),
        (3, 2, 1, 0)
    );

    fs::write(f.root.join("backend/src/db.ts"), "export const pool = 2;\n").unwrap();
    fs::write(
        f.root.join("backend/src/users.ts"),
        "export class AccountService {}\n",
    )
    .unwrap();
    reindex(&f);
    let report = svc().verify(&f.layout).unwrap();
    assert_eq!(report.stale.len(), 2, "{report:?}");
    let reasons: Vec<&str> = report
        .stale
        .iter()
        .flat_map(|s| s.reasons.iter().map(String::as_str))
        .collect();
    assert!(
        reasons.iter().any(|r| r.contains("src/db.ts changed")),
        "{reasons:?}"
    );
    assert!(
        reasons
            .iter()
            .any(|r| r.contains("#UserService is no longer")),
        "{reasons:?}"
    );
    let detail = svc().get(&f.layout, &pool.id.to_string()).unwrap();
    assert_eq!(detail.memory.verification, MemoryVerification::Stale);
    let _ = users;
}

#[test]
fn unknown_and_short_references() {
    let f = fixture();
    let m = svc()
        .propose(&f.layout, &agent(), draft("Something"))
        .unwrap()
        .memory;
    assert_eq!(
        svc().get(&f.layout, "deadbeef").unwrap_err().kind(),
        ErrorKind::NotFound
    );
    assert_eq!(
        svc().get(&f.layout, "abc").unwrap_err().kind(),
        ErrorKind::NotFound,
        "too short"
    );
    let id = m.id.to_string();
    assert_eq!(
        svc().get(&f.layout, &id[id.len() - 6..]).unwrap().memory.id,
        m.id
    );
    assert_eq!(
        svc()
            .search(
                &f.layout,
                MemoryQuery {
                    limit: 0,
                    ..MemoryQuery::default()
                },
                None
            )
            .unwrap_err()
            .kind(),
        ErrorKind::InvalidInput
    );
}

#[test]
fn proposals_and_updates_carry_hints_and_lint() {
    let f = fixture();
    let s = svc();
    let first = s
        .propose(
            &f.layout,
            &agent(),
            draft("Money is stored in integer cents"),
        )
        .unwrap();
    assert!(!first.warnings.iter().any(|w| w.starts_with("possibly")));

    let again = s
        .propose(
            &f.layout,
            &agent(),
            draft("Money is stored in integer cents"),
        )
        .unwrap();
    let hint = again
        .warnings
        .iter()
        .find(|w| w.starts_with("possibly duplicate with proposed memory"))
        .unwrap_or_else(|| panic!("{:?}", again.warnings));
    assert!(hint.ends_with("Money is stored in integer cents"));

    // A new version is not compared with its own lineage.
    let updated = s
        .update(
            &f.layout,
            &agent(),
            &first.memory.id.to_string(),
            MemoryChanges {
                content: Some("short".into()),
                ..MemoryChanges::default()
            },
        )
        .unwrap();
    assert!(updated.warnings.iter().any(|w| w.starts_with("lint: ")));
    let own = first.memory.lineage_id.to_string();
    let own = &own[own.len() - 8..];
    assert!(!updated.warnings.iter().any(|w| w.contains(own)));
}

#[test]
fn multi_word_search_falls_back_to_any_word_with_a_note() {
    let f = fixture();
    let out = svc()
        .propose(&f.layout, &agent(), draft("Authenticate via auth-service"))
        .unwrap();
    svc()
        .decide(
            &f.layout,
            &human(),
            &out.memory.id.to_string(),
            DecisionKind::Approve,
            None,
        )
        .unwrap();
    let search = |text: &str| {
        svc()
            .search(
                &f.layout,
                MemoryQuery {
                    text: Some(text.into()),
                    limit: 10,
                    ..MemoryQuery::default()
                },
                None,
            )
            .unwrap()
    };
    // Every word matches: no note.
    let all = search("services tokens");
    assert_eq!((all.items.len(), all.note), (1, None));
    // Not every word matches: any-word fallback, with the note.
    let any = search("services zebrafish");
    assert_eq!(any.items.len(), 1);
    assert_eq!(any.note.as_deref(), Some(MATCH_ANY_NOTE));
    // One word, or nothing at all: no fallback, no note.
    let none = search("zebrafish");
    assert!(none.items.is_empty() && none.note.is_none());
    let none = search("giraffe zebrafish");
    assert!(none.items.is_empty() && none.note.is_none());
}
