//! `barnhouse setup <agent>` — shows the exact configuration change and
//! writes it only after confirmation (ADR 0020).

use std::fmt::Write as _;
use std::io::{BufRead, IsTerminal, Write as _};
use std::path::{Path, PathBuf};

use barnhouse_application::setup::{self, SetupPlan, SetupRequest};
use barnhouse_application::workspace::{Check, CheckStatus};
use barnhouse_application::{AppError, AppResult};
use barnhouse_claude_code as claude_code;
use barnhouse_shared::text::untrusted_line;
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

fn confirm(count: usize, trust: bool) -> AppResult<bool> {
    match (count, trust) {
        (0, _) => eprint!("Trust this workspace? [y/N] "),
        (n, true) => eprint!(
            "Write {n} file(s) and trust this workspace? Previous versions are backed up. [y/N] "
        ),
        (n, false) => eprint!("Write {n} file(s)? Previous versions are backed up. [y/N] "),
    }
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
            per_project: args.per_project,
        },
    )?;
    // `--per-project`: the workspace to trust once the plan is confirmed.
    // Everything that can refuse is checked now, so a refusal writes nothing.
    let trust = match &plan.trust {
        Some(root) => Some(prepare_trust(layout, root)?),
        None => None,
    };
    let trust_needed = trust.as_ref().is_some_and(|t| !t.already);
    // What `workspace trust` shows before it asks: shown before the prompt, in
    // `--yes` output and in a dry run, whenever trust is still to be recorded.
    let review = trust
        .as_ref()
        .map(|t| t.review.as_str())
        .unwrap_or_default();
    let write = if (plan.files.is_empty() && !trust_needed) || args.dry_run {
        false
    } else if args.yes {
        true
    } else if !out.is_json() && std::io::stdin().is_terminal() {
        out.raw(review);
        out.raw(&render(&plan));
        if !confirm(plan.files.len(), trust_needed)? {
            out.raw("Nothing written.\n");
            return Ok(Exit::Success);
        }
        let (applied, added) = commit(layout, &plan, trust.as_ref())?;
        out.raw(&written(&applied));
        out.raw(&trusted_line(&plan, added));
        return Ok(Exit::Success);
    } else {
        return Err(AppError::InvalidInput(
            "not asking without a terminal: pass --dry-run to see the change or --yes to write it or record trust"
                .into(),
        ));
    };
    if !write {
        // Nothing to confirm: a dry run, or everything is already in place.
        let already = !args.dry_run && trust.as_ref().is_some_and(|t| t.already);
        let mut data = serde_json::to_value(&plan)
            .map_err(|e| AppError::Internal(format!("cannot serialize the plan: {e}")))?;
        if let (true, Some(root)) = (already, &plan.trust) {
            data["trusted"] = json!({ "root": root, "added": false });
        }
        out.success(&data, || {
            let line = if already {
                trusted_line(&plan, Some(false))
            } else {
                String::new()
            };
            format!("{review}{}{line}", render(&plan))
        });
        return Ok(Exit::Success);
    }
    let (applied, added) = commit(layout, &plan, trust.as_ref())?;
    let mut data = json!({ "plan": plan, "written": applied });
    if let (Some(root), Some(added)) = (&plan.trust, added) {
        data["trusted"] = json!({ "root": root, "added": added });
    }
    out.success(&data, || {
        format!(
            "{review}{}{}{}",
            render(&plan),
            written(&applied),
            trusted_line(&plan, added)
        )
    });
    Ok(Exit::Success)
}

/// The trust record, loaded and checked before anything is written.
struct TrustPlan {
    store: barnhouse_workspace::TrustStore,
    root: PathBuf,
    already: bool,
    /// `workspace trust`'s review of the configuration (empty when the root is
    /// already trusted).
    review: String,
}

/// Refuse (before anything is written) what `workspace trust` would refuse: a
/// root this user does not own, a trust file that cannot be used, and a
/// configuration that does not parse (the review needs it).
fn prepare_trust(layout: &WorkspaceLayout, root: &Path) -> AppResult<TrustPlan> {
    barnhouse_workspace::check_owner(root)?;
    let store = crate::trust_commands::trust_store()
        .map_err(|problem| AppError::InvalidInput(untrusted_line(&problem)))?;
    let (list, problem) = store.load();
    if let Some(problem) = problem {
        return Err(AppError::InvalidInput(format!(
            "the trust file cannot be used: {}",
            untrusted_line(&problem)
        )));
    }
    let already = list.contains(root);
    let review = if already {
        String::new()
    } else {
        format!("{}\n", crate::trust_commands::review(layout)?)
    };
    Ok(TrustPlan {
        already,
        store,
        root: root.to_path_buf(),
        review,
    })
}

/// Record trust (if asked for and not yet recorded), then write the files. The
/// trust comes first: when it fails nothing is written. Returns what was
/// written and, with `--per-project`, whether the root was newly trusted.
fn commit(
    layout: &WorkspaceLayout,
    plan: &SetupPlan,
    trust: Option<&TrustPlan>,
) -> AppResult<(Vec<setup::AppliedFile>, Option<bool>)> {
    // Trust first: if recording it fails, nothing has been written. If the
    // files then fail, the trust stays (it is the user's own, confirmed
    // workspace, and untrusting only removes access), and the error says so.
    let added = match trust {
        Some(t) if !t.already => Some(t.store.add(&t.root)?),
        Some(_) => Some(false),
        None => None,
    };
    let applied = if plan.files.is_empty() {
        Vec::new()
    } else {
        match setup::apply(layout, plan) {
            Ok(applied) => applied,
            Err(e) => {
                if let (Some(true), Some(root)) = (added, &plan.trust) {
                    eprintln!(
                        "note: the workspace is now trusted; undo with {}",
                        untrust_hint(root)
                    );
                }
                return Err(e);
            }
        }
    };
    Ok((applied, added))
}

/// How to undo trust for `root`, in the style of `workspace trust`: the path
/// when it can be typed as shown, else "in that directory".
fn untrust_hint(root: &Path) -> String {
    let name = root.to_string_lossy();
    if crate::trust_commands::shown(root) == name {
        format!(
            "`barnhouse workspace untrust {}`",
            crate::trust_commands::quoted(&name)
        )
    } else {
        "`barnhouse workspace untrust` run in that directory".to_owned()
    }
}

fn trusted_line(plan: &SetupPlan, added: Option<bool>) -> String {
    match (&plan.trust, added) {
        (Some(root), Some(true)) => format!(
            "trusted {}. Undo with {}.\n",
            crate::trust_commands::shown(root),
            untrust_hint(root)
        ),
        (Some(root), Some(false)) => {
            format!("already trusted: {}\n", crate::trust_commands::shown(root))
        }
        _ => String::new(),
    }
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
