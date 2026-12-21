//! `barnhouse db ...`. Translation and rendering only.

use barnhouse_application::backups::{self, PruneReport};
use barnhouse_application::{
    AppError, AppResult, DatabaseService, IndexService, LocalDatabaseService,
};
use barnhouse_database::SqliteStoreProvider;
use barnhouse_domain::ports::MaintenanceReport;
use barnhouse_repositories::GitCli;
use barnhouse_shared::text::one_line;
use serde::Serialize;

use crate::cli::{Cli, Command, DbCommand};
use crate::commands::{cancel_on_ctrl_c, services};
use crate::exit::Exit;
use crate::output::Output;

/// `db maintain --json`: the maintenance report, unchanged, plus `backups`
/// when `--prune-backups` was given.
#[derive(Serialize)]
struct MaintainOutput<'a> {
    #[serde(flatten)]
    maintenance: &'a MaintenanceReport,
    #[serde(skip_serializing_if = "Option::is_none")]
    backups: Option<&'a PruneReport>,
}

pub(crate) fn run(cli: &Cli, out: &Output, git: &GitCli) -> AppResult<Exit> {
    match &cli.command {
        Command::Db(DbCommand::Maintain {
            dry_run,
            prune_backups,
        }) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let maintained =
                LocalDatabaseService::new(SqliteStoreProvider).maintain(layout, *dry_run);
            // Edit refreshes that found an index lock held by maintenance
            // (even one that then failed) left their paths for it.
            if let Err(e) = svc.index.refresh(
                layout,
                &barnhouse_application::RefreshRequest::default(),
                &cancel_on_ctrl_c(),
            ) {
                tracing::warn!(error = %e, "refresh after maintenance failed");
            }
            let r = maintained?;
            let pruned = prune_backups
                .map(|keep| backups::prune(layout, keep, *dry_run))
                .transpose()?;
            let report = MaintainOutput {
                maintenance: &r,
                backups: pruned.as_ref(),
            };
            out.success(&report, || {
                let mb = |b: u64| format!("{:.1} MB", b as f64 / 1_000_000.0);
                let verb = if r.dry_run { "Would remove" } else { "Removed" };
                let mut s = format!(
                    "{verb} {} unreferenced file versions ({} symbols), {} snapshots; released the index of {} snapshots of removed repositories.\n",
                    r.unreferenced_file_versions, r.symbols, r.snapshots, r.released_snapshots
                );
                if r.expired_sessions > 0 {
                    let verb = if r.dry_run { "Would end" } else { "Ended" };
                    s.push_str(&format!("{verb} {} idle sessions.\n", r.expired_sessions));
                }
                let k = r.retention;
                if k != Default::default() {
                    s.push_str(&format!(
                        "{verb} by retention: {} context packets, {} feedback entries, {} events, {} file changes, {} delivery records, {} sessions.\n",
                        k.packets, k.feedback, k.events, k.file_changes, k.deliveries, k.sessions
                    ));
                }
                if !r.dry_run {
                    s.push_str(&format!(
                        "Database: {} → {}\n",
                        mb(r.bytes_before),
                        mb(r.bytes_after)
                    ));
                }
                if let Some(p) = &pruned {
                    let verb = if p.dry_run { "Would delete" } else { "Deleted" };
                    s.push_str(&format!(
                        "{verb} {} automatic backups ({}), keeping the newest {} of each kind ({} kept).\n",
                        p.deleted.len(),
                        mb(p.bytes_freed),
                        p.keep,
                        p.kept
                    ));
                    for path in &p.deleted {
                        s.push_str(&format!("  {}\n", one_line(&path.display().to_string())));
                    }
                    for (path, why) in &p.failed {
                        s.push_str(&format!(
                            "  FAILED {}: {}\n",
                            one_line(&path.display().to_string()),
                            one_line(why)
                        ));
                    }
                }
                s
            });
            // Everything is printed first; a failed deletion is the exit code.
            Ok(if pruned.as_ref().is_some_and(|p| !p.failed.is_empty()) {
                Exit::Io
            } else {
                Exit::Success
            })
        }
        Command::Db(DbCommand::Backup { destination }) => {
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let report =
                LocalDatabaseService::new(SqliteStoreProvider).backup(layout, destination)?;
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
            let svc = services(cli, git)?;
            let layout = &svc.layout;
            let report = LocalDatabaseService::new(SqliteStoreProvider).restore(layout, source)?;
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

        _ => Err(AppError::Internal(
            "command routed to the wrong module".into(),
        )),
    }
}
