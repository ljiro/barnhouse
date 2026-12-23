//! `barnhouse task|session|events|hooks ...` — translation and rendering only.

use std::fmt::Write as _;
use std::io::Read;
use std::path::Path;

use barnhouse_application::edit_context::{DeliveryRequest, EditContextService, Moment};
use barnhouse_application::{AgentService, AppError, AppResult, NewTask, Services, TaskChanges};
use barnhouse_claude_code::{self as claude_code, Translation};
use barnhouse_context::render_recovery;
use barnhouse_database::SqliteStoreProvider;
use barnhouse_domain::agent::{AgentEvent, AgentSession, Task, TaskStatus};
use barnhouse_domain::memory::Actor;
use barnhouse_repositories::GitCli;
use barnhouse_workspace::WorkspaceLayout;

use crate::cli::{ClaudeCodeCommand, SessionCommand, TaskCommand};
use crate::commands::CliServices;
use crate::exit::Exit;
use crate::output::Output;

/// Largest generic event accepted on stdin.
const MAX_EVENT_BYTES: usize = 1024 * 1024;
/// Recovery briefs printed by the CLI.
const CLI_BRIEF_CHARS: usize = 20_000;

fn local_user() -> Actor {
    Actor::human("local-user")
}

fn short(id: &barnhouse_shared::Uid) -> String {
    let s = id.to_string();
    s[s.len() - 8..].to_owned()
}

fn task_line(t: &Task, focused: bool) -> String {
    format!(
        "{}{} {:<12} {}{}",
        if focused { "*" } else { " " },
        short(&t.id),
        t.status.as_str(),
        t.title,
        if t.repositories.is_empty() {
            String::new()
        } else {
            format!(
                "  [{}]",
                t.repositories
                    .iter()
                    .map(|r| r.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
    )
}

fn session_line(s: &AgentSession) -> String {
    format!(
        "{}  {:<12} {:<6} {}  last seen {}{}",
        short(&s.id),
        s.client.kind,
        s.status.as_str(),
        s.external_id,
        s.last_seen_at,
        s.task_id
            .map(|t| format!("  task {}", short(&t)))
            .unwrap_or_default()
    )
}

/// Read stdin up to `max` bytes; `None` when it is longer.
fn read_stdin(max: usize) -> std::io::Result<Option<Vec<u8>>> {
    let mut buf = Vec::new();
    std::io::stdin()
        .lock()
        .take(max as u64 + 1)
        .read_to_end(&mut buf)?;
    Ok((buf.len() <= max).then_some(buf))
}

pub fn task(cmd: &TaskCommand, services: &CliServices, out: &Output) -> AppResult<Exit> {
    let (svc, layout) = (&services.agent, &services.layout);
    match cmd {
        TaskCommand::Create {
            title,
            description,
            repos,
            start,
        } => {
            let t = svc.create_task(
                layout,
                &local_user(),
                NewTask {
                    title: title.join(" "),
                    description: description.clone(),
                    repositories: repos.clone(),
                    start: *start,
                },
            )?;
            out.success(&t, || {
                format!(
                    "Created task {} ({}){}",
                    short(&t.id),
                    t.status,
                    if *start { ", focused" } else { "" }
                )
            });
        }
        TaskCommand::List {
            statuses,
            all,
            limit,
        } => {
            let statuses = if *all {
                TaskStatus::ALL.to_vec()
            } else {
                statuses.clone()
            };
            let list = svc.list_tasks(layout, &statuses, *limit)?;
            out.success(&list, || {
                let mut s = String::new();
                if list.items.is_empty() {
                    s.push_str("No tasks. Create one with `barnhouse task create <title>`.\n");
                }
                for t in &list.items {
                    let _ = writeln!(s, "{}", task_line(t, list.focused_task_id == Some(t.id)));
                }
                s
            });
        }
        TaskCommand::Show { id } => {
            let d = svc.get_task(layout, id.as_deref())?;
            out.success(&d, || {
                let t = &d.task;
                let mut s = format!("{}\n", task_line(t, d.focused));
                let _ = writeln!(s, "  id       {}", t.id);
                let _ = writeln!(s, "  created  {} by {}", t.created_at, t.created_by);
                if let Some(desc) = &t.description {
                    let _ = writeln!(s, "\n  {}", desc.replace('\n', "\n  "));
                }
                if let Some(o) = &t.outcome {
                    let _ = writeln!(s, "\n  outcome: {o}");
                }
                let _ = writeln!(s, "\n  checkpoints ({})", d.checkpoint_count);
                for c in &d.checkpoints {
                    let _ = writeln!(
                        s,
                        "    {}  {}  {}",
                        c.created_at,
                        c.created_by,
                        c.summary.lines().next().unwrap_or_default()
                    );
                }
                let _ = writeln!(s, "\n  sessions ({})", d.sessions.len());
                for x in &d.sessions {
                    let _ = writeln!(s, "    {}", session_line(x));
                }
                let _ = writeln!(s, "\n  changed files ({})", d.file_changes.len());
                for c in &d.file_changes {
                    let _ = writeln!(s, "    {}:{} ({}×)", c.repository_id, c.path, c.count);
                }
                s
            });
        }
        TaskCommand::Start { id } => {
            let t = svc.start_task(layout, &local_user(), id)?;
            out.success(&t, || {
                format!(
                    "Task {} is in progress and focused: {}",
                    short(&t.id),
                    t.title
                )
            });
        }
        TaskCommand::Update {
            id,
            title,
            description,
            status: new_status,
            outcome,
        } => {
            let t = svc.update_task(
                layout,
                &local_user(),
                id,
                TaskChanges {
                    title: title.clone(),
                    description: description.clone(),
                    status: *new_status,
                    outcome: outcome.clone(),
                },
            )?;
            out.success(&t, || task_line(&t, false));
        }
        TaskCommand::Checkpoint { id, summary, next } => {
            let c = svc.checkpoint(layout, &local_user(), id.as_deref(), summary, next)?;
            out.success(&c, || {
                format!(
                    "Checkpoint {} recorded for task {} ({} repositories)",
                    short(&c.id),
                    short(&c.task_id),
                    c.repositories.len()
                )
            });
        }
        TaskCommand::Recover { id } => {
            let b = svc.recover(layout, id.as_deref())?;
            out.success(&b, || render_recovery(&b, CLI_BRIEF_CHARS));
        }
    }
    Ok(Exit::Success)
}

pub fn session(cmd: &SessionCommand, services: &CliServices, out: &Output) -> AppResult<Exit> {
    let SessionCommand::List { active, limit } = cmd;
    let list = services.agent.sessions(&services.layout, *active, *limit)?;
    out.success(&list, || {
        let mut s = String::new();
        if list.is_empty() {
            s.push_str("No agent sessions recorded.\n");
        }
        for x in &list {
            let _ = writeln!(s, "{}", session_line(x));
        }
        s
    });
    Ok(Exit::Success)
}

pub fn ingest(services: &CliServices, out: &Output) -> AppResult<Exit> {
    let bytes = read_stdin(MAX_EVENT_BYTES)
        .map_err(|e| AppError::InvalidInput(format!("cannot read stdin: {e}")))?
        .ok_or_else(|| AppError::InvalidInput(format!("event exceeds {MAX_EVENT_BYTES} bytes")))?;
    let event: AgentEvent = serde_json::from_slice(&bytes)
        .map_err(|e| AppError::InvalidInput(format!("invalid agent event: {e}")))?;
    let mut outcome = services.agent.ingest(&services.layout, event)?;
    outcome.index_refresh = refresh_edited(services, &outcome);
    out.success(&outcome, || {
        format!(
            "{} recorded for session {} ({} files, {} ignored)",
            outcome.event_type,
            short(&outcome.session.id),
            outcome.recorded.len(),
            outcome.ignored
        )
    });
    Ok(Exit::Success)
}

pub fn claude_code(
    cmd: &ClaudeCodeCommand,
    workspace: Option<&Path>,
    out: &Output,
    git: &GitCli,
) -> AppResult<Exit> {
    match cmd {
        ClaudeCodeCommand::Run => {
            // Fail open: a hook problem must never disturb the agent session.
            if let Err(e) = run_hook(workspace, git) {
                eprintln!("barnhouse hook: {e}");
            }
            Ok(Exit::Success)
        }
        ClaudeCodeCommand::Settings { program } => {
            let program = match program {
                Some(p) => p.clone(),
                None => std::env::current_exe()
                    .and_then(std::fs::canonicalize)
                    .map_err(|e| {
                        AppError::Internal(format!("cannot locate this executable: {e}"))
                    })?,
            };
            let ws = match workspace {
                Some(p) => WorkspaceLayout::open_existing(p).ok(),
                // A workspace that is not owned or not trusted is "no
                // workspace" here (ADR 0075).
                None => std::env::current_dir()
                    .ok()
                    .and_then(|d| crate::trust_commands::discover_trusted(&d).ok()),
            };
            // The prompt and Stop hooks are only offered when the workspace
            // enables them.
            let cx = ws
                .as_ref()
                .and_then(|l| barnhouse_config::load(&l.config_path()).ok())
                .and_then(|c| c.context)
                .unwrap_or_default();
            let settings = claude_code::settings(
                &program.display().to_string(),
                ws.as_ref().map(|l| l.root_str()),
                cx.prompt_time,
                cx.session_end_nudge,
            );
            if out.is_json() {
                out.success(&settings, String::new);
            } else {
                out.raw(&format!(
                    "{}\n",
                    serde_json::to_string_pretty(&settings)
                        .map_err(|e| AppError::Internal(e.to_string()))?
                ));
            }
            Ok(Exit::Success)
        }
    }
}

/// How long re-indexing after a reported edit may hold up the agent. Paths
/// not done in time stay queued for the next refresh or query.
pub const EDIT_REFRESH_BUDGET: std::time::Duration = std::time::Duration::from_millis(1_500);

/// Re-index the files a `FILES_MODIFIED` event recorded, if enabled.
/// Problems are reported in the result, never raised: recording the event
/// already succeeded.
fn refresh_edited(
    services: &CliServices,
    outcome: &barnhouse_application::IngestOutcome,
) -> Option<barnhouse_application::RefreshReport> {
    if outcome.event_type != "FILES_MODIFIED" || outcome.recorded.is_empty() {
        return None;
    }
    let layout = &services.layout;
    let cfg = barnhouse_config::load(&layout.config_path()).ok()?;
    if !cfg.indexing.auto_refresh {
        return None;
    }
    use barnhouse_application::IndexService as _;
    services
        .index
        .refresh(
            layout,
            &barnhouse_application::RefreshRequest {
                paths: outcome.recorded.clone(),
                repositories: Vec::new(),
                budget: Some(EDIT_REFRESH_BUDGET),
            },
            &barnhouse_shared::CancelToken::new(),
        )
        .inspect_err(|e| {
            tracing::debug!(
                target: "barnhouse::diag",
                pid = std::process::id(),
                reason = "error",
                error = %e,
                "edit refresh failed"
            );
        })
        .ok()
}

/// This process's parent: the agent client that started a hook or the MCP
/// server. Unix only (elsewhere sessions are not tied to MCP calls).
pub fn parent_pid() -> Option<u32> {
    #[cfg(unix)]
    {
        Some(std::os::unix::process::parent_id()).filter(|p| *p > 1)
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// The parent of another process, via `ps` (fixed arguments, no shell).
fn parent_of(pid: u32) -> Option<u32> {
    if !cfg!(unix) {
        return None;
    }
    let out = std::process::Command::new("ps")
        .args(["-o", "ppid=", "-p", &pid.to_string()])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .ok()
        .filter(|p: &u32| *p > 1)
}

fn run_hook(workspace: Option<&Path>, git: &GitCli) -> Result<(), String> {
    let Some(bytes) = read_stdin(claude_code::MAX_HOOK_INPUT_BYTES).map_err(|e| e.to_string())?
    else {
        return Ok(()); // Oversized input (e.g. a huge Write): nothing to record.
    };
    let translation = claude_code::translate(&bytes)?;
    let cwd = match &translation {
        Translation::Event { cwd, .. }
        | Translation::BeforeEdit { cwd, .. }
        | Translation::Prompt { cwd, .. }
        | Translation::Stop { cwd, .. }
        | Translation::PreCompact { cwd, .. } => cwd.clone(),
        Translation::Ignore(_) => return Ok(()),
    };
    // The configured workspace, else the one containing the session directory.
    let start = match cwd {
        Some(c) => Path::new(&c).to_path_buf(),
        None => std::env::current_dir().map_err(|e| e.to_string())?,
    };
    let layout = match workspace {
        // Pinned (`--workspace` or `BARNHOUSE_WORKSPACE`): a workspace that
        // fails to open is an error worth showing.
        Some(w) => WorkspaceLayout::open_existing(w),
        // Nothing pinned (user-scope hooks, ADR 0073): a project without a
        // Barnhouse workspace is normal, so the hook stays silent. So is one
        // that is not owned by the user or not trusted (ADR 0075): its
        // configuration is not read, nothing is opened or run, and the hook
        // adds no text for the agent to act on.
        None => match crate::trust_commands::discover_trusted(&start) {
            Err(
                e @ (barnhouse_workspace::WorkspaceError::NotFound { .. }
                | barnhouse_workspace::WorkspaceError::NotTrusted { .. }
                | barnhouse_workspace::WorkspaceError::NotOwned { .. }),
            ) => {
                tracing::debug!(error = %e, "hook: no usable workspace; nothing done");
                return Ok(());
            }
            found => found,
        },
    }
    .map_err(|e| e.to_string())?;
    let services = Services::new(layout, SqliteStoreProvider, git.clone());
    let layout = &services.layout;
    let client = barnhouse_domain::agent::ClientInfo {
        kind: claude_code::CLIENT_KIND.into(),
        version: None,
    };
    let give = |session_id: String,
                agent: Option<String>,
                moment: Moment,
                hook_event: &str|
     -> Result<(), String> {
        let delivery = services
            .edit_context
            .deliver(
                layout,
                DeliveryRequest {
                    client: client.clone(),
                    session_id,
                    agent,
                    moment,
                },
                &barnhouse_shared::CancelToken::new(),
            )
            .map_err(|e| e.to_string())?;
        if let Some(text) = delivery.text {
            println!("{}", claude_code::context_output(hook_event, &text));
        }
        Ok(())
    };
    // Any hook event revives a session that expired while idle; events that
    // are recorded do so as part of recording.
    if let Translation::BeforeEdit { session_id, .. }
    | Translation::Prompt { session_id, .. }
    | Translation::Stop { session_id, .. }
    | Translation::PreCompact { session_id, .. } = &translation
        && let Err(e) = services
            .agent
            .reactivate_session(layout, &client.kind, session_id)
    {
        eprintln!("barnhouse hook: {e}");
    }
    match translation {
        // Plain stdout: Claude Code uses it as instructions for the summary.
        Translation::PreCompact { session_id, .. } => {
            if let Some(notes) = services
                .edit_context
                .compaction_notes(layout, &client, &session_id)
                .map_err(|e| e.to_string())?
            {
                print!("{notes}");
            }
            Ok(())
        }
        Translation::BeforeEdit {
            session_id,
            path,
            agent_id,
            ..
        } => give(
            session_id,
            agent_id,
            Moment::BeforeEdit(vec![path]),
            "PreToolUse",
        ),
        Translation::Prompt { session_id, .. } => {
            // Read the prompt only when prompt-time context is enabled.
            let enabled = barnhouse_config::load(&layout.config_path())
                .map(|c| c.context.unwrap_or_default().prompt_time)
                .unwrap_or(false);
            if !enabled {
                return Ok(());
            }
            let prompt = claude_code::prompt_text(&bytes)?;
            give(session_id, None, Moment::Prompt(prompt), "UserPromptSubmit")
        }
        Translation::Event {
            event, agent_id, ..
        } => {
            let session_id = event.session_id.clone();
            let starting = matches!(
                event.body,
                barnhouse_domain::agent::AgentEventBody::SessionStarted { .. }
            );
            let outcome = services
                .agent
                .ingest(layout, event)
                .map_err(|e| e.to_string())?;
            // The client running this session: its MCP server will look
            // itself up by the same process id (the hook's parent, or that
            // process's parent when a shell sits in between).
            if starting && let Some(pid) = parent_pid() {
                let pids: Vec<u32> = std::iter::once(pid).chain(parent_of(pid)).collect();
                if let Err(e) = services.agent.note_client_processes(
                    layout,
                    claude_code::CLIENT_KIND,
                    &session_id,
                    &pids,
                ) {
                    eprintln!("barnhouse hook: {e}");
                }
            }
            if let Some(report) = refresh_edited(&services, &outcome)
                && let Some(failed) = report
                    .repositories
                    .iter()
                    .find(|r| r.outcome == barnhouse_application::RefreshOutcome::Failed)
            {
                eprintln!(
                    "barnhouse hook: refresh {}: {}",
                    failed.repository_id,
                    failed.message.as_deref().unwrap_or_default()
                );
            }
            if let Some(brief) = outcome.brief {
                let context = render_recovery(&brief, claude_code::MAX_CONTEXT_CHARS);
                println!("{}", claude_code::session_start_output(&context));
            } else if starting {
                // No focused task: say what is indexed and which tools exist.
                // A failure prints nothing.
                match services.agent.orientation(layout) {
                    Ok(Some(text)) => {
                        println!("{}", claude_code::session_start_output(&text));
                    }
                    Ok(None) => {}
                    Err(e) => eprintln!("barnhouse hook: {e}"),
                }
            } else if outcome.event_type == "FILES_MODIFIED" && !outcome.recorded.is_empty() {
                give(
                    session_id,
                    agent_id,
                    Moment::AfterEdit(outcome.recorded.clone()),
                    "PostToolUse",
                )?;
            }
            Ok(())
        }
        Translation::Stop { session_id, .. } => {
            // Once per session, only if enabled and the session changed files.
            let delivery = services
                .edit_context
                .deliver(
                    layout,
                    DeliveryRequest {
                        client: client.clone(),
                        session_id,
                        agent: None,
                        moment: Moment::SessionEnd,
                    },
                    &barnhouse_shared::CancelToken::new(),
                )
                .map_err(|e| e.to_string())?;
            if let Some(text) = delivery.text {
                println!("{}", claude_code::stop_output(&text));
            }
            Ok(())
        }
        Translation::Ignore(_) => Ok(()),
    }
}
