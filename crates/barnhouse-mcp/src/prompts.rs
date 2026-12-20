//! MCP prompts (ADR 0072): four user-triggered shortcuts (slash commands in
//! Claude Code and OpenCode). Each returns one user message that tells the
//! agent which Barnhouse tool to call. They carry instructions, never data.
//!
//! Arguments are typed by the user, so they are untrusted text: each goes
//! through `one_line` and a length cap before it is put into the message, and
//! is written as a JSON string so quotes cannot end it early.

use serde_json::{Map, Value, json};

use barnhouse_shared::text::{one_line, truncate_chars};

/// Longest `note` and `task` put into a message, in characters.
const MAX_TEXT_CHARS: usize = 1000;
/// Longest `path` put into a message, in characters.
const MAX_PATH_CHARS: usize = 500;

#[derive(Debug)]
struct ArgDef {
    name: &'static str,
    description: &'static str,
    required: bool,
    max_chars: usize,
}

#[derive(Debug)]
struct PromptDef {
    name: &'static str,
    title: &'static str,
    description: &'static str,
    arguments: &'static [ArgDef],
}

const PROMPTS: &[PromptDef] = &[
    PromptDef {
        name: "recover",
        title: "Recover the task",
        description: "Resume the focused task from its latest checkpoint.",
        arguments: &[],
    },
    PromptDef {
        name: "checkpoint",
        title: "Checkpoint the task",
        description: "Record what is done and what is next, so the work can be resumed.",
        arguments: &[ArgDef {
            name: "note",
            description: "What is done and what was learned (optional).",
            required: false,
            max_chars: MAX_TEXT_CHARS,
        }],
    },
    PromptDef {
        name: "start-task",
        title: "Start a task with context",
        description: "Compile ranked code, files and approved memories for a new task.",
        arguments: &[ArgDef {
            name: "task",
            description: "What you are about to do, in natural language.",
            required: true,
            max_chars: MAX_TEXT_CHARS,
        }],
    },
    PromptDef {
        name: "before-edit",
        title: "Context before editing a file",
        description: "Approved memories and dependents for a file you are about to edit.",
        arguments: &[ArgDef {
            name: "path",
            description: "The file: `repo:path` or an absolute path.",
            required: true,
            max_chars: MAX_PATH_CHARS,
        }],
    },
];

impl ArgDef {
    fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "description": self.description,
            "required": self.required,
        })
    }
}

impl PromptDef {
    fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "title": self.title,
            "description": self.description,
            "arguments": self.arguments.iter().map(ArgDef::to_json).collect::<Vec<_>>(),
        })
    }
}

/// The `prompts/list` result body.
pub(crate) fn list() -> Value {
    json!({ "prompts": PROMPTS.iter().map(PromptDef::to_json).collect::<Vec<_>>() })
}

/// An argument, on one line, capped, as a JSON string; `None` when absent or
/// blank.
fn text_arg(arg: &ArgDef, given: &Map<String, Value>) -> Result<Option<String>, String> {
    let Some(value) = given.get(arg.name).filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let Some(text) = value.as_str() else {
        return Err(format!("argument `{}` must be a string", arg.name));
    };
    let flat = one_line(text);
    let flat = flat.trim();
    if flat.is_empty() {
        return Ok(None);
    }
    let capped = truncate_chars(flat, arg.max_chars);
    Ok(Some(
        serde_json::to_string(capped.as_ref()).unwrap_or_default(),
    ))
}

/// The `prompts/get` result body, or the `-32602` message.
pub(crate) fn get(name: &str, arguments: Option<&Value>) -> Result<Value, String> {
    let Some(def) = PROMPTS.iter().find(|p| p.name == name) else {
        return Err(format!(
            "unknown prompt `{}`",
            truncate_chars(&one_line(name), 64)
        ));
    };
    let empty = Map::new();
    let given = match arguments {
        None | Some(Value::Null) => &empty,
        Some(Value::Object(m)) => m,
        Some(_) => return Err("`arguments` must be an object".to_owned()),
    };
    if let Some(unknown) = given
        .keys()
        .find(|k| !def.arguments.iter().any(|a| a.name == k.as_str()))
    {
        return Err(format!(
            "prompt `{}` has no argument `{}`",
            def.name,
            truncate_chars(&one_line(unknown), 64)
        ));
    }
    let mut values = Vec::new();
    for arg in def.arguments {
        let value = text_arg(arg, given)?;
        if value.is_none() && arg.required {
            return Err(format!("missing required argument `{}`", arg.name));
        }
        values.push(value);
    }
    let value = values.into_iter().next().flatten();
    let text = match (def.name, value) {
        ("recover", _) => "Call `barnhouse_task_recover` and continue from its brief.".to_owned(),
        ("checkpoint", None) => {
            "Call `barnhouse_task_checkpoint` with a summary of what is done and next_steps for what is next."
                .to_owned()
        }
        ("checkpoint", Some(note)) => {
            format!("Call `barnhouse_task_checkpoint` with summary={note} and next_steps.")
        }
        ("start-task", Some(task)) => format!(
            "Call `barnhouse_context_compile` with task={task}, then read the packet before editing."
        ),
        ("before-edit", Some(path)) => {
            format!("Call `barnhouse_file_context` for path={path} and respect its memories.")
        }
        _ => return Err(format!("prompt `{}` is not available", def.name)),
    };
    Ok(json!({
        "description": def.description,
        "messages": [{ "role": "user", "content": { "type": "text", "text": text } }],
    }))
}
