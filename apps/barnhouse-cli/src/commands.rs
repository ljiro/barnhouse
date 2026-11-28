use std::fmt::Write as _;
use std::io::IsTerminal;
use std::path::PathBuf;

use barnhouse_application::{
    AppError, AppResult, CheckStatus, DatabaseService, IndexOutcome, IndexRequest, IndexService,
    InitializeWorkspace, LocalDatabaseService, LocalIndexService, LocalRepositoryService,
    LocalWorkspaceService, RegisterRepository, RepositoryService, RepositoryView, WorkspaceService,
    doctor,
};
use barnhouse_database::SqliteStoreProvider;
use barnhouse_repositories::GitCli;
use barnhouse_shared::CancelToken;
use barnhouse_workspace::WorkspaceLayout;

use crate::cli::{
    Cli, Command, ConfigCommand, DbCommand, IndexCommand, RepoCommand, WorkspaceCommand,
};
use crate::exit::Exit;
use crate::output::Output;

fn service() -> LocalWorkspaceService<SqliteStoreProvider> {
    LocalWorkspaceService::new(SqliteStoreProvider)
}

fn repositories() -> LocalRepositoryService<SqliteStoreProvider, GitCli> {
    LocalRepositoryService::new(SqliteStoreProvider, GitCli::new())
}

fn indexer() -> LocalIndexService<SqliteStoreProvider, GitCli> {
    LocalIndexService::new(SqliteStoreProvider, GitCli::new())
}

/// Install a Ctrl-C handler: the first press requests cancellation (jobs stop
/// at a consistent point); a second press exits immediately.
fn cancel_on_ctrl_c() -> CancelToken {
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

fn index_status_text(statuses: &[barnhouse_application::RepositoryIndexStatus]) -> String {
    let mut s = String::new();
    for st in statuses {
        let f = &st.freshness;
        let state = serde_json::to_value(f.state)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        match &st.current {
            Some(c) => {
                let _ = writeln!(
                    s,
                    "{:<20} {:<13} {}@{}  {} files  {} symbols  indexed {}",
                    st.repository_id,
                    state,
                    c.branch.as_deref().unwrap_or("(detached)"),
                    short(c.commit_sha.as_deref()),
                    c.file_count,
                    c.symbol_count,
                    c.completed_at.map(|t| t.to_string()).unwrap_or_default()
                );
                for cov in &st.coverage {
                    let errors = if cov.with_errors > 0 {
                        format!(", {} with errors", cov.with_errors)
                    } else {
                        String::new()
                    };
                    let _ = writeln!(
                        s,
                        "    {:<12} {:>6} files {:>6} parsed{errors} {:>7} symbols",
                        cov.language.as_str(),
                        cov.files,
                        cov.parsed,
                        cov.symbols
                    );
                }
            }
            None => {
                let _ = writeln!(s, "{:<20} {:<13} -", st.repository_id, state);
            }
        }
        if f.state != barnhouse_application::FreshnessState::Fresh {
            let _ = writeln!(s, "    {}", f.detail);
        }
        if let Some(l) = &st.latest_run {
            let _ = writeln!(
                s,
                "    last run {} at {}{}",
                l.status,
                l.started_at,
                l.error
                    .as_deref()
                    .map(|e| format!(": {e}"))
                    .unwrap_or_default()
            );
        }
    }
    if statuses.is_empty() {
        s.push_str("No repositories registered.\n");
    }
    s
}

fn index_report_text(report: &barnhouse_application::IndexReport) -> String {
    let mut s = String::new();
    for r in &report.results {
        let outcome = match r.outcome {
            IndexOutcome::Completed => "completed",
            IndexOutcome::Cancelled => "cancelled",
            IndexOutcome::Skipped => "skipped",
            IndexOutcome::Failed => "FAILED",
        };
        let secs = r.duration_ms as f64 / 1000.0;
        match &r.snapshot {
            Some(snap) => {
                let c = r.counters;
                let _ = writeln!(
                    s,
                    "{:<20} {:<10} {} files, {} symbols ({} parsed, {} reused, {} deleted, {} metadata-only) in {secs:.1}s",
                    r.repository_id,
                    outcome,
                    snap.file_count,
                    snap.symbol_count,
                    c.parsed,
                    c.reused,
                    c.deleted,
                    c.skipped
                );
            }
            None => {
                let _ = writeln!(s, "{:<20} {:<10}", r.repository_id, outcome);
            }
        }
        if let Some(m) = &r.message {
            let _ = writeln!(s, "    {m}");
        }
    }
    if report.results.is_empty() {
        s.push_str("No repositories registered. Add one with `barnhouse repo add <path>`.\n");
    }
    s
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

        Command::Index(args) => match &args.command {
            Some(IndexCommand::Status { repos }) => {
                let layout = locate(cli)?;
                let statuses = indexer().status(&layout, repos)?;
                out.success(&statuses, || index_status_text(&statuses));
                Ok(Exit::Success)
            }
            None => {
                let layout = locate(cli)?;
                let cancel = cancel_on_ctrl_c();
                let show_progress =
                    !cli.global.quiet && !cli.global.json && std::io::stderr().is_terminal();
                let progress = |repo: &str, p: barnhouse_indexer::IndexProgress| {
                    if show_progress {
                        eprint!(
                            "\r\x1b[2K  indexing {repo}: {} files ({} parsed, {} reused)",
                            p.seen, p.parsed, p.reused
                        );
                    }
                };
                let report = indexer().index(
                    &layout,
                    &IndexRequest {
                        repositories: args.repos.clone(),
                        full_rebuild: args.full,
                    },
                    &cancel,
                    &progress,
                )?;
                if show_progress {
                    eprint!("\r\x1b[2K");
                }
                out.success(&report, || index_report_text(&report));
                Ok(if report.cancelled {
                    Exit::Cancelled
                } else if report.any_failed() {
                    Exit::IndexIncomplete
                } else {
                    Exit::Success
                })
            }
        },

        Command::Db(DbCommand::Backup { destination }) => {
            let layout = locate(cli)?;
            let report =
                LocalDatabaseService::new(SqliteStoreProvider).backup(&layout, destination)?;
            out.success(&report, || {
                format!(
                    "Backed up {} to {} ({} bytes)",
                    report.database.display(),
                    report.destination.display(),
                    report.size_bytes
                )
            });
            Ok(Exit::Success)
        }

        Command::Db(DbCommand::Restore { source, yes }) => {
            if !yes {
                return Err(AppError::InvalidInput(
                    "restore replaces the current workspace database (a backup of it is kept); \
                     rerun with --yes to confirm"
                        .into(),
                ));
            }
            let layout = locate(cli)?;
            let report = LocalDatabaseService::new(SqliteStoreProvider).restore(&layout, source)?;
            out.success(&report, || {
                let mut s = format!(
                    "Restored {} from {} (schema v{})",
                    report.database.display(),
                    report.source.display(),
                    report.restored_schema_version
                );
                if let Some(pre) = &report.pre_restore_backup {
                    s.push_str(&format!("\nPrevious database saved to {}", pre.display()));
                }
                s
            });
            Ok(Exit::Success)
        }

        Command::Config(ConfigCommand::Show) => {
            let layout = locate(cli)?;
            let cfg = service().config(&layout)?;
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
