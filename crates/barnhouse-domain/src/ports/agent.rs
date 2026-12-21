use crate::event::Event;
use crate::workspace::WorkspaceId;

use super::store::StoreError;

/// Filter for listing activity.
#[derive(Debug, Clone, Default)]
pub struct ActivityFilter {
    pub after_id: Option<i64>,
    pub session_id: Option<barnhouse_shared::Uid>,
    pub limit: u32,
}

/// Filter for listing file changes.
#[derive(Debug, Clone, Default)]
pub struct FileChangeFilter {
    pub task_id: Option<barnhouse_shared::Uid>,
    pub session_id: Option<barnhouse_shared::Uid>,
    /// Only changes last reported after this instant.
    pub since: Option<barnhouse_shared::Timestamp>,
    pub limit: u32,
}

/// Everything one hook records, applied by `AgentStore::apply_hook_writes`
/// in a single write transaction. Built from reads made beforehand: nothing
/// slow (refresh, Git, parsing) belongs in the transaction itself.
#[derive(Debug, Clone)]
pub struct HookWrites {
    /// The session as the hook saw it (see `AgentSession::touched`).
    pub seen: crate::agent::AgentSession,
    /// The session `touched` gave when the hook was planned. If the stored
    /// one now differs (another process changed the row first) nothing is
    /// written and the caller plans again.
    pub expected: crate::agent::AgentSession,
    /// Replaces the touched row (a session start or end).
    pub save: Option<crate::agent::AgentSession>,
    /// Events recorded with the session.
    pub events: Vec<Event>,
    /// End sessions idle since `.1` (at `.2`) in workspace `.0`.
    pub expire_idle: Option<(
        WorkspaceId,
        barnhouse_shared::Timestamp,
        barnhouse_shared::Timestamp,
    )>,
    /// Forget deliveries to the session whose item keys start with this.
    pub forget_delivered: Option<String>,
    pub file_changes: Vec<crate::agent::FileChange>,
    /// The agent the deliveries below were made to: `""` for the main agent,
    /// else a subagent's `agent_id`.
    pub agent: String,
    /// `(item key, fingerprint)` pairs given, with the time.
    pub delivered: Vec<(String, String)>,
    pub delivered_at: barnhouse_shared::Timestamp,
    pub activity: Vec<crate::activity::NewActivity>,
    /// After inserting activity: delete entries older than `.1`, then the
    /// oldest beyond `.2`, in workspace `.0`.
    pub prune_activity: Option<(WorkspaceId, barnhouse_shared::Timestamp, u32)>,
}

impl HookWrites {
    /// Writes that only touch the session; fill in the rest as needed.
    #[must_use]
    pub fn new(seen: crate::agent::AgentSession, expected: crate::agent::AgentSession) -> Self {
        let at = seen.last_seen_at;
        Self {
            seen,
            expected,
            save: None,
            events: Vec::new(),
            expire_idle: None,
            forget_delivered: None,
            file_changes: Vec::new(),
            agent: String::new(),
            delivered: Vec::new(),
            delivered_at: at,
            activity: Vec::new(),
            prune_activity: None,
        }
    }
}

/// Persistence for tasks, checkpoints, agent sessions and file changes.
pub trait AgentStore {
    fn insert_task(&self, task: &crate::agent::Task, event: &Event) -> Result<(), StoreError>;
    /// Replace a task's mutable fields and repositories.
    fn update_task(&self, task: &crate::agent::Task, event: &Event) -> Result<(), StoreError>;
    fn get_task(
        &self,
        id: &barnhouse_shared::Uid,
    ) -> Result<Option<crate::agent::Task>, StoreError>;
    /// Task ids equal to `fragment` or ending with it (at least 6 characters).
    fn find_task_ids(&self, fragment: &str) -> Result<Vec<barnhouse_shared::Uid>, StoreError>;
    /// Most recently updated first; empty `statuses` means all.
    fn list_tasks(
        &self,
        workspace: &WorkspaceId,
        statuses: &[crate::agent::TaskStatus],
        limit: u32,
    ) -> Result<Vec<crate::agent::Task>, StoreError>;

    fn set_focus(
        &self,
        workspace: &WorkspaceId,
        task: Option<&barnhouse_shared::Uid>,
        at: barnhouse_shared::Timestamp,
    ) -> Result<(), StoreError>;
    fn focus(&self, workspace: &WorkspaceId) -> Result<Option<barnhouse_shared::Uid>, StoreError>;

    fn insert_checkpoint(
        &self,
        checkpoint: &crate::agent::Checkpoint,
        event: &Event,
    ) -> Result<(), StoreError>;
    /// Newest first.
    fn list_checkpoints(
        &self,
        task: &barnhouse_shared::Uid,
        limit: u32,
    ) -> Result<Vec<crate::agent::Checkpoint>, StoreError>;
    fn count_checkpoints(&self, task: &barnhouse_shared::Uid) -> Result<u32, StoreError>;

    fn find_session(
        &self,
        workspace: &WorkspaceId,
        client_kind: &str,
        external_id: &str,
    ) -> Result<Option<crate::agent::AgentSession>, StoreError>;
    /// Record that a session was seen, in one transaction: insert `seen` if
    /// its client session is unknown; otherwise update `last_seen_at`, the
    /// client version and the task (each only when `seen` has one) and revive
    /// an expired session. Never ends or reopens an ended session. Returns
    /// the stored session.
    fn touch_session(
        &self,
        seen: &crate::agent::AgentSession,
    ) -> Result<crate::agent::AgentSession, StoreError>;
    /// Apply a hook's whole outcome in one write transaction: all of it or
    /// none. Returns the stored session, or `None` (nothing written) if the
    /// session no longer matches `writes.expected`.
    fn apply_hook_writes(
        &self,
        writes: &HookWrites,
    ) -> Result<Option<crate::agent::AgentSession>, StoreError>;
    /// Insert or replace a session row; `event` (if any) is recorded with it.
    fn save_session(
        &self,
        session: &crate::agent::AgentSession,
        event: Option<&Event>,
    ) -> Result<(), StoreError>;
    /// Most recently seen first.
    fn list_sessions(
        &self,
        workspace: &WorkspaceId,
        active_only: bool,
        task: Option<&barnhouse_shared::Uid>,
        limit: u32,
    ) -> Result<Vec<crate::agent::AgentSession>, StoreError>;

    /// Record activity entries in one transaction.
    fn insert_activity(&self, entries: &[crate::activity::NewActivity]) -> Result<(), StoreError>;
    /// Delete entries older than `before`, then the oldest beyond `keep` per
    /// workspace. Returns how many were deleted.
    fn prune_activity(
        &self,
        workspace: &WorkspaceId,
        before: barnhouse_shared::Timestamp,
        keep: u32,
    ) -> Result<u64, StoreError>;
    /// Newest first; with `after_id`, only entries recorded after it.
    fn list_activity(
        &self,
        workspace: &WorkspaceId,
        filter: &ActivityFilter,
    ) -> Result<Vec<crate::activity::ActivityEntry>, StoreError>;

    /// Add one report per (session, task, repository, path), incrementing
    /// counts of existing ones.
    fn record_file_changes(&self, changes: &[crate::agent::FileChange]) -> Result<(), StoreError>;
    /// Most recent first.
    fn list_file_changes(
        &self,
        filter: &FileChangeFilter,
    ) -> Result<Vec<crate::agent::FileChange>, StoreError>;

    /// Fingerprints of items already given to `agent` of a session, by item
    /// key. `agent` is `""` for the main agent, else Claude Code's `agent_id`
    /// of a subagent (it has its own conversation).
    fn delivered(
        &self,
        session: &barnhouse_shared::Uid,
        agent: &str,
        item_keys: &[String],
    ) -> Result<std::collections::HashMap<String, String>, StoreError>;
    /// Remember that the agent client process(es) `pids` run `session`.
    fn record_session_processes(
        &self,
        session: &barnhouse_shared::Uid,
        pids: &[u32],
        at: barnhouse_shared::Timestamp,
    ) -> Result<(), StoreError>;

    /// End active sessions last seen before `idle_before` (reason
    /// `expired`). Returns how many.
    fn expire_sessions(
        &self,
        workspace: &WorkspaceId,
        idle_before: barnhouse_shared::Timestamp,
        at: barnhouse_shared::Timestamp,
    ) -> Result<u64, StoreError>;

    /// The session most recently recorded for client process `pid`, if it
    /// has not ended and was seen since `idle_before` (process ids are
    /// reused, so an idle session's must not be trusted).
    fn session_for_process(
        &self,
        workspace: &WorkspaceId,
        pid: u32,
        idle_before: barnhouse_shared::Timestamp,
    ) -> Result<Option<crate::agent::AgentSession>, StoreError>;

    /// Keys starting with `prefix` given to the session's main agent, most
    /// recent first.
    fn delivered_keys(
        &self,
        session: &barnhouse_shared::Uid,
        prefix: &str,
        limit: u32,
    ) -> Result<Vec<String>, StoreError>;

    /// How many items with keys starting with `prefix` `agent` of the
    /// session was given (`""`: the main agent).
    fn count_delivered(
        &self,
        session: &barnhouse_shared::Uid,
        agent: &str,
        prefix: &str,
    ) -> Result<usize, StoreError>;

    /// Forget what was given to a session's main agent under item keys
    /// starting with `prefix` (e.g. `memory:` after the client compacted its
    /// context; subagents have their own conversations).
    /// Returns how many records were removed.
    fn forget_delivered(
        &self,
        session: &barnhouse_shared::Uid,
        prefix: &str,
    ) -> Result<usize, StoreError>;

    /// Record `(item key, fingerprint)` pairs as given to `agent` of the
    /// session (replacing older ones).
    fn record_delivered(
        &self,
        session: &barnhouse_shared::Uid,
        agent: &str,
        items: &[(String, String)],
        at: barnhouse_shared::Timestamp,
    ) -> Result<(), StoreError>;
}
