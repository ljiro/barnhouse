use std::path::PathBuf;

use barnhouse_domain::agent::*;
use barnhouse_domain::memory::Actor;
use barnhouse_domain::ports::{AgentStore, FileChangeFilter, OpenMode, StoreError, WorkspaceStore};
use barnhouse_domain::{
    Event, EventType, RepositoryId, WorkingTreeChanges, Workspace, WorkspaceId, WorkspaceName,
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
    (dir, store)
}

fn event(t: EventType) -> Event {
    Event::new(ws(), t, serde_json::json!({}))
}

fn task(title: &str) -> Task {
    let now = Timestamp::now();
    Task {
        id: Uid::new(),
        workspace_id: ws(),
        title: title.into(),
        description: Some("why".into()),
        status: TaskStatus::Open,
        outcome: None,
        repositories: vec![RepositoryId::new("api").unwrap()],
        created_by: Actor::human("lead"),
        created_at: now,
        updated_at: now,
        completed_at: None,
    }
}

fn session(external: &str) -> AgentSession {
    let now = Timestamp::now();
    AgentSession {
        id: Uid::new(),
        workspace_id: ws(),
        client: ClientInfo {
            kind: "claude-code".into(),
            version: None,
        },
        external_id: external.into(),
        task_id: None,
        status: SessionStatus::Active,
        start_source: Some("startup".into()),
        end_reason: None,
        started_at: now,
        last_seen_at: now,
        ended_at: None,
    }
}

#[test]
fn tasks_round_trip_and_update() {
    let (_d, s) = store();
    let mut t = task("Add pagination");
    s.insert_task(&t, &event(EventType::TaskCreated)).unwrap();
    assert_eq!(s.get_task(&t.id).unwrap(), Some(t.clone()));
    t.status = TaskStatus::Done;
    t.outcome = Some("shipped".into());
    t.repositories = vec![];
    t.completed_at = Some(Timestamp::now());
    s.update_task(&t, &event(EventType::TaskUpdated)).unwrap();
    assert_eq!(s.get_task(&t.id).unwrap(), Some(t.clone()));
    let other = task("Fix login");
    s.insert_task(&other, &event(EventType::TaskCreated))
        .unwrap();
    assert_eq!(
        s.list_tasks(&ws(), &[TaskStatus::Open], 10).unwrap(),
        vec![other.clone()]
    );
    assert_eq!(s.list_tasks(&ws(), &[], 10).unwrap().len(), 2);
    assert_eq!(s.list_tasks(&ws(), &[], 1).unwrap().len(), 1);
    let full = t.id.to_string();
    assert_eq!(
        s.find_task_ids(&full[full.len() - 8..]).unwrap(),
        vec![t.id]
    );
    let missing = task("never stored");
    assert!(matches!(
        s.update_task(&missing, &event(EventType::TaskUpdated)),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn focus_is_one_task_per_workspace() {
    let (_d, s) = store();
    let a = task("a");
    let b = task("b");
    s.insert_task(&a, &event(EventType::TaskCreated)).unwrap();
    s.insert_task(&b, &event(EventType::TaskCreated)).unwrap();
    assert_eq!(s.focus(&ws()).unwrap(), None);
    s.set_focus(&ws(), Some(&a.id), Timestamp::now()).unwrap();
    s.set_focus(&ws(), Some(&b.id), Timestamp::now()).unwrap();
    assert_eq!(s.focus(&ws()).unwrap(), Some(b.id));
    assert!(matches!(
        s.set_focus(&ws(), Some(&Uid::new()), Timestamp::now()),
        Err(StoreError::NotFound { .. })
    ));
    s.set_focus(&ws(), None, Timestamp::now()).unwrap();
    assert_eq!(s.focus(&ws()).unwrap(), None);
}

#[test]
fn checkpoints_newest_first() {
    let (_d, s) = store();
    let t = task("a");
    s.insert_task(&t, &event(EventType::TaskCreated)).unwrap();
    let mut cps = Vec::new();
    for i in 0..3 {
        let c = Checkpoint {
            id: Uid::new(),
            task_id: t.id,
            session_id: None,
            summary: format!("step {i}"),
            next_steps: vec!["write tests".into()],
            repositories: vec![RepositoryState {
                repository_id: RepositoryId::new("api").unwrap(),
                branch: Some("main".into()),
                head_commit: Some("abc".into()),
                changes: WorkingTreeChanges::default(),
                error: None,
            }],
            created_by: Actor::human("lead"),
            created_at: Timestamp::now(),
        };
        s.insert_checkpoint(&c, &event(EventType::TaskCheckpointed))
            .unwrap();
        cps.push(c);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let listed = s.list_checkpoints(&t.id, 2).unwrap();
    assert_eq!(listed, vec![cps[2].clone(), cps[1].clone()]);
    assert_eq!(s.count_checkpoints(&t.id).unwrap(), 3);
    let orphan = Checkpoint {
        task_id: Uid::new(),
        id: Uid::new(),
        ..cps[0].clone()
    };
    assert!(matches!(
        s.insert_checkpoint(&orphan, &event(EventType::TaskCheckpointed)),
        Err(StoreError::NotFound { .. })
    ));
}

#[test]
fn sessions_and_file_changes() {
    let (_d, s) = store();
    let t = task("a");
    s.insert_task(&t, &event(EventType::TaskCreated)).unwrap();
    let mut sess = session("ext-1");
    s.save_session(&sess, Some(&event(EventType::AgentSessionStarted)))
        .unwrap();
    assert_eq!(
        s.find_session(&ws(), "claude-code", "ext-1").unwrap(),
        Some(sess.clone())
    );
    assert_eq!(s.find_session(&ws(), "other", "ext-1").unwrap(), None);
    // The same client session cannot be recorded twice under different ids.
    assert!(matches!(
        s.save_session(&session("ext-1"), None),
        Err(StoreError::Conflict(_))
    ));
    sess.task_id = Some(t.id);
    sess.last_seen_at = Timestamp::now();
    s.save_session(&sess, None).unwrap();
    assert_eq!(
        s.list_sessions(&ws(), true, Some(&t.id), 10).unwrap(),
        vec![sess.clone()]
    );

    let change = |path: &str, task_id: Option<Uid>| FileChange {
        session_id: sess.id,
        task_id,
        repository_id: RepositoryId::new("api").unwrap(),
        path: path.into(),
        tool: Some("Edit".into()),
        count: 1,
        first_at: Timestamp::now(),
        last_at: Timestamp::now(),
    };
    s.record_file_changes(&[change("src/a.ts", Some(t.id)), change("src/b.ts", None)])
        .unwrap();
    s.record_file_changes(&[change("src/a.ts", Some(t.id)), change("src/b.ts", None)])
        .unwrap();
    let all = s
        .list_file_changes(&FileChangeFilter {
            session_id: Some(sess.id),
            limit: 10,
            ..FileChangeFilter::default()
        })
        .unwrap();
    assert_eq!(all.len(), 2);
    assert!(all.iter().all(|c| c.count == 2), "{all:?}");
    let for_task = s
        .list_file_changes(&FileChangeFilter {
            task_id: Some(t.id),
            limit: 10,
            ..FileChangeFilter::default()
        })
        .unwrap();
    assert_eq!(for_task.len(), 1);
    let later = s
        .list_file_changes(&FileChangeFilter {
            task_id: Some(t.id),
            since: Some(Timestamp::parse("2999-01-01T00:00:00Z").unwrap()),
            limit: 10,
            ..FileChangeFilter::default()
        })
        .unwrap();
    assert!(later.is_empty());
    let mut stray = change("x", None);
    stray.session_id = Uid::new();
    assert!(matches!(
        s.record_file_changes(&[stray]),
        Err(StoreError::NotFound { .. })
    ));
}

fn activity(
    kind: barnhouse_domain::activity::ActivityKind,
    at: &str,
) -> barnhouse_domain::activity::NewActivity {
    barnhouse_domain::activity::NewActivity {
        workspace_id: ws(),
        occurred_at: Timestamp::parse(at).unwrap(),
        source: barnhouse_domain::activity::ActivitySource::Hook,
        kind,
        actor: "claude-code".into(),
        session_id: None,
        task_id: None,
        tool: Some("Read".into()),
        target: Some("api:src/a.ts".into()),
        summary: None,
        result_count: None,
        packet_id: None,
        duration_ms: Some(3),
        is_error: false,
    }
}

#[test]
fn activity_is_listed_newest_first_and_pruned() {
    use barnhouse_domain::activity::ActivityKind;
    use barnhouse_domain::ports::ActivityFilter;
    let (_d, s) = store();
    s.insert_activity(&[
        activity(ActivityKind::SessionStarted, "2026-01-01T00:00:00Z"),
        activity(ActivityKind::FileRead, "2026-11-01T00:00:00Z"),
        activity(ActivityKind::FileEdit, "2026-11-02T00:00:00Z"),
        activity(ActivityKind::ToolCall, "2026-11-03T00:00:00Z"),
    ])
    .unwrap();
    let all = s
        .list_activity(
            &ws(),
            &ActivityFilter {
                limit: 10,
                ..ActivityFilter::default()
            },
        )
        .unwrap();
    assert_eq!(all.len(), 4);
    assert_eq!(all[0].entry.kind, ActivityKind::ToolCall);
    assert_eq!(
        all[3].entry,
        activity(ActivityKind::SessionStarted, "2026-01-01T00:00:00Z")
    );
    let newer = s
        .list_activity(
            &ws(),
            &ActivityFilter {
                after_id: Some(all[1].id),
                limit: 10,
                ..ActivityFilter::default()
            },
        )
        .unwrap();
    assert_eq!(newer.len(), 1);
    // Older than the cut-off, then beyond the newest two.
    let removed = s
        .prune_activity(&ws(), Timestamp::parse("2026-06-01T00:00:00Z").unwrap(), 2)
        .unwrap();
    assert_eq!(removed, 2);
    let left = s
        .list_activity(
            &ws(),
            &ActivityFilter {
                limit: 10,
                ..ActivityFilter::default()
            },
        )
        .unwrap();
    let kinds: Vec<_> = left.iter().map(|e| e.entry.kind).collect();
    assert_eq!(kinds, vec![ActivityKind::ToolCall, ActivityKind::FileEdit]);
}

#[test]
fn deliveries_are_per_session_and_replaced() {
    let (_d, s) = store();
    let a = session("ext-a");
    let b = session("ext-b");
    s.save_session(&a, None).unwrap();
    s.save_session(&b, None).unwrap();
    let keys = vec!["memory:1".to_owned(), "dependents:api:x.ts".to_owned()];
    assert!(s.delivered(&a.id, &keys).unwrap().is_empty());
    s.record_delivered(&a.id, &[("memory:1".into(), "v1".into())], Timestamp::now())
        .unwrap();
    s.record_delivered(&a.id, &[("memory:1".into(), "v2".into())], Timestamp::now())
        .unwrap();
    let got = s.delivered(&a.id, &keys).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got["memory:1"], "v2");
    assert!(s.delivered(&b.id, &keys).unwrap().is_empty());
}

fn day_ago() -> Timestamp {
    Timestamp::now().minus_days(SESSION_IDLE_DAYS)
}

#[test]
fn idle_sessions_expire_and_are_not_attributed_to_a_reused_process() {
    let (_d, s) = store();
    let mut idle = session("idle");
    idle.last_seen_at = Timestamp::now().minus_days(2);
    let fresh = session("fresh");
    s.save_session(&idle, None).unwrap();
    s.save_session(&fresh, None).unwrap();
    s.record_session_processes(&idle.id, &[4242], Timestamp::now())
        .unwrap();
    // Not attributed even before anything has marked it.
    assert!(
        s.session_for_process(&ws(), 4242, day_ago())
            .unwrap()
            .is_none()
    );

    assert_eq!(
        s.expire_sessions(&ws(), day_ago(), Timestamp::now())
            .unwrap(),
        1
    );
    let mut got = s
        .find_session(&ws(), "claude-code", "idle")
        .unwrap()
        .unwrap();
    assert_eq!(got.status, SessionStatus::Ended);
    assert_eq!(got.end_reason.as_deref(), Some(SESSION_EXPIRED));
    assert!(got.ended_at.is_some());
    assert_eq!(s.list_sessions(&ws(), true, None, 10).unwrap().len(), 1);

    assert!(got.reactivate_if_expired());
    assert_eq!(got.status, SessionStatus::Active);
    assert!(got.ended_at.is_none() && got.end_reason.is_none());
    assert!(!got.reactivate_if_expired());
}

#[test]
fn sessions_are_found_by_client_process() {
    let (_d, s) = store();
    let first = session("s1");
    s.save_session(&first, None).unwrap();
    let t0 = Timestamp::now();
    s.record_session_processes(&first.id, &[4242, 1, 77], t0)
        .unwrap();
    assert_eq!(
        s.session_for_process(&ws(), 4242, day_ago())
            .unwrap()
            .unwrap()
            .id,
        first.id
    );
    assert_eq!(
        s.session_for_process(&ws(), 77, day_ago())
            .unwrap()
            .unwrap()
            .id,
        first.id
    );
    assert!(
        s.session_for_process(&ws(), 1, day_ago())
            .unwrap()
            .is_none(),
        "pid 1 is never recorded"
    );
    assert!(
        s.session_for_process(&ws(), 999, day_ago())
            .unwrap()
            .is_none()
    );

    // `/clear` in the same client: a newer session for the same process wins.
    let second = session("s2");
    s.save_session(&second, None).unwrap();
    s.record_session_processes(&second.id, &[4242], Timestamp::now())
        .unwrap();
    assert_eq!(
        s.session_for_process(&ws(), 4242, day_ago())
            .unwrap()
            .unwrap()
            .id,
        second.id
    );

    // Ended sessions are not attributed.
    let mut ended = second.clone();
    ended.status = SessionStatus::Ended;
    ended.ended_at = Some(Timestamp::now());
    s.save_session(&ended, None).unwrap();
    assert_eq!(
        s.session_for_process(&ws(), 4242, day_ago())
            .unwrap()
            .unwrap()
            .id,
        first.id
    );
    assert!(
        s.record_session_processes(&Uid::new(), &[5], Timestamp::now())
            .is_err()
    );
}
