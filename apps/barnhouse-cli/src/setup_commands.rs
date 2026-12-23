//! `barnhouse setup <agent>` — shows the exact configuration change and
//! writes it only after confirmation (ADR 0020).

use std::fmt::Write as _;
use std::io::{BufRead, IsTerminal, Write as _};
use std::path::{Path, PathBuf};

use barnhouse_application::setup::{self, SetupPlan, SetupRequest};
use barnhouse_application::workspace::{Check, CheckStatus};
use barnhouse_application::{AppError, AppResult};
use barnhouse_claude_code as claude_code;
use barnhouse_workspace::WorkspaceLayout;
use serde_json::{Value, json};

use crate::cli::SetupArgs;
use crate::exit::Exit;
use crate::output::Output;

/// This executable, resolved (what agents should run).
pub fn this_program() -> AppResult<PathBuf> {
    std::env::current_exe()
        .and_then(std::fs::canonicalize)
        .map_err(|e| AppError::Internal(format!("cannot locate this executable: {e}")))
}

pub(crate) fn home() -> AppResult<PathBuf> {
    pick_home(
        std::env::var_os("HOME"),
        std::env::var_os("USERPROFILE"),
        cfg!(windows),
    )
}

/// `HOME` if set and non-empty; on Windows only, else `USERPROFILE`.
fn pick_home(
    home: Option<std::ffi::OsString>,
    userprofile: Option<std::ffi::OsString>,
    windows: bool,
) -> AppResult<PathBuf> {
    home.filter(|h| !h.is_empty())
        .or_else(|| userprofile.filter(|_| windows).filter(|h| !h.is_empty()))
        .map(PathBuf::from)
        .ok_or_else(|| {
            AppError::InvalidInput(
                "home directory unknown: set HOME (or USERPROFILE on Windows)".into(),
            )
        })
}

/// The Claude Code hooks Barnhouse would install for this workspace.
pub fn claude_hooks(layout: &WorkspaceLayout, program: &Path) -> Value {
    let cx = barnhouse_config::load(&layout.config_path())
        .ok()
        .and_then(|c| c.context)
        .unwrap_or_default();
    claude_code::settings(
        &program.display().to_string(),
        Some(layout.root_str()),
        cx.prompt_time,
        cx.session_end_nudge,
    )
    .get("hooks")
    .cloned()
    .unwrap_or_else(|| json!({}))
}

/// Doctor check for agent configurations that mention Barnhouse.
pub fn integration_check(layout: &WorkspaceLayout) -> Option<Check> {
    let program = this_program().ok()?;
    let Ok(home) = home() else {
        return Some(Check::new(
            "integrations.agents",
            CheckStatus::Warn,
            "home directory unknown: user-scope integrations not checked",
        ));
    };
    let skill = setup::render_skill(claude_code::SKILL, &program, layout.root_str());
    let problems =
        setup::integration_problems(layout, &home, &claude_hooks(layout, &program), &skill);
    Some(if problems.is_empty() {
        Check::new(
            "integrations.agents",
            CheckStatus::Pass,
            "agent configurations that mention Barnhouse are current",
        )
    } else {
        Check::new(
            "integrations.agents",
            CheckStatus::Warn,
            problems_message(&problems),
        )
    })
}

/// One line for the doctor warning: paths and messages come from files and
/// directory names, so flatten control characters and cap each part.
fn problems_message(problems: &[(PathBuf, String)]) -> String {
    use barnhouse_shared::text::{one_line, truncate_chars};
    problems
        .iter()
        .map(|(p, m)| {
            let path = p.display().to_string();
            format!(
                "{}: {}",
                truncate_chars(&one_line(&path), 200),
                truncate_chars(&one_line(m), 400)
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn render(plan: &SetupPlan) -> String {
    let mut s = String::new();
    let verb = if plan.remove {
        "Remove Barnhouse from"
    } else {
        "Set up"
    };
    let _ = writeln!(
        s,
        "{verb} {} ({} scope):",
        plan.agent.as_str(),
        plan.scope.as_str()
    );
    if plan.files.is_empty() {
        s.push_str("  Nothing to change.\n");
    }
    for f in &plan.files {
        let _ = writeln!(
            s,
            "\n{} ({}, {})",
            f.path.display(),
            f.purpose,
            match (f.exists, f.delete) {
                (_, true) => "deleted",
                (true, _) => "modified",
                _ => "new file",
            }
        );
        for line in f.diff.lines() {
            let _ = writeln!(s, "  {line}");
        }
    }
    if !plan.notes.is_empty() {
        s.push('\n');
        for n in &plan.notes {
            let _ = writeln!(s, "note: {n}");
        }
    }
    s
}

fn confirm(count: usize) -> AppResult<bool> {
    eprint!("Write {count} file(s)? Previous versions are backed up. [y/N] ");
    let _ = std::io::stderr().flush();
    let mut answer = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut answer)
        .map_err(|e| AppError::Internal(format!("cannot read the answer: {e}")))?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes" | "YES" | "Yes"))
}

pub fn run(args: &SetupArgs, layout: &WorkspaceLayout, out: &Output) -> AppResult<Exit> {
    let (agent, scope) = (args.agent, args.scope);
    let program = match &args.program {
        Some(p) if p.is_absolute() => p.clone(),
        Some(p) => {
            return Err(AppError::InvalidInput(format!(
                "--program must be an absolute path, not {}",
                p.display()
            )));
        }
        None => this_program()?,
    };
    let plan = setup::plan(
        layout,
        &SetupRequest {
            agent,
            scope,
            claude_hooks: claude_hooks(layout, &program),
            program,
            home: home()?,
            remove: args.remove,
            instructions: args
                .instructions
                .then(|| barnhouse_mcp::AGENT_RULES.to_owned()),
            skill: args.skill.then(|| claude_code::SKILL.to_owned()),
            force: args.force,
        },
    )?;
    let write = if plan.files.is_empty() || args.dry_run {
        false
    } else if args.yes {
        true
    } else if !out.is_json() && std::io::stdin().is_terminal() {
        out.raw(&render(&plan));
        if !confirm(plan.files.len())? {
            out.raw("Nothing written.\n");
            return Ok(Exit::Success);
        }
        let applied = setup::apply(layout, &plan)?;
        out.raw(&written(&applied));
        return Ok(Exit::Success);
    } else {
        return Err(AppError::InvalidInput(
            "not asking without a terminal: pass --dry-run to see the change or --yes to write it"
                .into(),
        ));
    };
    if !write {
        out.success(&plan, || render(&plan));
        return Ok(Exit::Success);
    }
    let applied = setup::apply(layout, &plan)?;
    let data = json!({ "plan": plan, "written": applied });
    out.success(&data, || format!("{}{}", render(&plan), written(&applied)));
    Ok(Exit::Success)
}

fn written(applied: &[setup::AppliedFile]) -> String {
    let mut s = String::new();
    for a in applied {
        let _ = match &a.backup {
            Some(b) => writeln!(s, "wrote {} (backup: {})", a.path.display(), b.display()),
            None => writeln!(s, "wrote {}", a.path.display()),
        };
    }
    s
}

#[cfg(test)]
mod skill_tests {
    /// The skill names only real MCP tools, and its CLI lines are real commands.
    #[test]
    fn skill_names_real_tools_and_real_commands() {
        let skill = barnhouse_claude_code::SKILL;
        let real: std::collections::BTreeSet<&str> =
            barnhouse_mcp::TOOLS.iter().map(|t| t.name).collect();
        let named: Vec<&str> = skill
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .filter(|w| w.starts_with("barnhouse_"))
            .collect();
        assert!(!named.is_empty());
        for n in &named {
            assert!(real.contains(n), "{n} is not an MCP tool");
        }
        // Everything the rules block and the server instructions send agents to is here too.
        for n in [
            "barnhouse_trace",
            "barnhouse_file_context",
            "barnhouse_context_compile",
            "barnhouse_search",
        ] {
            assert!(named.contains(&n), "{n}");
        }
        for line in skill.lines().filter(|l| l.contains("{{cli}}")) {
            let args = line.split("{{cli}}").nth(1).unwrap().trim_end_matches('`');
            assert!(
                [
                    "context compile",
                    "context file",
                    "impact",
                    "search",
                    "task recover",
                    "task checkpoint"
                ]
                .iter()
                .any(|c| args.trim_start().starts_with(c)),
                "{line}"
            );
        }
    }
}

#[cfg(test)]
mod home_tests {
    use super::pick_home;

    #[cfg(unix)]
    #[test]
    fn problems_message_flattens_paths_and_messages() {
        use super::problems_message;
        let p = std::path::PathBuf::from("/w/a\u{1b}[31m\nb/opencode.json");
        let m = problems_message(&[(p, "serves workspace x\ny\u{2028}z".into())]);
        assert!(
            !m.chars().any(|c| (c as u32) < 0x20 || c == '\u{2028}'),
            "{m:?}"
        );
    }
    use std::ffi::OsString;

    fn os(s: &str) -> Option<OsString> {
        Some(OsString::from(s))
    }

    #[test]
    fn home_wins_when_set() {
        let h = pick_home(os("/h"), os("C:\\u"), true).unwrap();
        assert_eq!(h, std::path::PathBuf::from("/h"));
    }

    #[test]
    fn userprofile_only_on_windows() {
        assert_eq!(
            pick_home(None, os("C:\\u"), true).unwrap(),
            std::path::PathBuf::from("C:\\u")
        );
        assert_eq!(
            pick_home(os(""), os("C:\\u"), true).unwrap(),
            std::path::PathBuf::from("C:\\u")
        );
        assert!(pick_home(None, os("C:\\u"), false).is_err());
    }

    #[test]
    fn neither_is_an_error_with_hint() {
        let e = pick_home(os(""), os(""), true).unwrap_err().to_string();
        assert!(e.contains("USERPROFILE"), "{e}");
        assert!(pick_home(None, None, false).is_err());
    }
}
