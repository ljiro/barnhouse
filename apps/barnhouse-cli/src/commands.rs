use std::fmt::Write as _;
use std::path::PathBuf;

use barnhouse_application::{
    AppError, AppResult, CheckStatus, InitializeWorkspace, LocalWorkspaceService, WorkspaceService,
};
use barnhouse_database::SqliteStoreProvider;
use barnhouse_workspace::WorkspaceLayout;

use crate::cli::{Cli, Command, ConfigCommand, WorkspaceCommand};
use crate::exit::Exit;
use crate::output::Output;

fn service() -> LocalWorkspaceService<SqliteStoreProvider> {
    LocalWorkspaceService::new(SqliteStoreProvider)
}

fn current_dir() -> AppResult<PathBuf> {
    std::env::current_dir()
        .map_err(|e| AppError::InvalidInput(format!("cannot read current directory: {e}")))
}

/// Locate the workspace: explicit `--workspace` (must be initialized), or
/// discovery upward from the current directory.
fn locate(cli: &Cli) -> AppResult<WorkspaceLayout> {
    match &cli.global.workspace {
        Some(path) => Ok(WorkspaceLayout::open_existing(path)?),
        None => Ok(WorkspaceLayout::discover(&current_dir()?)?),
    }
}

pub fn run(cli: &Cli, out: &Output) -> AppResult<Exit> {
    match &cli.command {
        Command::Init(args) => {
            let root = match (&args.path, &cli.global.workspace) {
                (Some(p), _) | (None, Some(p)) => p.clone(),
                (None, None) => current_dir()?,
            };
            let result = service().initialize(InitializeWorkspace {
                root,
                id: args.id.clone(),
                name: args.name.clone(),
            })?;
            out.success(&result, || {
                let mut s = String::new();
                let verb = if result.resumed {
                    "Completed initialization of"
                } else {
                    "Initialized"
                };
                let _ = writeln!(
                    s,
                    "{verb} workspace `{}` ({}) at {}",
                    result.workspace.id,
                    result.workspace.name,
                    result.workspace.root_path.display()
                );
                let _ = writeln!(s, "  config:   {}", result.config_path.display());
                let _ = writeln!(s, "  database: {}", result.database_path.display());
                for w in &result.warnings {
                    let _ = writeln!(s, "warning: {w}");
                }
                let _ = writeln!(
                    s,
                    "Next: register repositories (available in a later release)."
                );
                s
            });
            Ok(Exit::Success)
        }

        Command::Workspace(WorkspaceCommand::Status) => {
            let layout = locate(cli)?;
            let ov = service().overview(&layout)?;
            out.success(&ov, || {
                let mut s = String::new();
                let _ = writeln!(s, "Workspace  {} ({})", ov.workspace.id, ov.workspace.name);
                let _ = writeln!(s, "Root       {}", ov.workspace.root_path.display());
                let _ = writeln!(s, "Config     {}", ov.config_path.display());
                let _ = writeln!(s, "Database   {}", ov.database_path.display());
                let _ = writeln!(
                    s,
                    "Schema     v{} (latest v{})",
                    ov.schema.current_version, ov.schema.latest_version
                );
                let _ = writeln!(s, "Repos      {} configured", ov.configured_repositories);
                let _ = writeln!(s, "Events     {}", ov.event_count);
                let _ = writeln!(s, "Created    {}", ov.workspace.created_at);
                for w in &ov.warnings {
                    let _ = writeln!(s, "warning: {w}");
                }
                s
            });
            Ok(Exit::Success)
        }

        Command::Config(ConfigCommand::Show) => {
            let layout = locate(cli)?;
            let cfg = service().config(&layout)?;
            if out.is_json() {
                out.success(&cfg, String::new);
            } else {
                out.raw(&barnhouse_config::to_toml_string(&cfg)?);
            }
            Ok(Exit::Success)
        }

        Command::Config(ConfigCommand::Schema) => {
            let schema = barnhouse_config::json_schema();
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

        Command::Doctor => {
            let layout = locate(cli)?;
            let report = service().validate(&layout);
            out.success(&report, || {
                let mut s = String::new();
                let _ = writeln!(s, "Barnhouse doctor: {}", report.root.display());
                for c in &report.checks {
                    let tag = match c.status {
                        CheckStatus::Pass => "ok  ",
                        CheckStatus::Warn => "warn",
                        CheckStatus::Fail => "FAIL",
                    };
                    let _ = writeln!(s, "  [{tag}] {:<22} {}", c.id, c.detail);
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
            });
            Ok(if report.ok {
                Exit::Success
            } else {
                Exit::Unhealthy
            })
        }
    }
}
