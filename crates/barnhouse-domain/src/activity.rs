//! Agent activity: a bounded, time-limited timeline of what agents asked
//! Barnhouse for, what Barnhouse gave them, and what they reported reading
//! and editing. Labels, paths, counts and ids only — never file contents,
//! prompts, transcripts, search patterns or command text.

use barnhouse_shared::{Timestamp, Uid};
use serde::{Deserialize, Serialize};

use crate::workspace::WorkspaceId;

/// Entries older than this are deleted.
pub const ACTIVITY_RETENTION_DAYS: i64 = 14;
/// At most this many entries are kept per workspace (oldest deleted first).
pub const MAX_ACTIVITY_ENTRIES: u32 = 50_000;
/// Summaries are cut to this many characters.
pub const MAX_SUMMARY_CHARS: usize = 200;

string_enum! {
    ActivitySource {
        /// A call to the Barnhouse MCP server.
        Mcp => "mcp",
        /// Reported by an agent hook or `events ingest`.
        Hook => "hook",
    }
}

string_enum! {
    ActivityKind {
        SessionStarted => "session_started",
        SessionEnded => "session_ended",
        /// A recovery brief was added to the agent's context at session start.
        ContextInjected => "context_injected",
        /// The agent called a Barnhouse MCP tool.
        ToolCall => "tool_call",
        FileRead => "file_read",
        FileEdit => "file_edit",
        /// Another agent tool ran (search, shell command, …).
        ToolUsed => "tool_used",
    }
}

/// An entry to record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewActivity {
    pub workspace_id: WorkspaceId,
    pub occurred_at: Timestamp,
    pub source: ActivitySource,
    pub kind: ActivityKind,
    /// Agent name (MCP) or client kind (hooks).
    pub actor: String,
    pub session_id: Option<Uid>,
    /// The task focused when it happened.
    pub task_id: Option<Uid>,
    /// Tool name, e.g. `barnhouse_context_compile`, `Read`, `Grep`.
    pub tool: Option<String>,
    /// `repo:path`, a symbol, a memory or task id.
    pub target: Option<String>,
    /// Short description of the input (query, task, title); bounded and
    /// withheld when credential-shaped.
    pub summary: Option<String>,
    pub result_count: Option<u32>,
    /// The context packet handed to the agent, if any.
    pub packet_id: Option<Uid>,
    pub duration_ms: Option<u64>,
    pub is_error: bool,
}

/// A recorded entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActivityEntry {
    /// Increasing; use as a cursor for new entries.
    pub id: i64,
    #[serde(flatten)]
    pub entry: NewActivity,
}

/// Bound and screen a free-text summary: one line, at most
/// [`MAX_SUMMARY_CHARS`], `[withheld]` if it looks like a credential.
pub fn summarize(text: &str) -> Option<String> {
    let one_line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.is_empty() {
        return None;
    }
    if !barnhouse_shared::secrets::find_secrets(&one_line).is_empty() {
        return Some("[withheld]".into());
    }
    let count = one_line.chars().count();
    Some(if count > MAX_SUMMARY_CHARS {
        let cut: String = one_line.chars().take(MAX_SUMMARY_CHARS - 1).collect();
        format!("{cut}…")
    } else {
        one_line
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summaries_are_bounded_and_screened() {
        assert_eq!(
            summarize("  add\n pagination  ").as_deref(),
            Some("add pagination")
        );
        assert_eq!(summarize(" \n "), None);
        let long = "x".repeat(500);
        let s = summarize(&long).unwrap();
        assert_eq!(s.chars().count(), MAX_SUMMARY_CHARS);
        assert!(s.ends_with('…'));
        let key = format!("token AKIA{}", "Q".repeat(16));
        assert_eq!(summarize(&key).as_deref(), Some("[withheld]"));
    }
}
