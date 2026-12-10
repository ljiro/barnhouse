use std::path::PathBuf;

use barnhouse_domain::memory::*;
use barnhouse_domain::ports::{MemoryStore, OpenMode, RepositoryStore, StoreError, WorkspaceStore};
use barnhouse_domain::{
    Event, EventType, Repository, RepositoryId, RepositoryStatus, Workspace, WorkspaceId,
    WorkspaceName,
};
use barnhouse_shared::{Timestamp, Uid};

use crate::SqliteStore;

fn ws() -> WorkspaceId {
    WorkspaceId::new("w").unwrap()
}

fn store() -> (tempfile::TempDir, SqliteStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(&dir.path().join("b.db"), OpenMode::CreateIfMissing).unwrap();
    let now = Timestamp::now();
    let w = Workspace {
        id: ws(),
        name: WorkspaceName::new("W").unwrap(),
        root_path: PathBuf::from("/w"),
        created_at: now,
        updated_at: now,
    };
    store
        .create_workspace(
            &w,
            "{}",
            &Event::new(ws(), EventType::WorkspaceInitialized, serde_json::json!({})),
        )
        .unwrap();
    store
        .upsert_repository(
            &Repository {
                id: RepositoryId::new("backend").unwrap(),
                workspace_id: ws(),
                name: "backend".into(),
                path: PathBuf::from("/w/backend"),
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
    (dir, store)
}

fn version(
    lineage: Option<&MemoryRecord>,
    base: Option<&MemoryRecord>,
    title: &str,
    content: &str,
) -> MemoryRecord {
    let id = Uid::new();
    let now = Timestamp::now();
    MemoryRecord {
        id,
        lineage_id: lineage.map_or(id, |l| l.lineage_id),
        version: lineage.map_or(1, |l| l.version + 1),
        scope: MemoryScope::Workspace,
        memory_type: MemoryType::ArchitectureDecision,
        category: MemoryCategory::Learned,
        title: title.into(),
        content: content.into(),
        confidence: Some(0.8),
        status: MemoryStatus::Proposed,
        verification: MemoryVerification::Unverified,
        verified_at: None,
        base_version_id: base.map(|b| b.id),
        supersedes_lineage_id: None,
        superseded_by_id: None,
        author: Actor {
            kind: ActorKind::Agent,
            id: "claude-code".into(),
            session: Some("s1".into()),
        },
        decision: None,
        sources: vec![
            MemorySource {
                kind: Some(SourceKind::File),
                repository_id: Some(RepositoryId::new("backend").unwrap()),
                path: Some("src/users/model.ts".into()),
                lines: Some((1, 3)),
                content_hash: Some("h".into()),
                ..MemorySource::default()
            },
            MemorySource {
                kind: Some(SourceKind::Note),
                note: Some("discussed in review".into()),
                ..MemorySource::default()
            },
        ],
        created_at: now,
        updated_at: now,
    }
}

fn event(kind: EventType) -> Event {
    Event::new(ws(), kind, serde_json::json!({}))
}

fn approve(store: &SqliteStore, r: &MemoryRecord) -> Result<MemoryRecord, StoreError> {
    store.decide_memory(
        &r.id,
        DecisionKind::Approve,
        &MemoryDecisionRecord {
            by: Actor::human("lead"),
            at: Timestamp::now(),
            reason: Some("agreed".into()),
        },
        &event(EventType::MemoryApproved),
    )
}

#[test]
fn round_trip_with_sources() {
    let (_d, store) = store();
    let v1 = version(
        None,
        None,
        "Use shared User type",
        "Both apps import User from shared-library.",
    );
    store
        .insert_memory(&v1, &event(EventType::MemoryProposed))
        .unwrap();
    let got = store.get_memory(&v1.id).unwrap().unwrap();
    assert_eq!(got, v1);
    assert_eq!(got.sources.len(), 2);
    assert_eq!(got.sources[0].lines, Some((1, 3)));
    assert_eq!(store.count_events(&ws()).unwrap(), 2);
}

#[test]
fn versions_are_immutable_and_never_deleted() {
    let (_d, store) = store();
    let v1 = version(None, None, "T", "C");
    store
        .insert_memory(&v1, &event(EventType::MemoryProposed))
        .unwrap();
    let err = store
        .conn
        .execute(
            "UPDATE memories SET content = 'changed' WHERE id = ?1",
            [v1.id.to_string()],
        )
        .unwrap_err();
    assert!(err.to_string().contains("immutable"), "{err}");
    let err = store.conn.execute("DELETE FROM memories", []).unwrap_err();
    assert!(err.to_string().contains("never deleted"), "{err}");
    // Duplicate (lineage, version) is a conflict.
    let mut dup = version(None, None, "T", "C");
    dup.lineage_id = v1.lineage_id;
    assert!(matches!(
        store.insert_memory(&dup, &event(EventType::MemoryProposed)),
        Err(StoreError::Conflict(_))
    ));
}

#[test]
fn approval_supersedes_previous_version() {
    let (_d, store) = store();
    let v1 = version(None, None, "Decision", "v1");
    store
        .insert_memory(&v1, &event(EventType::MemoryProposed))
        .unwrap();
    let a1 = approve(&store, &v1).unwrap();
    assert_eq!(a1.status, MemoryStatus::Approved);
    assert_eq!(a1.decision.as_ref().unwrap().by.kind, ActorKind::Human);

    let v2 = version(Some(&v1), Some(&v1), "Decision", "v2");
    store
        .insert_memory(&v2, &event(EventType::MemoryProposed))
        .unwrap();
    // The proposal does not touch the approved version.
    assert_eq!(
        store.get_memory(&v1.id).unwrap().unwrap().status,
        MemoryStatus::Approved
    );
    approve(&store, &v2).unwrap();
    let old = store.get_memory(&v1.id).unwrap().unwrap();
    assert_eq!(old.status, MemoryStatus::Superseded);
    assert_eq!(old.superseded_by_id, Some(v2.id));
    let lineage = store.lineage(&v1.lineage_id).unwrap();
    assert_eq!(
        lineage.iter().map(|r| r.version).collect::<Vec<_>>(),
        vec![1, 2]
    );
}

#[test]
fn stale_proposals_cannot_be_approved() {
    let (_d, store) = store();
    let v1 = version(None, None, "Decision", "v1");
    store
        .insert_memory(&v1, &event(EventType::MemoryProposed))
        .unwrap();
    approve(&store, &v1).unwrap();
    let v2 = version(Some(&v1), Some(&v1), "Decision", "v2");
    store
        .insert_memory(&v2, &event(EventType::MemoryProposed))
        .unwrap();
    let mut v3 = version(Some(&v2), Some(&v1), "Decision", "v3");
    v3.version = 3;
    store
        .insert_memory(&v3, &event(EventType::MemoryProposed))
        .unwrap();
    approve(&store, &v2).unwrap();
    let err = approve(&store, &v3).unwrap_err();
    assert!(matches!(err, StoreError::Conflict(_)), "{err}");
    assert_eq!(
        store.get_memory(&v3.id).unwrap().unwrap().status,
        MemoryStatus::Proposed
    );
    // Approving or rejecting a decided version is a conflict too.
    assert!(matches!(approve(&store, &v2), Err(StoreError::Conflict(_))));
}

#[test]
fn rejection_and_cross_lineage_supersession() {
    let (_d, store) = store();
    let old = version(None, None, "Use REST", "REST everywhere");
    store
        .insert_memory(&old, &event(EventType::MemoryProposed))
        .unwrap();
    approve(&store, &old).unwrap();

    let mut new = version(None, None, "Use gRPC internally", "gRPC between services");
    new.supersedes_lineage_id = Some(old.lineage_id);
    store
        .insert_memory(&new, &event(EventType::MemoryProposed))
        .unwrap();
    approve(&store, &new).unwrap();
    let old = store.get_memory(&old.id).unwrap().unwrap();
    assert_eq!(old.status, MemoryStatus::Superseded);
    assert_eq!(old.superseded_by_id, Some(new.id));

    let junk = version(None, None, "Bad idea", "nope");
    store
        .insert_memory(&junk, &event(EventType::MemoryProposed))
        .unwrap();
    let r = store
        .decide_memory(
            &junk.id,
            DecisionKind::Reject,
            &MemoryDecisionRecord {
                by: Actor::human("lead"),
                at: Timestamp::now(),
                reason: Some("wrong".into()),
            },
            &event(EventType::MemoryRejected),
        )
        .unwrap();
    assert_eq!(r.status, MemoryStatus::Rejected);
    assert_eq!(r.decision.unwrap().reason.as_deref(), Some("wrong"));
}

#[test]
fn at_most_one_approved_version_per_lineage() {
    let (_d, store) = store();
    let v1 = version(None, None, "D", "v1");
    store
        .insert_memory(&v1, &event(EventType::MemoryProposed))
        .unwrap();
    approve(&store, &v1).unwrap();
    let mut v2 = version(Some(&v1), Some(&v1), "D", "v2");
    v2.status = MemoryStatus::Approved;
    assert!(matches!(
        store.insert_memory(&v2, &event(EventType::MemoryProposed)),
        Err(StoreError::Conflict(_))
    ));
}

#[test]
fn search_filters_and_short_ids() {
    let (_d, store) = store();
    let a = version(
        None,
        None,
        "Database migrations",
        "Every schema migration needs a backup first.",
    );
    let mut b = version(
        None,
        None,
        "Flaky login test",
        "The login test fails when the clock skews.",
    );
    b.memory_type = MemoryType::KnownBug;
    b.scope = MemoryScope::Repository {
        repository_id: RepositoryId::new("backend").unwrap(),
    };
    for r in [&a, &b] {
        store
            .insert_memory(r, &event(EventType::MemoryProposed))
            .unwrap();
    }
    approve(&store, &a).unwrap();

    let q = |text: Option<&str>| MemoryQuery {
        text: text.map(str::to_owned),
        limit: 10,
        ..MemoryQuery::default()
    };
    let hits = store.search_memories(&ws(), &q(Some("migration"))).unwrap();
    assert_eq!(hits.len(), 1, "porter stemming: migration ~ migrations");
    assert_eq!(hits[0].id, a.id);
    assert_eq!(store.search_memories(&ws(), &q(None)).unwrap().len(), 2);
    let approved = MemoryQuery {
        statuses: vec![MemoryStatus::Approved],
        ..q(None)
    };
    assert_eq!(store.search_memories(&ws(), &approved).unwrap().len(), 1);
    let bugs = MemoryQuery {
        types: vec![MemoryType::KnownBug],
        scope_kinds: vec!["repository".into()],
        ..q(None)
    };
    assert_eq!(store.search_memories(&ws(), &bugs).unwrap()[0].id, b.id);
    // FTS syntax is neutralized.
    assert!(
        store
            .search_memories(&ws(), &q(Some("\"login\" OR NEAR(")))
            .is_ok()
    );
    let other = WorkspaceId::new("other").unwrap();
    assert!(store.search_memories(&other, &q(None)).unwrap().is_empty());

    let full = a.id.to_string();
    let short = &full[full.len() - 8..];
    assert_eq!(store.find_memory_ids(short).unwrap(), vec![a.id]);
    assert!(store.find_memory_ids("zz%").unwrap().is_empty());
    assert!(
        store.find_memory_ids(&full[..5]).unwrap().is_empty(),
        "too short"
    );
    assert_eq!(store.find_memory_ids(&full).unwrap(), vec![a.id]);

    store
        .set_memory_verification(&a.id, MemoryVerification::Stale, Timestamp::now())
        .unwrap();
    assert_eq!(
        store.get_memory(&a.id).unwrap().unwrap().verification,
        MemoryVerification::Stale
    );
}

#[test]
fn any_word_search_returns_partial_matches_ranked_by_rarity() {
    let (_d, store) = store();
    let mut ids = Vec::new();
    for (title, content) in [
        ("Alpha note", "common words appear here again"),
        ("Beta note", "common words appear there again"),
        ("Gamma note", "common words appear everywhere again"),
        ("Delta note", "zebrafish words appear somewhere again"),
    ] {
        let r = version(None, None, title, content);
        store
            .insert_memory(&r, &event(EventType::MemoryProposed))
            .unwrap();
        ids.push(r.id);
    }
    let q = |text: &str, match_any: bool| MemoryQuery {
        text: Some(text.to_owned()),
        match_any,
        limit: 10,
        ..MemoryQuery::default()
    };
    // AND finds nothing: no memory has both words.
    assert!(
        store
            .search_memories(&ws(), &q("zebrafish common", false))
            .unwrap()
            .is_empty()
    );
    // OR returns all four; the rare word outranks the common one.
    let hits = store
        .search_memories_scored(&ws(), &q("common zebrafish", true))
        .unwrap();
    assert_eq!(hits.len(), 4);
    assert_eq!(hits[0].0.id, ids[3], "rare word first");
    assert!(hits[0].1 < hits[1].1, "bm25 is lower for the better hit");
    // A scored search without text lists with a zero score.
    let all = store
        .search_memories_scored(
            &ws(),
            &MemoryQuery {
                limit: 10,
                ..MemoryQuery::default()
            },
        )
        .unwrap();
    assert!(all.len() == 4 && all.iter().all(|(_, s)| *s == 0.0));
}

#[test]
fn unknown_repository_scope_is_rejected() {
    let (_d, store) = store();
    let mut r = version(None, None, "T", "C");
    r.scope = MemoryScope::Repository {
        repository_id: RepositoryId::new("ghost").unwrap(),
    };
    let err = store
        .insert_memory(&r, &event(EventType::MemoryProposed))
        .unwrap_err();
    assert!(
        err.to_string().contains("unknown workspace or repository"),
        "{err}"
    );
}

#[test]
fn memories_citing_a_file_or_its_symbols() {
    let (_d, store) = store();
    let backend = RepositoryId::new("backend").unwrap();
    let insert = |r: &MemoryRecord| {
        store
            .insert_memory(r, &event(EventType::MemoryProposed))
            .unwrap();
    };
    // Cites src/users/model.ts by path; approved.
    let by_path = version(None, None, "User model owns ids", "ids are UUIDs");
    insert(&by_path);
    approve(&store, &by_path).unwrap();
    // Cites the symbol `UserService.find` without a path; approved.
    let mut by_symbol = version(None, None, "find never throws", "returns undefined");
    by_symbol.sources = vec![MemorySource {
        kind: Some(SourceKind::Symbol),
        repository_id: Some(backend.clone()),
        symbol: Some("UserService.find".into()),
        ..MemorySource::default()
    }];
    insert(&by_symbol);
    approve(&store, &by_symbol).unwrap();
    // Cites the path but is only proposed.
    let proposed = version(None, None, "unreviewed", "maybe");
    insert(&proposed);

    let titles = |path: &str, symbols: &[&str]| -> Vec<String> {
        let symbols: Vec<String> = symbols.iter().map(|s| s.to_string()).collect();
        let mut t: Vec<String> = store
            .memories_citing(&ws(), &backend, path, &symbols, 10)
            .unwrap()
            .into_iter()
            .map(|m| m.title)
            .collect();
        t.sort();
        t
    };
    assert_eq!(
        titles("src/users/model.ts", &[]),
        vec!["User model owns ids"]
    );
    assert_eq!(
        titles("src/users/service.ts", &["UserService", "UserService.find"]),
        vec!["find never throws"]
    );
    assert!(titles("src/other.ts", &["Other"]).is_empty());
}
