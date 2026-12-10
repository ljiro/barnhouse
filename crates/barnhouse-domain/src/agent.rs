//! Agent work continuity: tasks, checkpoints, agent sessions, file changes
//! and the generic, agent-agnostic event contract that adapters (e.g. the
//! Claude Code hooks adapter) translate into.
//!
//! None of these records hold transcripts, prompts, file contents or
//! credentials: only identifiers, paths, Git state and short human- or
//! agent-written summaries.

use barnhouse_shared::{Timestamp, Uid};
use serde::{Deserialize, Serialize};

use crate::git::WorkingTreeChanges;
use crate::memory::Actor;
use crate::repository::RepositoryId;
use crate::workspace::WorkspaceId;

pub const MAX_TITLE_CHARS: usize = 200;
pub const MAX_TEXT_CHARS: usize = 4_000;
pub const MAX_NEXT_STEPS: usize = 20;
pub const MAX_STEP_CHARS: usize = 500;
/// External session ids and client labels.
pub const MAX_LABEL_CHARS: usize = 128;
/// Paths accepted in one `FILES_MODIFIED` event.
pub const MAX_EVENT_PATHS: usize = 100;
pub const MAX_PATH_CHARS: usize = 1_024;
/// Supported version of [`AgentEvent`].
pub const AGENT_EVENT_SCHEMA_VERSION: u32 = 1;

string_enum! {
    TaskStatus {
        Open => "open",
        InProgress => "in_progress",
        Blocked => "blocked",
        Done => "done",
        Cancelled => "cancelled",
    }
}

impl TaskStatus {
    pub fn is_closed(&self) -> bool {
        matches!(self, TaskStatus::Done | TaskStatus::Cancelled)
    }
}

string_enum! {
    SessionStatus {
        Active => "active",
        Ended => "ended",
    }
}

/// A unit of work an agent or human is doing. Supporting data only:
/// Barnhouse never executes tasks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Task {
    pub id: Uid,
    pub workspace_id: WorkspaceId,
    pub title: String,
    pub description: Option<String>,
    pub status: TaskStatus,
    /// What came of it, recorded when closing.
    pub outcome: Option<String>,
    /// Repositories the task concerns; empty means the whole workspace.
    pub repositories: Vec<RepositoryId>,
    pub created_by: Actor,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub completed_at: Option<Timestamp>,
}

/// Git state of one repository when a checkpoint was taken.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositoryState {
    pub repository_id: RepositoryId,
    pub branch: Option<String>,
    pub head_commit: Option<String>,
    pub changes: WorkingTreeChanges,
    /// Why the state could not be read, if it could not.
    pub error: Option<String>,
}

/// A recovery point: what was done, what is next, and where the repositories
/// stood. Written by a human or an agent; never generated from transcripts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Checkpoint {
    pub id: Uid,
    pub task_id: Uid,
    pub session_id: Option<Uid>,
    pub summary: String,
    pub next_steps: Vec<String>,
    pub repositories: Vec<RepositoryState>,
    pub created_by: Actor,
    pub created_at: Timestamp,
}

/// The agent program reporting events, e.g. `claude-code`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClientInfo {
    pub kind: String,
    #[serde(default)]
    pub version: Option<String>,
}

/// A session with no hook event for this long is over: its client has most
/// likely gone without reporting an end.
pub const SESSION_IDLE_DAYS: i64 = 1;
/// End reason of sessions ended for being idle. Any later hook event of the
/// session reactivates it.
pub const SESSION_EXPIRED: &str = "expired";

impl AgentSession {
    /// The session after it is seen again (see `AgentStore::touch_session`):
    /// `seen` itself if no session was `found`; otherwise the found one with
    /// `seen`'s `last_seen_at`, and its client version and task where `seen`
    /// has them, revived if it had expired.
    #[must_use]
    pub fn touched(found: Option<Self>, seen: &Self) -> Self {
        match found {
            Some(mut s) => {
                s.reactivate_if_expired();
                s.task_id = seen.task_id.or(s.task_id);
                s.last_seen_at = seen.last_seen_at;
                if seen.client.version.is_some() {
                    s.client.version.clone_from(&seen.client.version);
                }
                s
            }
            None => seen.clone(),
        }
    }

    /// Make an expired session active again; `true` if it was expired.
    pub fn reactivate_if_expired(&mut self) -> bool {
        if self.end_reason.as_deref() != Some(SESSION_EXPIRED) {
            return false;
        }
        self.status = SessionStatus::Active;
        self.end_reason = None;
        self.ended_at = None;
        true
    }
}

/// One agent session as reported by its client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentSession {
    pub id: Uid,
    pub workspace_id: WorkspaceId,
    pub client: ClientInfo,
    /// The client's own session id (opaque).
    pub external_id: String,
    /// The focused task when work was last reported.
    pub task_id: Option<Uid>,
    pub status: SessionStatus,
    /// How the session started (client-specific, e.g. `startup`, `resume`).
    pub start_source: Option<String>,
    pub end_reason: Option<String>,
    pub started_at: Timestamp,
    pub last_seen_at: Timestamp,
    pub ended_at: Option<Timestamp>,
}

/// A file an agent session reported modifying (aggregated per session).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    pub session_id: Uid,
    pub task_id: Option<Uid>,
    pub repository_id: RepositoryId,
    /// Repository-relative path.
    pub path: String,
    /// Reporting tool, e.g. `Edit`.
    pub tool: Option<String>,
    pub count: u32,
    pub first_at: Timestamp,
    pub last_at: Timestamp,
}

/// The agent-agnostic event contract. Adapters translate client-specific
/// payloads into these; the core never sees client formats.
///
/// Wire format: `{"schema_version":1,"event_type":"FILES_MODIFIED",
/// "session_id":"…","client":{"kind":"…","version":"…"},"occurred_at":"…Z",
/// "payload":{…}}`. Unknown fields and event types are rejected.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "AgentEventWire", into = "AgentEventWire")]
pub struct AgentEvent {
    pub schema_version: u32,
    pub client: ClientInfo,
    /// The client's session id.
    pub session_id: String,
    pub occurred_at: Option<Timestamp>,
    pub body: AgentEventBody,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum AgentEventBody {
    SessionStarted {
        source: Option<String>,
    },
    /// Absolute paths, or `repo:path`. Paths outside registered repositories
    /// are ignored.
    FilesModified {
        paths: Vec<String>,
        tool: Option<String>,
    },
    SessionEnded {
        reason: Option<String>,
    },
    /// Files the agent read (absolute or `repo:path`); contents are never sent.
    FilesRead {
        paths: Vec<String>,
        tool: Option<String>,
    },
    /// Another tool ran, e.g. a search or a shell command. Only the tool name
    /// and, for searches, the directory searched; never patterns or command text.
    ToolUsed {
        tool: String,
        path: Option<String>,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentEventWire {
    schema_version: u32,
    event_type: String,
    client: ClientInfo,
    session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    occurred_at: Option<Timestamp>,
    #[serde(default)]
    payload: serde_json::Value,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct StartedPayload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FilesPayload {
    paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tool: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolPayload {
    tool: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct EndedPayload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

impl TryFrom<AgentEventWire> for AgentEvent {
    type Error = String;

    fn try_from(w: AgentEventWire) -> Result<Self, String> {
        let payload = if w.payload.is_null() {
            serde_json::json!({})
        } else {
            w.payload
        };
        let bad = |e: serde_json::Error| format!("invalid {} payload: {e}", w.event_type);
        let body = match w.event_type.as_str() {
            "SESSION_STARTED" => {
                let p: StartedPayload = serde_json::from_value(payload).map_err(bad)?;
                AgentEventBody::SessionStarted { source: p.source }
            }
            "FILES_MODIFIED" => {
                let p: FilesPayload = serde_json::from_value(payload).map_err(bad)?;
                AgentEventBody::FilesModified {
                    paths: p.paths,
                    tool: p.tool,
                }
            }
            "SESSION_ENDED" => {
                let p: EndedPayload = serde_json::from_value(payload).map_err(bad)?;
                AgentEventBody::SessionEnded { reason: p.reason }
            }
            "FILES_READ" => {
                let p: FilesPayload = serde_json::from_value(payload).map_err(bad)?;
                AgentEventBody::FilesRead {
                    paths: p.paths,
                    tool: p.tool,
                }
            }
            "TOOL_USED" => {
                let p: ToolPayload = serde_json::from_value(payload).map_err(bad)?;
                AgentEventBody::ToolUsed {
                    tool: p.tool,
                    path: p.path,
                }
            }
            other => {
                return Err(format!(
                    "unknown event_type `{other}` (SESSION_STARTED, FILES_MODIFIED, FILES_READ, \
                     TOOL_USED, SESSION_ENDED)"
                ));
            }
        };
        Ok(AgentEvent {
            schema_version: w.schema_version,
            client: w.client,
            session_id: w.session_id,
            occurred_at: w.occurred_at,
            body,
        })
    }
}

impl From<AgentEvent> for AgentEventWire {
    fn from(e: AgentEvent) -> Self {
        let event_type = e.event_type().to_owned();
        let payload = match e.body {
            AgentEventBody::SessionStarted { source } => {
                serde_json::to_value(StartedPayload { source })
            }
            AgentEventBody::FilesModified { paths, tool } => {
                serde_json::to_value(FilesPayload { paths, tool })
            }
            AgentEventBody::SessionEnded { reason } => {
                serde_json::to_value(EndedPayload { reason })
            }
            AgentEventBody::FilesRead { paths, tool } => {
                serde_json::to_value(FilesPayload { paths, tool })
            }
            AgentEventBody::ToolUsed { tool, path } => {
                serde_json::to_value(ToolPayload { tool, path })
            }
        }
        .unwrap_or_default();
        AgentEventWire {
            schema_version: e.schema_version,
            event_type,
            client: e.client,
            session_id: e.session_id,
            occurred_at: e.occurred_at,
            payload,
        }
    }
}

fn label_ok(s: &str) -> bool {
    !s.is_empty() && s.chars().count() <= MAX_LABEL_CHARS && !s.chars().any(char::is_control)
}

fn client_kind_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

impl AgentEvent {
    /// Contract violations; empty means valid.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.schema_version != AGENT_EVENT_SCHEMA_VERSION {
            out.push(format!(
                "unsupported schema_version {} (supported: {AGENT_EVENT_SCHEMA_VERSION})",
                self.schema_version
            ));
        }
        if !client_kind_ok(&self.client.kind) {
            out.push("client.kind must be 1-64 lowercase letters, digits, `-` or `_`".into());
        }
        if self.client.version.as_deref().is_some_and(|v| !label_ok(v)) {
            out.push(format!(
                "client.version must be 1-{MAX_LABEL_CHARS} printable characters"
            ));
        }
        if !label_ok(&self.session_id) {
            out.push(format!(
                "session_id must be 1-{MAX_LABEL_CHARS} printable characters"
            ));
        }
        let labels = match &self.body {
            AgentEventBody::SessionStarted { source } => vec![source.as_deref()],
            AgentEventBody::SessionEnded { reason } => vec![reason.as_deref()],
            AgentEventBody::ToolUsed { tool, path } => {
                if path.as_deref().is_some_and(|p| {
                    p.is_empty() || p.chars().count() > MAX_PATH_CHARS || p.contains('\0')
                }) {
                    out.push(format!("path must be 1-{MAX_PATH_CHARS} characters"));
                }
                vec![Some(tool.as_str())]
            }
            AgentEventBody::FilesModified { paths, tool }
            | AgentEventBody::FilesRead { paths, tool } => {
                if paths.len() > MAX_EVENT_PATHS {
                    out.push(format!("at most {MAX_EVENT_PATHS} paths per event"));
                }
                if paths
                    .iter()
                    .any(|p| p.is_empty() || p.chars().count() > MAX_PATH_CHARS || p.contains('\0'))
                {
                    out.push(format!("paths must be 1-{MAX_PATH_CHARS} characters"));
                }
                vec![tool.as_deref()]
            }
        };
        if labels.into_iter().flatten().any(|l| !label_ok(l)) {
            out.push(format!(
                "labels must be 1-{MAX_LABEL_CHARS} printable characters"
            ));
        }
        out
    }

    pub fn event_type(&self) -> &'static str {
        match self.body {
            AgentEventBody::SessionStarted { .. } => "SESSION_STARTED",
            AgentEventBody::FilesModified { .. } => "FILES_MODIFIED",
            AgentEventBody::SessionEnded { .. } => "SESSION_ENDED",
            AgentEventBody::FilesRead { .. } => "FILES_READ",
            AgentEventBody::ToolUsed { .. } => "TOOL_USED",
        }
    }
}

/// Where a task stands now compared with its latest checkpoint.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepositoryDrift {
    pub repository_id: RepositoryId,
    pub at_checkpoint: Option<RepositoryState>,
    pub now: RepositoryState,
    /// HEAD differs from the checkpoint's.
    pub head_moved: bool,
}

/// A memory relevant to a task, summarized.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskMemory {
    pub id: Uid,
    pub title: String,
    pub memory_type: String,
    pub status: String,
}

/// Everything needed to resume a task, assembled from stored records and
/// live Git state. Deterministic; no model involved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecoveryBrief {
    pub task: Task,
    pub focused: bool,
    pub latest_checkpoint: Option<Checkpoint>,
    pub checkpoint_count: u32,
    /// Files reported modified since the latest checkpoint (all, without one).
    pub changed_files: Vec<FileChange>,
    /// More changed files exist than listed.
    pub changed_files_truncated: bool,
    pub repositories: Vec<RepositoryDrift>,
    pub memories: Vec<TaskMemory>,
    pub generated_at: Timestamp,
}

/// Length and credential checks shared by task and checkpoint text.
pub fn text_problems(field: &str, text: &str, max: usize, required: bool) -> Vec<String> {
    let mut out = Vec::new();
    if required && text.trim().is_empty() {
        out.push(format!("{field} must not be empty"));
    }
    if text.chars().count() > max {
        out.push(format!("{field} exceeds {max} characters"));
    }
    if !barnhouse_shared::secrets::find_secrets(text).is_empty() {
        out.push(format!("{field} looks like it contains a credential"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(json: serde_json::Value) -> Result<AgentEvent, serde_json::Error> {
        serde_json::from_value(json)
    }

    #[test]
    fn event_wire_format() {
        let e = event(serde_json::json!({
            "schema_version": 1,
            "event_type": "FILES_MODIFIED",
            "session_id": "abc",
            "client": { "kind": "claude-code", "version": "2.1" },
            "payload": { "paths": ["/w/api/src/a.ts"], "tool": "Edit" }
        }))
        .unwrap();
        assert!(e.problems().is_empty());
        assert_eq!(e.event_type(), "FILES_MODIFIED");
        let back = serde_json::to_value(&e).unwrap();
        assert_eq!(back["event_type"], "FILES_MODIFIED");
        assert_eq!(back["payload"]["tool"], "Edit");
        assert!(
            event(serde_json::json!({
                "schema_version": 1, "event_type": "TRANSCRIPT", "session_id": "a",
                "client": { "kind": "x" }, "payload": {}
            }))
            .is_err()
        );
        assert!(
            event(serde_json::json!({
                "schema_version": 1, "event_type": "SESSION_ENDED", "session_id": "a",
                "client": { "kind": "x" }, "payload": {}, "transcript": "..."
            }))
            .is_err()
        );
    }

    #[test]
    fn read_and_tool_events() {
        let e = event(serde_json::json!({
            "schema_version": 1, "event_type": "FILES_READ", "session_id": "s",
            "client": { "kind": "claude-code" }, "payload": { "paths": ["/w/a.ts"], "tool": "Read" }
        }))
        .unwrap();
        assert!(e.problems().is_empty());
        assert_eq!(e.event_type(), "FILES_READ");
        let e = event(serde_json::json!({
            "schema_version": 1, "event_type": "TOOL_USED", "session_id": "s",
            "client": { "kind": "claude-code" }, "payload": { "tool": "Grep", "path": "/w/api" }
        }))
        .unwrap();
        assert_eq!(serde_json::to_value(&e).unwrap()["payload"]["tool"], "Grep");
        // A search pattern or command text has no field.
        assert!(
            event(serde_json::json!({
                "schema_version": 1, "event_type": "TOOL_USED", "session_id": "s",
                "client": { "kind": "x" }, "payload": { "tool": "Bash", "command": "cat .env" }
            }))
            .is_err()
        );
    }

    #[test]
    fn event_validation() {
        let mut e = event(serde_json::json!({
            "schema_version": 2, "event_type": "SESSION_STARTED", "session_id": "",
            "client": { "kind": "Claude Code" }, "payload": { "source": "start\nup" }
        }))
        .unwrap();
        assert_eq!(e.problems().len(), 4, "{:?}", e.problems());
        e.schema_version = 1;
        e.session_id = "s".into();
        e.client.kind = "claude-code".into();
        e.body = AgentEventBody::FilesModified {
            paths: vec!["x".into(); MAX_EVENT_PATHS + 1],
            tool: None,
        };
        assert_eq!(e.problems().len(), 1);
    }

    #[test]
    fn text_checks() {
        assert!(text_problems("summary", "done", 10, true).is_empty());
        assert_eq!(text_problems("summary", " ", 10, true).len(), 1);
        assert_eq!(
            text_problems("summary", &"x".repeat(11), 10, false).len(),
            1
        );
        let key = format!("AKIA{}", "Z".repeat(16));
        assert_eq!(text_problems("summary", &key, 100, true).len(), 1);
    }
}
