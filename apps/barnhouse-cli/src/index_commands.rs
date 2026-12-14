//! `barnhouse watch` and `barnhouse index ...`. Translation and rendering only.

use std::io::IsTerminal;

use barnhouse_application::{AppError, AppResult, IndexRequest, IndexService};
use barnhouse_repositories::GitCli;

use crate::cli::{Cli, Command, IndexCommand};
use crate::commands::{cancel_on_ctrl_c, services};
use crate::exit::Exit;
use crate::output::Output;
use crate::render::*;

pub(crate) fn run(cli: &Cli, out: &Output, git: &GitCli) -> AppResult<Exit> {
    match &cli.command {
        Command::Watch { repos, interval_ms } => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let cancel = cancel_on_ctrl_c();
            let interval = std::time::Duration::from_millis((*interval_ms).max(200));
            if !cli.global.quiet && !cli.global.json {
                eprintln!(
                    "watching {} (every {}ms; Ctrl-C to stop)",
                    if repos.is_empty() {
                        "all repositories".to_owned()
                    } else {
                        repos.join(", ")
                    },
                    interval.as_millis()
                );
            }
            let mut last_problem: Option<String> = None;
            while !cancel.is_cancelled() {
                let results =
                    svc.index
                        .sync(layout, repos, std::time::Duration::from_secs(30), &cancel)?;
                for r in &results {
                    use barnhouse_application::SyncOutcome as O;
                    let line = match r.outcome {
                        O::Current => None,
                        O::Refreshed | O::FullIndex => Some(format!(
                            "{} {}: {} changed file(s) re-indexed in {}ms",
                            barnhouse_shared::Timestamp::now().to_rfc3339(),
                            r.repository_id,
                            r.changed,
                            r.duration_ms
                        )),
                        _ => {
                            let problem = format!(
                                "{}: {}",
                                r.repository_id,
                                r.message.as_deref().unwrap_or("not refreshed")
                            );
                            // Report a persisting problem once.
                            (last_problem.as_deref() != Some(problem.as_str())).then(|| {
                                last_problem = Some(problem.clone());
                                problem
                            })
                        }
                    };
                    if let Some(line) = line {
                        if cli.global.json {
                            out.raw(&format!(
                                "{}\n",
                                serde_json::to_string(r)
                                    .map_err(|e| AppError::Internal(e.to_string()))?
                            ));
                        } else if !cli.global.quiet {
                            println!("{line}");
                        }
                    }
                }
                let wake = std::time::Instant::now() + interval;
                while !cancel.is_cancelled() && std::time::Instant::now() < wake {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
            Ok(Exit::Success)
        }

        Command::Index(args) => match &args.command {
            Some(IndexCommand::Status { repos }) => {
                let svc = services(cli, git)?;
                let layout = &svc.layout;
                let statuses = svc.index.status(layout, repos)?;
                out.success(&statuses, || index_status_text(&statuses));
                Ok(Exit::Success)
            }
            Some(IndexCommand::Refresh {
                paths,
                repos,
                budget_ms,
            }) => {
                let svc = services(cli, git)?;
                let layout = &svc.layout;
                let cwd = std::env::current_dir()
                    .map_err(|e| AppError::Internal(format!("no current directory: {e}")))?;
                // Plain relative paths are relative to the current directory.
                let paths = paths
                    .iter()
                    .map(|p| {
                        let path = std::path::Path::new(p);
                        if path.is_absolute() || p.contains(':') {
                            p.clone()
                        } else {
                            cwd.join(path).display().to_string()
                        }
                    })
                    .collect();
                let report = svc.index.refresh(
                    layout,
                    &barnhouse_application::RefreshRequest {
                        paths,
                        repositories: repos.clone(),
                        budget: budget_ms.map(std::time::Duration::from_millis),
                    },
                    &cancel_on_ctrl_c(),
                )?;
                out.success(&report, || refresh_report_text(&report));
                Ok(
                    if report
                        .repositories
                        .iter()
                        .any(|r| r.outcome == barnhouse_application::RefreshOutcome::Failed)
                    {
                        Exit::IndexIncomplete
                    } else {
                        Exit::Success
                    },
                )
            }
            None => {
                let svc = services(cli, git)?;
                let layout = &svc.layout;
                let cancel = cancel_on_ctrl_c();
                let show_progress =
                    !cli.global.quiet && !cli.global.json && std::io::stderr().is_terminal();
                let progress = |repo: &str, p: barnhouse_application::IndexProgress| {
                    if show_progress {
                        eprint!(
                            "\r\x1b[2K  indexing {repo}: {} files ({} parsed, {} reused)",
                            p.seen, p.parsed, p.reused
                        );
                    }
                };
                let report = svc.index.index(
                    layout,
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

        _ => Err(AppError::Internal(
            "command routed to the wrong module".into(),
        )),
    }
}
