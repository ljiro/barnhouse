use std::path::Path;

use barnhouse_domain::ports::{OpenMode, RetentionCutoffs, RetentionReport};
use barnhouse_shared::Timestamp;

use crate::SqliteStore;
use crate::maintenance::maintain_retaining;

const OLD: &str = "2020-01-01T00:00:00.000Z";

/// Old records: some tied to an open task, a checkpoint, feedback, a
/// follow-up packet, activity or file changes; some free.
fn seed(database: &Path) -> SqliteStore {
    let store = SqliteStore::open(database, OpenMode::CreateIfMissing).unwrap();
    let packet = |id: &str, parent: &str, task: &str| {
        format!(
            "INSERT INTO context_packets VALUES ('{id}', 'w', {parent}, {task}, NULL, '{{}}',
             '{{}}', 0, 0, 0, '{OLD}');"
        )
    };
    let session = |id: &str, status: &str, task: &str| {
        format!(
            "INSERT INTO agent_sessions VALUES ('{id}', 'w', 'c', NULL, '{id}', {task},
             '{status}', NULL, NULL, '{OLD}', '{OLD}', NULL);
             INSERT INTO context_deliveries (session_id, item_key, fingerprint, delivered_at) VALUES ('{id}', 'k', 'f', '{OLD}');"
        )
    };
    let mut sql =
        format!("INSERT INTO workspaces VALUES ('w', 'W', '/w', '{{}}', '{OLD}', '{OLD}');");
    for (id, status) in [("task-open-0001", "blocked"), ("task-done-0002", "done")] {
        sql += &format!(
            "INSERT INTO tasks VALUES ('{id}', 'w', 't', NULL, '{status}', NULL, 'human', 'h',
             '{OLD}', '{OLD}', NULL);
             INSERT INTO events VALUES ('e-{id}', 'w', '{id}', 'x', '{{}}', '{OLD}');"
        );
    }
    sql += &packet("free", "NULL", "NULL");
    sql += &packet("done", "NULL", "'task-done-0002'");
    sql += &packet("open", "NULL", "'open-0001'");
    sql += &packet("rated", "NULL", "NULL");
    sql += &packet("parent", "NULL", "NULL");
    sql += &packet("child", "'parent'", "NULL");
    sql += &packet("rated-parent", "NULL", "NULL");
    sql += &packet("rated-child", "'rated-parent'", "NULL");
    for id in ["rated", "rated-child", "open"] {
        sql += &format!(
            "INSERT INTO context_feedback VALUES (NULL, '{id}', 'k', 'useful', NULL, 'human',
             'h', '{OLD}');"
        );
    }
    sql += &session("free", "ended", "NULL");
    sql += &session("working", "ended", "'task-open-0001'");
    sql += &session("checkpointed", "ended", "NULL");
    sql += &session("busy", "ended", "NULL");
    sql += &session("changed", "ended", "'task-done-0002'");
    sql += &session("idle", "active", "NULL");
    sql += &format!(
        "INSERT INTO checkpoints VALUES ('c', 'task-done-0002', 'checkpointed', 's', '[]',
         '[]', 'human', 'h', '{OLD}');
         INSERT INTO activity (workspace_id, occurred_at, source, kind, actor, session_id)
         VALUES ('w', '{OLD}', 'hook', 'tool_used', 'c', 'busy');"
    );
    for id in ["changed", "checkpointed", "working"] {
        sql += &format!(
            "INSERT INTO file_changes VALUES (NULL, '{id}', NULL, 'r', 'p', NULL, 1, '{OLD}',
             '{OLD}');"
        );
    }
    store.conn.execute_batch(&sql).unwrap();
    store
}

fn ids(store: &SqliteStore, table: &str) -> Vec<String> {
    let mut stmt = store
        .conn
        .prepare(&format!("SELECT id FROM {table} ORDER BY id"))
        .unwrap();
    stmt.query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

fn all(before: Timestamp) -> RetentionCutoffs {
    RetentionCutoffs {
        packets: Some(before),
        feedback: None,
        events: Some(before),
        file_changes: Some(before),
        deliveries: Some(before),
        sessions: Some(before),
    }
}

#[test]
fn nothing_is_deleted_unless_set() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("b.db");
    let store = seed(&db);
    let report = maintain_retaining(&db, false, &RetentionCutoffs::default()).unwrap();
    assert_eq!(report.retention, RetentionReport::default());
    assert_eq!(report.expired_sessions, 1);
    assert_eq!(ids(&store, "context_packets").len(), 8);
    assert_eq!(ids(&store, "agent_sessions").len(), 6);
}

#[test]
fn tied_records_are_kept_and_a_dry_run_only_counts() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("b.db");
    let store = seed(&db);
    // Nothing is older than a cut-off before the records.
    let early = Timestamp::parse("2019-01-01T00:00:00Z").unwrap();
    let report = maintain_retaining(&db, false, &all(early)).unwrap();
    assert_eq!(report.retention, RetentionReport::default());

    let cutoffs = all(Timestamp::now());
    let dry = maintain_retaining(&db, true, &cutoffs).unwrap();
    assert_eq!(ids(&store, "context_packets").len(), 8);
    let done = maintain_retaining(&db, false, &cutoffs).unwrap();
    assert_eq!(dry.retention, done.retention);

    // `free`, `done`, `child` and then its freed `parent`.
    assert_eq!(done.retention.packets, 4);
    assert_eq!(
        ids(&store, "context_packets"),
        ["open", "rated", "rated-child", "rated-parent"]
    );
    assert_eq!(done.retention.events, 1);
    assert_eq!(ids(&store, "events"), ["e-task-open-0001"]);
    assert_eq!(done.retention.file_changes, 1);
    // `changed` goes once its file changes have; activity keeps `busy`.
    assert_eq!(done.retention.sessions, 3);
    assert_eq!(
        ids(&store, "agent_sessions"),
        ["busy", "checkpointed", "working"]
    );
    assert_eq!(done.retention.deliveries, 4);
}

#[test]
fn old_feedback_frees_its_packet_except_for_open_tasks() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("b.db");
    let store = seed(&db);
    let before = Some(Timestamp::now());
    let report = maintain_retaining(
        &db,
        false,
        &RetentionCutoffs {
            packets: before,
            feedback: before,
            ..RetentionCutoffs::default()
        },
    )
    .unwrap();
    assert_eq!(report.retention.feedback, 2);
    assert_eq!(report.retention.packets, 7);
    assert_eq!(ids(&store, "context_packets"), ["open"]);
}
