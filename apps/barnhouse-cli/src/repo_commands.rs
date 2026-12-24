//! `barnhouse init`, `workspace` and `repo` commands. Translation and rendering only.

use std::fmt::Write as _;

use barnhouse_application::{
    AppError, AppResult, InitializeWorkspace, LocalWorkspaceService, RegisterRepository,
    RepositoryService, WorkspaceService,
};
use barnhouse_database::SqliteStoreProvider;
use barnhouse_repositories::GitCli;
use barnhouse_shared::text::untrusted_line;
use barnhouse_workspace::WorkspaceLayout;

use crate::cli::{Cli, Command, RepoCommand, WorkspaceCommand};
use crate::commands::{current_dir, services};
use crate::exit::Exit;
use crate::output::Output;
use crate::render::*;

pub(crate) fn run(cli: &Cli, out: &Output, git: &GitCli) -> AppResult<Exit> {
    match &cli.command {
        Command::Init(args) => {
            let root = match (&args.path, &cli.global.workspace) {
                (Some(p), _) | (None, Some(p)) => p.clone(),
                (None, None) => current_dir()?,
            };
            let mut result = LocalWorkspaceService::new(SqliteStoreProvider).initialize(
                InitializeWorkspace {
                    root: root.clone(),
                    id: args.id.clone(),
                    name: args.name.clone(),
                },
            )?;
            // The directory `init` acted on, as the file system names it. Never a
            // value read back from the database: a resumed `init` reuses a database
            // that may name another root, and trust must go to what the user
            // pointed at (ADR 0075).
            let layout = WorkspaceLayout::open_existing(&root)?;
            // The user just created it (new or resumed): trust it. An existing
            // workspace never gets here (`AlreadyInitialized`). A failure is a
            // warning, never a failed `init`.
            if result.resumed {
                result.warnings.push(
                    "this directory already held a Barnhouse database, which was reused as it is; if you did not start `init` here, run `barnhouse workspace untrust`, move .barnhouse/ aside and run `init` again"
                        .to_owned(),
                );
            }
            if let Err(problem) = crate::trust_commands::trust_created(layout.root()) {
                result.warnings.push(format!(
                    "could not record trust: {problem}; run `barnhouse workspace trust`"
                ));
            }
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
                    untrusted_line(&result.workspace.id.to_string()),
                    untrusted_line(&result.workspace.name.to_string()),
                    crate::trust_commands::shown(layout.root())
                );
                let _ = writeln!(
                    s,
                    "  config:   {}",
                    crate::trust_commands::shown(&result.config_path)
                );
                let _ = writeln!(
                    s,
                    "  database: {}",
                    crate::trust_commands::shown(&result.database_path)
                );
                for w in &result.warnings {
                    let _ = writeln!(s, "warning: {}", untrusted_line(w));
                }
                let _ = writeln!(s, "Next: barnhouse repo add <path>");
                s
            });
            Ok(Exit::Success)
        }

        Command::Workspace(WorkspaceCommand::Trust { path, yes }) => {
            crate::trust_commands::trust(cli, path.as_deref(), *yes, out)
        }
        Command::Workspace(WorkspaceCommand::Untrust { path }) => {
            crate::trust_commands::untrust(cli, path.as_deref(), out)
        }
        Command::Workspace(WorkspaceCommand::Trusted) => crate::trust_commands::trusted(out),

        Command::Workspace(WorkspaceCommand::Status) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let ov = svc.workspace.overview(layout)?;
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
            // Accepted (configs may use custom names), but a typo matches no files.
            let names: Vec<String> = args.languages.clone();
            if !cli.global.quiet
                && let Some(note) = barnhouse_application::unknown_languages_note(&names)
            {
                eprintln!("warning: {note}");
            }
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let result = svc.repositories.register(
                layout,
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
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let repos = svc.repositories.list(layout)?;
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
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let view = svc.repositories.status(layout, repo)?;
            out.success(&view, || describe(&view));
            Ok(Exit::Success)
        }

        Command::Repo(RepoCommand::Remove { repo }) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let view = svc.repositories.unregister(layout, repo)?;
            out.success(&view, || {
                format!(
                    "Unregistered `{}`. Files at {} were not modified.",
                    view.id,
                    view.path.display()
                )
            });
            Ok(Exit::Success)
        }

        _ => Err(AppError::Internal(
            "command routed to the wrong module".into(),
        )),
    }
}
