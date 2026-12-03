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

use std::process::ExitCode;

use clap::Parser;

use crate::cli::Cli;
use crate::output::Output;

fn main() -> ExitCode {
    let cli = Cli::parse();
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
