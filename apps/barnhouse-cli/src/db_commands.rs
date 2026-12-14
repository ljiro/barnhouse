//! `barnhouse db ...`. Translation and rendering only.

use barnhouse_application::{
    AppError, AppResult, DatabaseService, IndexService, LocalDatabaseService,
};
use barnhouse_database::SqliteStoreProvider;
use barnhouse_repositories::GitCli;

use crate::cli::{Cli, Command, DbCommand};
use crate::commands::{cancel_on_ctrl_c, services};
use crate::exit::Exit;
use crate::output::Output;

pub(crate) fn run(cli: &Cli, out: &Output, git: &GitCli) -> AppResult<Exit> {
    match &cli.command {
        Command::Db(DbCommand::Maintain { dry_run }) => {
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
            out.success(&r, || {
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
                s
            });
            Ok(Exit::Success)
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
