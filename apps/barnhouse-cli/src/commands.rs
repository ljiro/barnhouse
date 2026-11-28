use std::fmt::Write as _;
use std::path::PathBuf;

use barnhouse_application::{
    AppError, AppResult, CheckStatus, InitializeWorkspace, LocalRepositoryService,
    LocalWorkspaceService, RegisterRepository, RepositoryService, RepositoryView, WorkspaceService,
    doctor,
};
use barnhouse_database::SqliteStoreProvider;
use barnhouse_repositories::GitCli;
use barnhouse_workspace::WorkspaceLayout;

use crate::cli::{Cli, Command, ConfigCommand, RepoCommand, WorkspaceCommand};
use crate::exit::Exit;
use crate::output::Output;

fn service() -> LocalWorkspaceService<SqliteStoreProvider> {
    LocalWorkspaceService::new(SqliteStoreProvider)
}

fn repositories() -> LocalRepositoryService<SqliteStoreProvider, GitCli> {
    LocalRepositoryService::new(SqliteStoreProvider, GitCli::new())
}

fn short(commit: Option<&str>) -> &str {
    commit.map_or("-", |c| &c[..c.len().min(12)])
}

fn describe(v: &RepositoryView) -> String {
    let mut s = String::new();
    let _ = writeln!(s, "Repository  {} ({})", v.id, v.status);
    let _ = writeln!(s, "Path        {}", v.path.display());
    if v.config_path != v.path.display().to_string() {
        let _ = writeln!(s, "Configured  {}", v.config_path);
    }
    if let Some(role) = &v.role {
        let _ = writeln!(s, "Role        {role}");
    }
    if !v.languages.is_empty() {
        let _ = writeln!(s, "Languages   {}", v.languages.join(", "));
    }
    if let Some(g) = &v.git {
        let branch = match (&g.branch, g.detached) {
            (Some(b), _) => b.clone(),
            (None, true) => "(detached)".into(),
            (None, false) => "-".into(),
        };
        let _ = writeln!(s, "Branch      {branch}");
        let _ = writeln!(s, "Head        {}", short(g.head_commit.as_deref()));
        if let Some(up) = &g.upstream {
            let _ = writeln!(
                s,
                "Upstream    {up} (ahead {}, behind {})",
                g.ahead.unwrap_or(0),
                g.behind.unwrap_or(0)
            );
        }
        if let Some(d) = &g.default_branch {
            let _ = writeln!(s, "Default     {d}");
        }
        for r in &g.remotes {
            let _ = writeln!(s, "Remote      {} {}", r.name, r.url);
        }
        let c = g.changes;
        if c.is_clean() {
            let _ = writeln!(s, "Changes     clean");
        } else {
            let _ = writeln!(
                s,
                "Changes     {} staged, {} unstaged, {} untracked, {} conflicted",
                c.staged, c.unstaged, c.untracked, c.conflicted
            );
        }
    }
    let _ = writeln!(s, "Indexed     {}", short(v.indexed_commit.as_deref()));
    if let Some(p) = &v.problem {
        let _ = writeln!(s, "Problem     {p}");
    }
    s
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
                let _ = writeln!(s, "Next: barnhouse repo add <path>");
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

        Command::Repo(RepoCommand::Add(args)) => {
            let layout = locate(cli)?;
            let result = repositories().register(
                &layout,
                RegisterRepository {
                    path: args.path.clone(),
                    id: args.id.clone(),
                    role: args.role.clone(),
                    languages: args.languages.clone(),
                },
            )?;
            out.success(&result, || {
                let mut s = String::new();
                for w in &result.warnings {
                    let _ = writeln!(s, "warning: {w}");
                }
                let _ = writeln!(s, "Registered `{}`", result.repository.id);
                s.push_str(&describe(&result.repository));
                s
            });
            Ok(Exit::Success)
        }

        Command::Repo(RepoCommand::List) => {
            let layout = locate(cli)?;
            let repos = repositories().list(&layout)?;
            out.success(&repos, || {
                if repos.is_empty() {
                    return "No repositories registered. Add one with `barnhouse repo add <path>`."
                        .into();
                }
                let mut s = String::new();
                let _ = writeln!(
                    s,
                    "{:<20} {:<12} {:<20} {:<12} {:<8} PATH",
                    "ID", "STATUS", "BRANCH", "HEAD", "CHANGES"
                );
                for v in &repos {
                    let (branch, head, changes) = match &v.git {
                        Some(g) => (
                            g.branch.clone().unwrap_or_else(|| "(detached)".into()),
                            short(g.head_commit.as_deref()).to_owned(),
                            if g.changes.is_clean() {
                                "clean".to_owned()
                            } else {
                                "dirty".to_owned()
                            },
                        ),
                        None => ("-".into(), "-".into(), "-".into()),
                    };
                    let _ = writeln!(
                        s,
                        "{:<20} {:<12} {:<20} {:<12} {:<8} {}",
                        v.id,
                        v.status.as_str(),
                        branch,
                        head,
                        changes,
                        v.path.display()
                    );
                    if let Some(p) = &v.problem {
                        let _ = writeln!(s, "  ! {p}");
                    }
                }
                s
            });
            Ok(Exit::Success)
        }

        Command::Repo(RepoCommand::Status { repo }) => {
            let layout = locate(cli)?;
            let view = repositories().status(&layout, repo)?;
            out.success(&view, || describe(&view));
            Ok(Exit::Success)
        }

        Command::Repo(RepoCommand::Remove { repo }) => {
            let layout = locate(cli)?;
            let view = repositories().unregister(&layout, repo)?;
            out.success(&view, || {
                format!(
                    "Unregistered `{}`. Files at {} were not modified.",
                    view.id,
                    view.path.display()
                )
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
            let report = doctor(&service(), &repositories(), &layout);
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
