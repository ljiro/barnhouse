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
        Err(StoreError::RecordNotFound(_))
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
        Err(StoreError::RecordNotFound(_))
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
        Err(StoreError::RecordNotFound(_))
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
        Err(StoreError::RecordNotFound(_))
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
    assert!(s.delivered(&a.id, "", &keys).unwrap().is_empty());
    s.record_delivered(
        &a.id,
        "",
        &[("memory:1".into(), "v1".into())],
        Timestamp::now(),
    )
    .unwrap();
    s.record_delivered(
        &a.id,
        "",
        &[("memory:1".into(), "v2".into())],
        Timestamp::now(),
    )
    .unwrap();
    let got = s.delivered(&a.id, "", &keys).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got["memory:1"], "v2");
    assert!(s.delivered(&b.id, "", &keys).unwrap().is_empty());
}

/// A subagent has its own conversation: what the main agent was given is
/// not what it was given. Counting, forgetting and the notes after a
/// compaction concern the main agent only.
#[test]
fn deliveries_are_per_agent_of_a_session() {
    let (_d, s) = store();
    let a = session("ext-agents");
    s.save_session(&a, None).unwrap();
    let keys = vec!["memory:1".to_owned(), "dependents:api:x.ts".to_owned()];
    let at = Timestamp::now();
    s.record_delivered(&a.id, "", &[("dependents:api:x.ts".into(), "m".into())], at)
        .unwrap();
    assert!(s.delivered(&a.id, "agent-1", &keys).unwrap().is_empty());
    s.record_delivered(
        &a.id,
        "agent-1",
        &[
            ("dependents:api:x.ts".into(), "s1".into()),
            ("memory:1".into(), "s1".into()),
        ],
        at,
    )
    .unwrap();
    s.record_delivered(
        &a.id,
        "agent-2",
        &[("dependents:api:x.ts".into(), "s2".into())],
        at,
    )
    .unwrap();
    assert_eq!(s.delivered(&a.id, "", &keys).unwrap().len(), 1);
    assert_eq!(s.delivered(&a.id, "agent-1", &keys).unwrap().len(), 2);
    assert_eq!(
        s.delivered(&a.id, "agent-2", &keys).unwrap()["dependents:api:x.ts"],
        "s2"
    );
    assert_eq!(s.count_delivered(&a.id, "", "dependents:").unwrap(), 1);
    assert_eq!(
        s.count_delivered(&a.id, "agent-1", "dependents:").unwrap(),
        1
    );
    // The parent compacting forgets its own memories, not a subagent's.
    s.forget_delivered(&a.id, "memory:").unwrap();
    assert_eq!(s.delivered(&a.id, "agent-1", &keys).unwrap().len(), 2);
    assert_eq!(s.delivered_keys(&a.id, "dependents:", 10).unwrap().len(), 1);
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
    // Earlier than the second session's, whatever the clock's resolution.
    let t0 = Timestamp::now().minus_days(1);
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

/// A store holding an idle session, a session of the hook with a delivery,
/// and old activity: what a session start touches.
fn hook_fixture() -> (tempfile::TempDir, SqliteStore, AgentSession, AgentSession) {
    let (d, s) = store();
    let mut idle = session("idle");
    idle.last_seen_at = day_ago().minus_days(1);
    s.save_session(&idle, None).unwrap();
    let known = session("hooked");
    s.save_session(&known, None).unwrap();
    s.record_delivered(
        &known.id,
        "",
        &[
            ("memory:1".into(), "v1".into()),
            ("dependents:a".into(), "d1".into()),
        ],
        Timestamp::now(),
    )
    .unwrap();
    s.insert_activity(&[activity(
        barnhouse_domain::activity::ActivityKind::FileRead,
        "2020-01-01T00:00:00Z",
    )])
    .unwrap();
    (d, s, idle, known)
}

/// A hook outcome touching every table `apply_hook_writes` can write.
fn full_hook_writes(s: &SqliteStore, known: &AgentSession) -> barnhouse_domain::ports::HookWrites {
    use barnhouse_domain::ports::HookWrites;
    // Fixed, so two stores given the same writes can be compared.
    let now = Timestamp::parse("2026-06-01T00:00:00Z").unwrap();
    let mut seen = session("hooked");
    seen.last_seen_at = now;
    let found = s.find_session(&ws(), "claude-code", "hooked").unwrap();
    let expected = AgentSession::touched(found, &seen);
    assert_eq!(expected.id, known.id);
    let mut ended = expected.clone();
    ended.status = SessionStatus::Ended;
    ended.end_reason = Some("logout".into());
    ended.ended_at = Some(now);
    let mut w = HookWrites::new(seen, expected);
    w.save = Some(ended);
    w.events = vec![event(EventType::AgentSessionEnded)];
    w.expire_idle = Some((ws(), day_ago(), now));
    w.forget_delivered = Some("memory:".into());
    w.file_changes = vec![FileChange {
        session_id: known.id,
        task_id: None,
        repository_id: RepositoryId::new("api").unwrap(),
        path: "src/a.ts".into(),
        tool: Some("Edit".into()),
        count: 1,
        first_at: now,
        last_at: now,
    }];
    w.delivered = vec![("dependents:b".into(), "d2".into())];
    w.delivered_at = now;
    w.activity = vec![activity(
        barnhouse_domain::activity::ActivityKind::FileEdit,
        "2026-01-01T00:00:00Z",
    )];
    w.prune_activity = Some((ws(), Timestamp::parse("2021-01-01T00:00:00Z").unwrap(), 100));
    w
}

#[derive(Debug, PartialEq)]
struct Rows {
    sessions: Vec<AgentSession>,
    changes: Vec<FileChange>,
    deliveries: Vec<(String, String)>,
    activity: Vec<barnhouse_domain::activity::NewActivity>,
    events: u64,
}

fn rows(s: &SqliteStore, known: &AgentSession) -> Rows {
    let keys: Vec<String> = ["memory:1", "dependents:a", "dependents:b"]
        .map(String::from)
        .into();
    let mut deliveries: Vec<_> = s
        .delivered(&known.id, "", &keys)
        .unwrap()
        .into_iter()
        .collect();
    deliveries.sort();
    let mut sessions = s.list_sessions(&ws(), false, None, 10).unwrap();
    sessions.sort_by(|a, b| a.external_id.cmp(&b.external_id));
    Rows {
        sessions,
        changes: s
            .list_file_changes(&FileChangeFilter {
                limit: 10,
                ..FileChangeFilter::default()
            })
            .unwrap()
            .into_iter()
            .map(|mut c| {
                c.first_at = Timestamp::parse("2026-01-01T00:00:00Z").unwrap();
                c.last_at = c.first_at;
                c
            })
            .collect(),
        deliveries,
        activity: s
            .list_activity(
                &ws(),
                &barnhouse_domain::ports::ActivityFilter {
                    after_id: None,
                    session_id: None,
                    limit: 10,
                },
            )
            .unwrap()
            .into_iter()
            .map(|e| e.entry)
            .collect(),
        events: s.count_events(&ws()).unwrap(),
    }
}

#[test]
fn one_hook_transaction_stores_what_the_separate_calls_do() {
    let (_d1, one, _, known) = hook_fixture();
    let (_d2, many, _, known2) = hook_fixture();
    let w1 = full_hook_writes(&one, &known);
    let w2 = full_hook_writes(&many, &known2);

    let stored = one.apply_hook_writes(&w1).unwrap().unwrap();
    assert_eq!(Some(&stored), w1.save.as_ref());

    // The same writes, one call each.
    let touched = many.touch_session(&w2.seen).unwrap();
    assert_eq!(touched, w2.expected);
    many.save_session(w2.save.as_ref().unwrap(), Some(&w2.events[0]))
        .unwrap();
    let (ws_id, idle_before, at) = w2.expire_idle.clone().unwrap();
    many.expire_sessions(&ws_id, idle_before, at).unwrap();
    many.forget_delivered(&known2.id, "memory:").unwrap();
    many.record_file_changes(&w2.file_changes).unwrap();
    many.record_delivered(&known2.id, &w2.agent, &w2.delivered, w2.delivered_at)
        .unwrap();
    many.insert_activity(&w2.activity).unwrap();
    let (ws_id, before, keep) = w2.prune_activity.clone().unwrap();
    many.prune_activity(&ws_id, before, keep).unwrap();

    let got = rows(&one, &known);
    let want = rows(&many, &known2);
    // Ids differ between the two fixtures; compare everything else.
    let same = Uid::new();
    let strip = |mut r: Rows| {
        for x in &mut r.sessions {
            x.id = same;
            // The fixtures were built at different moments.
            x.started_at = Timestamp::parse("2026-01-01T00:00:00Z").unwrap();
            if x.external_id == "idle" {
                x.last_seen_at = x.started_at;
            }
        }
        for c in &mut r.changes {
            c.session_id = same;
        }
        for a in &mut r.activity {
            a.session_id = None;
        }
        r
    };
    let (got, want) = (strip(got), strip(want));
    assert_eq!(got, want);
    // Spot checks that the comparison saw the writes.
    assert_eq!(got.changes.len(), 1);
    assert_eq!(
        got.deliveries
            .iter()
            .map(|d| d.0.as_str())
            .collect::<Vec<_>>(),
        ["dependents:a", "dependents:b"]
    );
    assert_eq!(got.activity.len(), 1, "the old entry is pruned");
    assert!(
        got.sessions
            .iter()
            .any(|s| s.external_id == "idle" && s.end_reason.as_deref() == Some("expired"))
    );
}

#[test]
fn a_failing_hook_write_leaves_nothing_behind() {
    let (_d, s, _, known) = hook_fixture();
    let before = rows(&s, &known);
    let mut w = full_hook_writes(&s, &known);
    // The session start and end, events, deliveries and activity all
    // precede this change in the transaction; the stray session id makes it
    // fail on its foreign key.
    w.file_changes[0].session_id = Uid::new();
    assert!(matches!(
        s.apply_hook_writes(&w),
        Err(StoreError::RecordNotFound(_))
    ));
    assert_eq!(rows(&s, &known), before);
}

#[test]
fn a_session_that_changed_since_the_plan_is_not_written() {
    let (_d, s, _, known) = hook_fixture();
    let w = full_hook_writes(&s, &known);
    // Another process ends the session after the plan's reads.
    let mut ended = known.clone();
    ended.status = SessionStatus::Ended;
    ended.end_reason = Some("logout".into());
    ended.ended_at = Some(Timestamp::now());
    s.save_session(&ended, None).unwrap();
    let before = rows(&s, &known);
    assert_eq!(s.apply_hook_writes(&w).unwrap(), None);
    assert_eq!(rows(&s, &known), before);
}

#[test]
fn a_touch_only_hook_adds_an_unknown_session() {
    let (_d, s) = store();
    let seen = session("new");
    let expected = AgentSession::touched(None, &seen);
    let w = barnhouse_domain::ports::HookWrites::new(seen.clone(), expected);
    assert_eq!(s.apply_hook_writes(&w).unwrap(), Some(seen.clone()));
    assert_eq!(
        s.find_session(&ws(), "claude-code", "new").unwrap(),
        Some(seen)
    );
}

/// Migration 0020: a v19 database keeps what its sessions were given, as
/// the main agent's deliveries, and then takes a subagent's alongside them.
#[test]
fn delivery_agents_migration_keeps_existing_rows_as_the_main_agent() {
    use std::path::Path;
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/databases/schema-v19-sample.db");
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("state/barnhouse.db");
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    std::fs::copy(&fixture, &db).unwrap();
    {
        let conn = rusqlite::Connection::open(&db).unwrap();
        let ws: String = conn
            .query_row("SELECT id FROM workspaces LIMIT 1", [], |r| r.get(0))
            .unwrap();
        conn.execute(
            "INSERT INTO agent_sessions VALUES ('s-old', ?1, 'claude-code', NULL, 'ext-old', NULL,
                 'active', NULL, NULL, '2026-12-01T00:00:00.000Z', '2026-12-01T00:00:00.000Z', NULL)",
            [&ws],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO context_deliveries VALUES ('s-old', 'dependents:r:p', 'fp', '2026-12-02T00:00:00.000Z')",
            [],
        )
        .unwrap();
    }
    let s = SqliteStore::open(&db, OpenMode::ExistingOnly).unwrap();
    let primary_key: Vec<String> = s
        .conn
        .prepare(
            "SELECT name FROM pragma_table_info('context_deliveries') WHERE pk > 0 ORDER BY pk",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(primary_key, ["session_id", "agent_id", "item_key"]);

    let (agent, fingerprint): (String, String) = s
        .conn
        .query_row(
            "SELECT agent_id, fingerprint FROM context_deliveries WHERE session_id = 's-old'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((agent.as_str(), fingerprint.as_str()), ("", "fp"));
    s.conn
        .execute(
            "INSERT INTO context_deliveries VALUES ('s-old', 'agent-1', 'dependents:r:p', 'fp2', '2026-12-03T00:00:00.000Z')",
            [],
        )
        .unwrap();
    let n: i64 = s
        .conn
        .query_row(
            "SELECT COUNT(*) FROM context_deliveries WHERE session_id = 's-old'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 2, "the subagent's row sits beside the main agent's");
}

#[test]
fn hooks_enforce_the_activity_count_cap_only_every_256_rows() {
    use barnhouse_domain::ports::HookWrites;
    let (_d, s, _, _) = hook_fixture(); // activity row id 1
    let rows = |s: &SqliteStore| -> i64 {
        s.conn
            .query_row("SELECT COUNT(*) FROM activity", [], |r| r.get(0))
            .unwrap()
    };
    let hook = |s: &SqliteStore| {
        let seen = session("hooked");
        let found = s.find_session(&ws(), "claude-code", "hooked").unwrap();
        let expected = AgentSession::touched(found, &seen);
        let mut w = HookWrites::new(seen, expected);
        w.activity = vec![activity(
            barnhouse_domain::activity::ActivityKind::FileEdit,
            "2026-06-01T00:00:00Z",
        )];
        // Retention far in the past: only the count cap can delete.
        w.prune_activity = Some((ws(), Timestamp::parse("2000-01-01T00:00:00Z").unwrap(), 3));
        assert!(s.apply_hook_writes(&w).unwrap().is_some());
    };
    for _ in 0..10 {
        hook(&s);
    }
    assert_eq!(rows(&s), 11, "no cap check yet: ids 2..=11");
    for _ in 0..244 {
        hook(&s);
    }
    assert_eq!(rows(&s), 255);
    hook(&s); // row id 256
    assert_eq!(rows(&s), 3, "the cap is enforced when ids cross 256");
    for _ in 0..10 {
        hook(&s);
    }
    assert_eq!(rows(&s), 13, "and not again until the next multiple");
    // The explicit prune (maintenance, `barnhouse` commands) stays exact.
    s.prune_activity(&ws(), Timestamp::parse("2000-01-01T00:00:00Z").unwrap(), 3)
        .unwrap();
    assert_eq!(rows(&s), 3);
}
