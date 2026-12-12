use std::path::PathBuf;

use barnhouse_domain::ports::{ContextStore, OpenMode, WorkspaceStore};
use barnhouse_domain::{Event, EventType, RepositoryId, Workspace, WorkspaceId, WorkspaceName};
use barnhouse_shared::Timestamp;

use crate::SqliteStore;

const NOW: &str = "2026-12-10T12:00:00.000Z";

fn ws() -> WorkspaceId {
    WorkspaceId::new("w").unwrap()
}

fn repo() -> RepositoryId {
    RepositoryId::new("api").unwrap()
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
        .conn
        .execute_batch(
            "INSERT INTO workspaces VALUES ('x', 'X', '/x', '{}', '2026-01-01T00:00:00.000Z',
                 '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
    (dir, store)
}

/// Seconds-precision timestamp `days` before `NOW`.
fn ago(days: f64) -> String {
    let now = Timestamp::parse(NOW).unwrap().unix_seconds();
    #[allow(clippy::cast_possible_truncation)]
    let at = now - (days * 86_400.0) as i64;
    rusqlite::Connection::open_in_memory()
        .unwrap()
        .query_row(
            "SELECT strftime('%Y-%m-%dT%H:%M:%S.000Z', ?1, 'unixepoch')",
            [at],
            |r| r.get(0),
        )
        .unwrap()
}

fn session(s: &SqliteStore, workspace: &str, id: &str, external: &str) {
    s.conn
        .execute(
            "INSERT INTO agent_sessions VALUES (?1, ?2, 'c', NULL, ?3, NULL, 'active', NULL,
                 NULL, '2026-12-01T00:00:00.000Z', '2026-12-01T00:00:00.000Z', NULL)",
            rusqlite::params![id, workspace, external],
        )
        .unwrap();
}

fn act(s: &SqliteStore, workspace: &str, kind: &str, session: &str, target: &str, at: &str) {
    s.conn
        .execute(
            "INSERT INTO activity (workspace_id, occurred_at, source, kind, actor, session_id, target)
             VALUES (?1, ?2, 'hook', ?3, 'c', ?4, ?5)",
            rusqlite::params![workspace, at, kind, session, target],
        )
        .unwrap();
}

fn packet(s: &SqliteStore, id: &str, session_ref: Option<&str>, at: &str, paths: &[&str]) {
    let items: Vec<_> = paths
        .iter()
        .map(|p| serde_json::json!({"evidence": {"repository_id": "api", "path": p}}))
        .collect();
    s.conn
        .execute(
            "INSERT INTO context_packets (id, workspace_id, parent_id, task_ref, session_ref,
                 request_json, packet_json, item_count, estimated_tokens, token_budget, created_at)
             VALUES (?1, 'w', NULL, NULL, ?2, '{}', ?3, 1, 1, 1, ?4)",
            rusqlite::params![
                id,
                session_ref,
                serde_json::json!({"items": items}).to_string(),
                at
            ],
        )
        .unwrap();
}

fn access(
    s: &SqliteStore,
    paths: &[&str],
    exclude: Option<&str>,
) -> std::collections::BTreeMap<String, f64> {
    let paths: Vec<String> = paths.iter().map(|p| (*p).to_owned()).collect();
    s.agent_access(
        &ws(),
        &repo(),
        &paths,
        Timestamp::parse(NOW).unwrap(),
        14.0,
        exclude,
    )
    .unwrap()
}

#[test]
fn a_file_shown_then_read_counts_nothing_and_read_then_shown_counts_one() {
    let (_d, s) = store();
    session(&s, "w", "s1", "e1");
    session(&s, "w", "s2", "e2");
    session(&s, "w", "s3", "e3");
    session(&s, "w", "s4", "e4");
    // s1: delivered before the read.
    s.conn
        .execute_batch(&format!(
            "INSERT INTO context_deliveries (session_id, item_key, fingerprint, delivered_at) VALUES ('s1', 'file:api:src/a.ts', 'seen', '{}');",
            ago(2.0)
        ))
        .unwrap();
    act(&s, "w", "file_read", "s1", "api:src/a.ts", &ago(1.0));
    // s2: read first, delivered afterwards.
    act(&s, "w", "file_read", "s2", "api:src/b.ts", &ago(1.0));
    s.conn
        .execute_batch(&format!(
            "INSERT INTO context_deliveries (session_id, item_key, fingerprint, delivered_at) VALUES ('s2', 'file:api:src/b.ts', 'seen', '{}');",
            ago(0.5)
        ))
        .unwrap();
    // s3: a packet linked through the activity timeline showed it first.
    packet(&s, "p3", None, &ago(2.0), &["src/c.ts"]);
    act(&s, "w", "tool_call", "s3", "x", &ago(2.0));
    s.conn
        .execute(
            "UPDATE activity SET packet_id = 'p3' WHERE session_id = 's3'",
            [],
        )
        .unwrap();
    act(&s, "w", "file_edit", "s3", "api:src/c.ts", &ago(1.0));
    // s4: a packet linked by session_ref showed it first.
    packet(&s, "p4", Some("e4"), &ago(2.0), &["src/d.ts"]);
    act(&s, "w", "file_read", "s4", "api:src/d.ts", &ago(1.0));

    let got = access(&s, &["src/a.ts", "src/b.ts", "src/c.ts", "src/d.ts"], None);
    assert!(!got.contains_key("src/a.ts"), "{got:?}");
    assert!(got["src/b.ts"] > 0.9, "{got:?}");
    assert!(!got.contains_key("src/c.ts"), "{got:?}");
    assert!(!got.contains_key("src/d.ts"), "{got:?}");
}

#[test]
fn sessions_decay_and_count_once_per_file() {
    let (_d, s) = store();
    for (i, id) in ["s1", "s2", "s3"].iter().enumerate() {
        session(&s, "w", id, &format!("e{i}"));
    }
    // Today, and one half-life (14 days) ago: 1 + 0.5. Repeats in a session
    // count once, from the first.
    act(&s, "w", "file_read", "s1", "api:src/a.ts", &ago(0.0));
    act(&s, "w", "file_edit", "s1", "api:src/a.ts", &ago(0.0));
    act(&s, "w", "file_read", "s2", "api:src/a.ts", &ago(14.0));
    act(&s, "w", "file_read", "s2", "api:src/a.ts", &ago(1.0));
    act(&s, "w", "file_read", "s3", "api:src/b.ts", &ago(28.0));
    // Other kinds do not count.
    act(&s, "w", "tool_used", "s3", "api:src/c.ts", &ago(0.0));
    let got = access(
        &s,
        &["src/a.ts", "src/b.ts", "src/c.ts", "src/none.ts"],
        None,
    );
    assert!((got["src/a.ts"] - 1.5).abs() < 1e-6, "{got:?}");
    assert!((got["src/b.ts"] - 0.25).abs() < 1e-6, "{got:?}");
    assert!(!got.contains_key("src/c.ts") && !got.contains_key("src/none.ts"));
}

#[test]
fn other_workspaces_repositories_and_the_current_session_are_left_out() {
    let (_d, s) = store();
    session(&s, "w", "s1", "mine");
    session(&s, "w", "s2", "other");
    session(&s, "x", "sx", "foreign");
    act(&s, "w", "file_read", "s1", "api:src/a.ts", &ago(1.0));
    act(&s, "w", "file_read", "s2", "api:src/b.ts", &ago(1.0));
    act(&s, "x", "file_read", "sx", "api:src/b.ts", &ago(1.0));
    act(&s, "w", "file_read", "s2", "web:src/b.ts", &ago(1.0));
    let got = access(&s, &["src/a.ts", "src/b.ts"], Some("mine"));
    assert!(!got.contains_key("src/a.ts"), "{got:?}");
    assert!(got["src/b.ts"] < 1.0, "one session only: {got:?}");
    let all = access(&s, &["src/a.ts", "src/b.ts"], None);
    assert!(all.contains_key("src/a.ts"));
}

#[test]
fn the_query_uses_the_workspace_index_and_runs_at_fifty_thousand_rows() {
    let (_d, s) = store();
    session(&s, "w", "s1", "e1");
    let tx = s.conn.unchecked_transaction().unwrap();
    for i in 0..50_000 {
        tx.execute(
            "INSERT INTO activity (workspace_id, occurred_at, source, kind, actor, session_id, target)
             VALUES ('w', ?1, 'hook', ?2, 'c', 's1', ?3)",
            rusqlite::params![ago(5.0), if i % 2 == 0 { "file_read" } else { "tool_used" }, format!("api:src/f{}.ts", i % 997)],
        )
        .unwrap();
    }
    tx.commit().unwrap();
    let plan: Vec<String> = s
        .conn
        .prepare(
            "EXPLAIN QUERY PLAN SELECT target, session_id, MIN(occurred_at) FROM activity
             WHERE workspace_id = 'w' AND kind IN ('file_read', 'file_edit')
               AND session_id IS NOT NULL AND occurred_at <= 'z' AND target IN ('a', 'b')
             GROUP BY target, session_id",
        )
        .unwrap()
        .query_map([], |r| r.get::<_, String>(3))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    println!("plan: {plan:?}");
    assert!(
        plan.iter().any(|p| p.contains("idx_activity_workspace")),
        "{plan:?}"
    );
    let paths: Vec<String> = (0..70).map(|i| format!("src/f{i}.ts")).collect();
    let started = std::time::Instant::now();
    let got = s
        .agent_access(
            &ws(),
            &repo(),
            &paths,
            Timestamp::parse(NOW).unwrap(),
            14.0,
            None,
        )
        .unwrap();
    println!("70 paths over 50,000 rows: {:?}", started.elapsed());
    assert_eq!(got.len(), 70);
}
