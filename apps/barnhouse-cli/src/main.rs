//! `barnhouse` CLI entry point. This adapter parses arguments, calls
//! application services and renders results; it contains no business logic.

mod agent_commands;
mod check_commands;
mod cli;
mod commands;
mod context_commands;
mod exit;
mod memory_commands;
mod output;
mod setup_commands;

use std::process::ExitCode;

use clap::Parser;

use crate::cli::Cli;
use crate::output::Output;

fn main() -> ExitCode {
    // `barnhouse` alone in a terminal: a short guide instead of usage text.
    if std::env::args_os().len() == 1 && std::io::IsTerminal::is_terminal(&std::io::stdout()) {
        print!("{}", first_run_guide());
        return ExitCode::SUCCESS;
    }
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) => {
            // With `--json`, scripts expect the error envelope, not clap's text.
            // `--help` and `--version` are not errors and print as usual.
            let json = std::env::args_os()
                .skip(1)
                .take_while(|a| a != "--")
                .any(|a| a == "--json");
            if e.use_stderr() && json {
                let err = barnhouse_application::AppError::InvalidInput(
                    e.render()
                        .to_string()
                        .trim()
                        .trim_start_matches("error: ")
                        .to_owned(),
                );
                Output::new(true, false).error(&err);
                return exit::for_error(&err).into();
            }
            e.exit()
        }
    };
    let verbosity =
        barnhouse_observability::Verbosity::from_flags(cli.global.quiet, cli.global.verbose);
    let log_format = if cli.global.json {
        barnhouse_observability::LogFormat::Json
    } else {
        barnhouse_observability::LogFormat::Human
    };
    barnhouse_observability::init(verbosity, log_format);

    // stdout carries only protocol messages while serving MCP or a hook.
    let mcp = matches!(
        cli.command,
        cli::Command::Mcp(_)
            | cli::Command::Hooks(cli::HooksCommand::ClaudeCode(cli::ClaudeCodeCommand::Run))
    );
    let out = Output::new(cli.global.json && !mcp, cli.global.quiet);
    match commands::run(&cli, &out) {
        Ok(code) => code.into(),
        Err(err) => {
            out.error(&err);
            exit::for_error(&err).into()
        }
    }
}

/// What to do next, depending on where the user is.
fn first_run_guide() -> String {
    let here = std::env::current_dir().ok();
    let layout = here
        .as_deref()
        .and_then(|d| barnhouse_workspace::WorkspaceLayout::discover(d).ok());
    let mut s =
        String::from("Barnhouse: memory, context and session continuity for coding agents.\n\n");
    match layout {
        None => s.push_str(
            "Get started (in the directory that holds your repositories):\n\
             \n  barnhouse init                      create a workspace here\
             \n  barnhouse repo add <path>           register each repository\
             \n  barnhouse index                     index them\
             \n  barnhouse setup claude-code         connect an agent (shows the change first;\
             \n                                      also cursor, codex, gemini)\
             \n  barnhouse doctor                    check everything\n",
        ),
        Some(l) => {
            let repos = barnhouse_config::load(&l.config_path())
                .map(|c| c.repositories.len())
                .unwrap_or(0);
            s.push_str(&format!(
                "Workspace: {} ({repos} repositories)\n\n",
                l.root().display()
            ));
            if repos == 0 {
                s.push_str("  barnhouse repo add <path>           register a repository\n");
            }
            s.push_str(
                "  barnhouse index status              is the index current?\
                 \n  barnhouse setup claude-code         connect an agent (also cursor, codex, gemini)\
                 \n  barnhouse memory search             approved team knowledge\
                 \n  barnhouse ui                        dashboard\
                 \n  barnhouse doctor                    check everything\n",
            );
        }
    }
    s.push_str("\nAll commands: barnhouse --help\n");
    s
}
