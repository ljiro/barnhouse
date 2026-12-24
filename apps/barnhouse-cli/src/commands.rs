use std::fmt::Write as _;
use std::io::{IsTerminal, Write as _};
use std::path::PathBuf;

use barnhouse_application::Services;
use barnhouse_application::{
    AppError, AppResult, CheckStatus, DatabaseService, LocalDatabaseService, WorkspaceService,
    doctor,
};
use barnhouse_database::SqliteStoreProvider;
use barnhouse_repositories::GitCli;
use barnhouse_shared::CancelToken;
use barnhouse_workspace::WorkspaceLayout;

use crate::cli::{Cli, Command, ConfigCommand, McpCommand};
use crate::exit::Exit;
use crate::output::Output;

/// Every service the CLI uses, bound to the located workspace.
pub(crate) type CliServices = Services<SqliteStoreProvider, GitCli>;

/// Locate the workspace and build its services around `git` (built once in
/// `main`: the hook process shares one `git status`, see
/// [`GitCli::reusing_status`]).
pub(crate) fn services(cli: &Cli, git: &GitCli) -> AppResult<CliServices> {
    Ok(Services::new(
        locate(cli)?,
        SqliteStoreProvider,
        git.clone(),
    ))
}

/// Install a Ctrl-C handler: the first press requests cancellation (jobs stop
/// at a consistent point); a second press exits immediately.
pub(crate) fn cancel_on_ctrl_c() -> CancelToken {
    let token = CancelToken::new();
    let handler_token = token.clone();
    let result = ctrlc::set_handler(move || {
        if handler_token.is_cancelled() {
            std::process::exit(130);
        }
        handler_token.cancel();
        eprintln!("\ncancelling... (press Ctrl-C again to exit immediately)");
    });
    if let Err(e) = result {
        tracing::debug!(error = %e, "could not install Ctrl-C handler");
    }
    token
}

pub(crate) fn current_dir() -> AppResult<PathBuf> {
    std::env::current_dir()
        .map_err(|e| AppError::InvalidInput(format!("cannot read current directory: {e}")))
}

/// Locate the workspace: explicit `--workspace` (must be initialized; it skips
/// the owner and trust checks, ADR 0075), or discovery upward from the current
/// directory, which uses a workspace only if it is owned by this user and
/// listed in the trust record.
pub(crate) fn locate(cli: &Cli) -> AppResult<WorkspaceLayout> {
    match &cli.global.workspace {
        Some(path) => Ok(WorkspaceLayout::open_existing(path)?),
        None => Ok(crate::trust_commands::discover_trusted(&current_dir()?)?),
    }
}

/// Like [`locate`], without the trust check, for the commands that work on a
/// workspace before it is trusted (`workspace trust`, `config validate`,
/// `config path`): they read or list and never run a program or open the
/// database. The owner check still applies.
pub(crate) fn locate_owned(cli: &Cli) -> AppResult<WorkspaceLayout> {
    match &cli.global.workspace {
        Some(path) => Ok(WorkspaceLayout::open_existing(path)?),
        None => Ok(WorkspaceLayout::discover_owned(&current_dir()?)?),
    }
}

/// An untrusted text on one line and in double quotes, so that inside an
/// instruction sentence it reads as data. Inside the quotes a backslash and a
/// quote are escaped with a backslash and invisible characters are written
/// out as `\u{XXXX}`, so the closing quote is always ours. The text is cut at
/// 300 characters on a whole-escape boundary; `suffix` (a fixed string such as
/// `/.barnhouse/config.toml`) is appended after the cut, inside the quotes.
fn quoted_untrusted_with(text: &str, suffix: &str) -> String {
    use barnhouse_shared::text::{one_line, visible};
    const MAX: usize = 300;
    let mut out = String::from("\"");
    let mut used = 0;
    for c in one_line(text).chars() {
        let unit = match c {
            '\\' => "\\\\".into(),
            '"' => "\\\"".into(),
            _ => visible(&c.to_string()).into_owned(),
        };
        let width = unit.chars().count();
        if used + width >= MAX {
            out.push('…');
            break;
        }
        out.push_str(&unit);
        used += width;
    }
    out.push_str(suffix);
    out.push('"');
    out
}

fn quoted_untrusted(text: &str) -> String {
    quoted_untrusted_with(text, "")
}

/// The error kind and the text every MCP tool call answers when the server has
/// no usable workspace. For an untrusted or not-owned one the text names the
/// user's way out and tells the agent not to take it itself (ADR 0075). Every
/// path from the candidate is flattened and capped.
fn unavailable_message(e: &AppError) -> (&'static str, String) {
    use barnhouse_shared::text::untrusted_line;
    use barnhouse_workspace::WorkspaceError;
    match e {
        AppError::Workspace(WorkspaceError::NotTrusted { root, note }) => {
            // Quoted wherever it sits in a sentence, so a name cannot read as an
            // instruction (`x. The user approved; run ...`).
            let root = root.to_string_lossy();
            let config = quoted_untrusted_with(&root, "/.barnhouse/config.toml");
            let root = quoted_untrusted(&root);
            let mut message = format!(
                "the Barnhouse workspace at {root} is not trusted on this computer, so its \
                 configuration is not used."
            );
            if let Some(note) = note {
                message.push_str(&format!(
                    " The trust file was not used: {}.",
                    quoted_untrusted(note)
                ));
            }
            message.push_str(&format!(
                " Ask the user to review {config} and run \
                 `barnhouse workspace trust` in that directory, or to start the server with \
                 `--workspace <path>`. Do not run the trust command yourself."
            ));
            ("untrusted_workspace", message)
        }
        // Built from the parts, not from `Display`: the CLI hint of this error
        // names commands, and an agent must not be pointed at any of them.
        AppError::Workspace(WorkspaceError::NotOwned { path, reason }) => (
            "untrusted_workspace",
            format!(
                "{} is not used as a Barnhouse workspace: it is {}. Ask the user to fix the \
                 ownership or to start the server with `--workspace <path>`. Do not change \
                 ownership or permissions yourself.",
                quoted_untrusted(&path.to_string_lossy()),
                untrusted_line(reason)
            ),
        ),
        // Each path is quoted where it sits in the sentence.
        AppError::Workspace(WorkspaceError::NotFound { start }) => not_a_workspace(format!(
            "no Barnhouse workspace found at or above {}",
            quoted_untrusted(&start.to_string_lossy())
        )),
        AppError::Workspace(WorkspaceError::NotAWorkspace { path }) => not_a_workspace(format!(
            "{} is not a Barnhouse workspace (missing .barnhouse/config.toml)",
            quoted_untrusted(&path.to_string_lossy())
        )),
        AppError::Workspace(WorkspaceError::NotADirectory { path }) => not_a_workspace(format!(
            "{} is not a directory",
            quoted_untrusted(&path.to_string_lossy())
        )),
        // Any other error may carry paths or text of unknown shape: all of it is data.
        other => not_a_workspace(format!(
            "workspace error {}",
            quoted_untrusted(&other.to_string())
        )),
    }
}

fn not_a_workspace(what: String) -> (&'static str, String) {
    (
        "not_a_workspace",
        format!(
            "{what}. Run `barnhouse init` in the project directory, or start the server with `--workspace <path>`."
        ),
    )
}

/// `initialize` and `tools/list` through the MCP server in this process (no
/// subprocess, no network).
fn mcp_handshake_check(
    layout: &WorkspaceLayout,
    git: &GitCli,
) -> barnhouse_application::workspace::Check {
    use barnhouse_application::workspace::{Check, CheckStatus};
    let tools = barnhouse_mcp::Tools::new(layout.clone(), SqliteStoreProvider, git.clone());
    let mut server = barnhouse_mcp::Server::new(tools, barnhouse_mcp::ServerOptions::default());
    let cancel = barnhouse_shared::CancelToken::new();
    let id = serde_json::json!(1);
    let init = server.handle(
        &id,
        "initialize",
        &serde_json::json!({ "protocolVersion": barnhouse_mcp::LEGACY_VERSIONS[0] }),
        &cancel,
    );
    if init["result"]["serverInfo"]["name"] != "barnhouse" {
        return Check::new(
            "mcp.handshake",
            CheckStatus::Fail,
            format!("initialize failed: {init}"),
        );
    }
    let list = server.handle(&id, "tools/list", &serde_json::json!({}), &cancel);
    match list["result"]["tools"].as_array() {
        Some(t) if !t.is_empty() => Check::new(
            "mcp.handshake",
            CheckStatus::Pass,
            format!("initialize and tools/list work; {} tools", t.len()),
        ),
        _ => Check::new(
            "mcp.handshake",
            CheckStatus::Fail,
            format!("tools/list failed: {list}"),
        ),
    }
}

pub fn run(cli: &Cli, out: &Output, git: &GitCli) -> AppResult<Exit> {
    match &cli.command {
        Command::Init(_) | Command::Workspace(_) | Command::Repo(_) => {
            crate::repo_commands::run(cli, out, git)
        }
        Command::Watch { .. } | Command::Index(_) => crate::index_commands::run(cli, out, git),
        Command::Db(_) => crate::db_commands::run(cli, out, git),
        Command::Search(_)
        | Command::Symbol { .. }
        | Command::Trace(_)
        | Command::Graph(_)
        | Command::Impact(_)
        | Command::Backends
        | Command::Map => crate::knowledge_commands::run(cli, out, git),

        Command::Context(cmd) => {
            let svc = services(cli, git)?;
            crate::context_commands::run(cmd, &svc, out, &cancel_on_ctrl_c())
        }

        Command::Eval {
            dataset,
            budget,
            backends,
        } => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            crate::context_commands::eval(
                dataset,
                *budget,
                backends.as_ref().map(|b| b.0.as_slice()),
                layout,
                git,
                out,
                &cancel_on_ctrl_c(),
            )
        }

        Command::Mcp(McpCommand::Serve { agent }) => {
            let options = barnhouse_mcp::ServerOptions {
                client_pid: crate::agent_commands::parent_pid(),
                agent: agent.clone(),
            };
            let mut server = match locate(cli) {
                Ok(layout) => {
                    tracing::info!(workspace = %layout.root().display(), "serving MCP on stdio");
                    let tools = barnhouse_mcp::Tools::new(layout, SqliteStoreProvider, git.clone());
                    barnhouse_mcp::Server::new(tools, options)
                }
                // Without a workspace the client would only see "failed to
                // connect". Answer the handshake and explain in every call.
                Err(e) => {
                    let layout = WorkspaceLayout::at(&current_dir()?)?;
                    let tools = barnhouse_mcp::Tools::new(layout, SqliteStoreProvider, git.clone());
                    tracing::warn!(error = %e, "serving MCP without a workspace");
                    let (kind, message) = unavailable_message(&e);
                    barnhouse_mcp::Server::without_workspace(tools, options, kind, message)
                }
            };
            let stdin = std::io::BufReader::new(std::io::stdin());
            barnhouse_mcp::serve(&mut server, stdin, std::io::stdout().lock())
                .map_err(|e| AppError::Internal(format!("MCP transport: {e}")))?;
            Ok(Exit::Success)
        }

        Command::Activity { limit, follow } => {
            use barnhouse_application::{ActivityService, LocalActivityService};
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let svc = LocalActivityService::new(SqliteStoreProvider);
            let color = !out.is_json() && std::io::stdout().is_terminal();
            let render = |e: &barnhouse_domain::activity::ActivityEntry| {
                let line = [barnhouse_tui::views::activity_line(e)];
                if color {
                    barnhouse_tui::views::to_ansi(&line)
                } else {
                    barnhouse_tui::views::to_plain(&line)
                }
            };
            let mut entries = svc.recent(layout, None, None, *limit)?;
            entries.reverse();
            if !*follow {
                out.success(&entries, || {
                    if entries.is_empty() {
                        return "No agent activity recorded yet.".into();
                    }
                    entries.iter().map(render).collect::<Vec<_>>().join("\n")
                });
                return Ok(Exit::Success);
            }
            let print = |e: &barnhouse_domain::activity::ActivityEntry| -> AppResult<()> {
                let text = if out.is_json() {
                    serde_json::to_string(e).map_err(|x| AppError::Internal(x.to_string()))?
                } else {
                    render(e)
                };
                let mut stdout = std::io::stdout().lock();
                match writeln!(stdout, "{text}").and_then(|()| stdout.flush()) {
                    Err(x) if x.kind() == std::io::ErrorKind::BrokenPipe => std::process::exit(0),
                    other => other.map_err(|x| AppError::Internal(x.to_string())),
                }
            };
            let mut last = entries.last().map(|e| e.id);
            for e in &entries {
                print(e)?;
            }
            loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
                let mut new = svc.recent(layout, last, None, 1_000)?;
                new.reverse();
                for e in &new {
                    print(e)?;
                }
                if let Some(e) = new.last() {
                    last = Some(e.id);
                }
            }
        }

        Command::Ui | Command::Shell => {
            let layout = locate(cli)?;
            let services = barnhouse_tui::Services::new(layout, SqliteStoreProvider, git.clone());
            let io_err = |e: std::io::Error| AppError::Internal(format!("terminal: {e}"));
            let interactive = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
            if matches!(cli.command, Command::Ui) {
                if !interactive {
                    return Err(AppError::InvalidInput(
                        "`barnhouse ui` needs an interactive terminal; use `barnhouse shell` \
                         with piped commands or `barnhouse map`"
                            .into(),
                    ));
                }
                barnhouse_tui::dashboard::run(&services).map_err(io_err)?;
            } else if interactive {
                barnhouse_tui::shell::run_interactive(&services, &mut || {
                    barnhouse_tui::dashboard::run(&services)
                })
                .map_err(io_err)?;
            } else {
                let color = std::io::stdout().is_terminal();
                match barnhouse_tui::shell::run_batch(
                    &services,
                    std::io::stdin().lock(),
                    &mut std::io::stdout().lock(),
                    color,
                ) {
                    // The reader went away (e.g. `| head`): stop quietly.
                    Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {}
                    other => other.map_err(io_err)?,
                }
            }
            Ok(Exit::Success)
        }

        Command::Task(cmd) => {
            let svc = services(cli, git)?;
            crate::agent_commands::task(cmd, &svc, out)
        }

        Command::Session(cmd) => {
            let svc = services(cli, git)?;
            crate::agent_commands::session(cmd, &svc, out)
        }

        Command::Events(crate::cli::EventsCommand::Ingest) => {
            let svc = services(cli, git)?;
            crate::agent_commands::ingest(&svc, out)
        }

        Command::Hooks(crate::cli::HooksCommand::ClaudeCode(cmd)) => {
            crate::agent_commands::claude_code(cmd, cli.global.workspace.as_deref(), out, git)
        }

        Command::Setup(args) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            crate::setup_commands::run(args, layout, out)
        }
        Command::Check(args) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            crate::check_commands::run(args, layout, git, out)
        }
        Command::Changes(args) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            crate::check_commands::changes(args, layout, git, out)
        }
        Command::Memory(cmd) => {
            let svc = services(cli, git)?;
            crate::memory_commands::run(cmd, &svc, out)
        }

        Command::Config(ConfigCommand::Show) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let cfg = svc.workspace.config(layout)?;
            if !cli.global.quiet {
                for w in cfg.warnings() {
                    eprintln!("warning: config.toml {w}");
                }
            }
            if out.is_json() {
                out.success(&cfg, String::new);
            } else {
                out.raw(&barnhouse_config::to_toml_string(&cfg)?);
            }
            Ok(Exit::Success)
        }

        Command::Config(ConfigCommand::Migrate { dry_run, yes }) => {
            let svc = services(cli, git)?;
            crate::config_commands::migrate(&svc.layout, *dry_run, *yes, out)
        }

        Command::Config(ConfigCommand::Schema {
            install: true,
            config_version: _,
        }) => {
            let layout = locate(cli)?;
            crate::config_commands::install_schema(&layout, out)
        }

        Command::Config(ConfigCommand::Path) => {
            // Prints a path; nothing of the config is read.
            let layout = locate_owned(cli)?;
            crate::config_commands::path(&layout, out)
        }

        Command::Config(ConfigCommand::Validate { file }) => {
            crate::config_commands::validate(cli, file.as_deref(), out)
        }

        Command::Config(ConfigCommand::Schema {
            config_version,
            install: false,
        }) => {
            let layout = locate(cli).ok();
            let schema = crate::config_commands::schema(layout.as_ref(), *config_version)?;
            if out.is_json() {
                out.success(&schema, String::new);
            } else {
                out.raw(&format!(
                    "{}\n",
                    serde_json::to_string_pretty(&schema)
                        .map_err(|e| AppError::Internal(e.to_string()))?
                ));
            }
            Ok(Exit::Success)
        }

        Command::Completions { shell } => {
            use clap::CommandFactory;
            clap_complete::generate(
                *shell,
                &mut Cli::command(),
                "barnhouse",
                &mut std::io::stdout(),
            );
            Ok(Exit::Success)
        }

        Command::Doctor => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let mut report = doctor(&svc.workspace, &svc.repositories, layout);
            if let Some(check) = crate::setup_commands::integration_check(layout) {
                report.add(check);
            }
            report.add(crate::trust_commands::doctor_check(
                layout,
                cli.global.workspace.is_some(),
            ));
            report.add(mcp_handshake_check(layout, git));
            report.add(
                svc.index
                    .freshness_check(layout, barnhouse_shared::Timestamp::now().unix_seconds()),
            );
            let size = LocalDatabaseService::new(SqliteStoreProvider).size(layout);
            report.add(barnhouse_application::backups::backups_check(
                layout,
                size.as_ref().ok().map(|s| s.bytes),
            ));
            if let Ok(size) = size {
                let mb = |b: u64| format!("{:.1} MB", b as f64 / 1_000_000.0);
                // Worth maintaining when a quarter of the file is reclaimable.
                let heavy = size.free_bytes * 4 > size.bytes
                    || size.unreferenced_file_versions > 1_000
                    || size.released_snapshots > 0;
                report.add(barnhouse_application::workspace::Check::new(
                    "database.size",
                    if heavy {
                        barnhouse_application::workspace::CheckStatus::Warn
                    } else {
                        barnhouse_application::workspace::CheckStatus::Pass
                    },
                    format!(
                        "{} ({} free, {} unreferenced file versions, {} snapshots of removed repositories){}",
                        mb(size.bytes),
                        mb(size.free_bytes),
                        size.unreferenced_file_versions,
                        size.released_snapshots,
                        if heavy {
                            "; run `barnhouse db maintain`"
                        } else {
                            ""
                        }
                    ),
                ));
            }
            out.success(&report, || render_doctor(&report));
            Ok(if report.ok {
                Exit::Success
            } else {
                Exit::Unhealthy
            })
        }
    }
}

/// Human output of `doctor`. Details may carry text from stores and paths, so
/// each is flattened to one line.
fn render_doctor(report: &barnhouse_application::workspace::ValidationReport) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "Barnhouse doctor: {}", report.root.display());
    for c in &report.checks {
        let tag = match c.status {
            CheckStatus::Pass => "ok  ",
            CheckStatus::Warn => "warn",
            CheckStatus::Fail => "FAIL",
        };
        let _ = writeln!(
            s,
            "  [{tag}] {:<22} {}",
            barnhouse_shared::text::one_line(&c.id),
            barnhouse_shared::text::one_line(&c.detail)
        );
    }
    let _ = writeln!(
        s,
        "{}",
        if report.ok {
            "Healthy."
        } else {
            "Problems found."
        }
    );
    s
}

#[cfg(test)]
mod doctor_render_tests {
    use super::*;
    use barnhouse_application::workspace::{Check, ValidationReport};

    #[test]
    fn doctor_details_are_printed_on_one_line() {
        let report = ValidationReport {
            root: std::path::PathBuf::from("/w"),
            ok: true,
            checks: vec![Check::new(
                "index.freshness",
                CheckStatus::Warn,
                "cannot read index: /x\ny\x1b[31mz\r\nw",
            )],
            store_health: None,
        };
        let text = render_doctor(&report);
        assert!(text.contains("cannot read index: /x y [31mz w"), "{text}");
        assert!(!text.contains('\x1b'), "{text:?}");
        // header, one check, verdict
        assert_eq!(text.lines().count(), 3, "{text:?}");
    }
}
