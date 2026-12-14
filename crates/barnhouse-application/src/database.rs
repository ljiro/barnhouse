//! Database maintenance: consistent backups and validated restores.

use std::path::{Path, PathBuf};

use barnhouse_config as config;
use barnhouse_domain::ports::{
    DatabaseMaintenance, MaintenanceReport, RetentionCutoffs, SizeReport, StoreProvider,
};
use barnhouse_shared::Timestamp;
use barnhouse_workspace::WorkspaceLayout;
use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::repository::resolve_entry_path;

#[derive(Debug, Clone, Serialize)]
pub struct BackupReport {
    pub database: PathBuf,
    pub destination: PathBuf,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RestoreReport {
    pub database: PathBuf,
    pub source: PathBuf,
    /// Copy of the database as it was before the restore.
    pub pre_restore_backup: Option<PathBuf>,
    pub restored_schema_version: u32,
}

pub trait DatabaseService {
    /// Write a consistent copy of the workspace database. Never overwrites.
    fn backup(&self, layout: &WorkspaceLayout, destination: &Path) -> AppResult<BackupReport>;
    /// Replace the workspace database with a validated backup of the same
    /// workspace. The current database is backed up first.
    fn restore(&self, layout: &WorkspaceLayout, source: &Path) -> AppResult<RestoreReport>;
    /// Remove index data nothing refers to, apply `[retention]` and compact
    /// the database. Waits
    /// briefly for edit refreshes; fails if a repository is being indexed.
    fn maintain(&self, layout: &WorkspaceLayout, dry_run: bool) -> AppResult<MaintenanceReport>;
    /// Database size and what maintenance would reclaim (read-only).
    fn size(&self, layout: &WorkspaceLayout) -> AppResult<SizeReport>;
}

#[derive(Debug, Clone)]
pub struct LocalDatabaseService<P> {
    stores: P,
}

impl<P: StoreProvider + DatabaseMaintenance> LocalDatabaseService<P> {
    pub fn new(stores: P) -> Self {
        Self { stores }
    }
}

fn cutoffs(r: config::RetentionConfig, now: Timestamp) -> RetentionCutoffs {
    let before = |days: Option<u32>| days.map(|d| now.minus_days(i64::from(d)));
    RetentionCutoffs {
        packets: before(r.packet_days),
        feedback: before(r.feedback_days),
        events: before(r.event_days),
        file_changes: before(r.file_change_days),
        deliveries: before(r.delivery_days),
        sessions: before(r.session_days),
    }
}

/// Absolute form of a user-supplied path whose file may not exist yet.
fn absolute(path: &Path) -> AppResult<PathBuf> {
    let abs = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()
            .map_err(|e| AppError::InvalidInput(format!("cannot read current directory: {e}")))?
            .join(path)
    };
    let parent = abs.parent().filter(|p| !p.as_os_str().is_empty());
    match (parent, abs.file_name()) {
        (Some(parent), Some(name)) => {
            let parent = std::fs::canonicalize(parent)
                .map_err(|e| AppError::InvalidInput(format!("{}: {e}", parent.display())))?;
            Ok(parent.join(name))
        }
        _ => Err(AppError::InvalidInput(format!(
            "{} is not a file path",
            path.display()
        ))),
    }
}

impl<P: StoreProvider + DatabaseMaintenance> DatabaseService for LocalDatabaseService<P> {
    fn backup(&self, layout: &WorkspaceLayout, destination: &Path) -> AppResult<BackupReport> {
        let cfg = config::load(&layout.config_path())?;
        let database = layout.database_path(&cfg);
        let destination = absolute(destination)?;
        // Barnhouse never writes into registered repositories.
        for entry in &cfg.repositories {
            let repo = resolve_entry_path(layout, entry);
            if destination.starts_with(&repo) {
                return Err(AppError::InvalidInput(format!(
                    "refusing to write a backup inside repository `{}` ({})",
                    entry.id,
                    repo.display()
                )));
            }
        }
        let size_bytes = self
            .stores
            .backup(&database, &destination)
            .map_err(|e| AppError::store_context("backup failed", e))?;
        tracing::info!(destination = %destination.display(), size_bytes, "database backed up");
        Ok(BackupReport {
            database,
            destination,
            size_bytes,
        })
    }

    fn maintain(&self, layout: &WorkspaceLayout, dry_run: bool) -> AppResult<MaintenanceReport> {
        let cfg = config::load(&layout.config_path())?;
        // No index run may add file versions while unreferenced ones go.
        let _index_locks = cfg
            .repositories
            .iter()
            .map(|r| layout.lock_index_waiting(&r.id, barnhouse_workspace::INDEX_LOCK_WAIT))
            .collect::<Result<Vec<_>, _>>()?;
        let report = self
            .stores
            .maintain(
                &layout.database_path(&cfg),
                dry_run,
                &cutoffs(cfg.retention.unwrap_or_default(), Timestamp::now()),
            )
            .map_err(|e| AppError::store_context("maintenance failed", e))?;
        tracing::info!(
            dry_run,
            files = report.unreferenced_file_versions,
            snapshots = report.snapshots,
            "database maintenance"
        );
        Ok(report)
    }

    fn size(&self, layout: &WorkspaceLayout) -> AppResult<SizeReport> {
        let cfg = config::load(&layout.config_path())?;
        self.stores
            .size_report(&layout.database_path(&cfg))
            .map_err(|e| AppError::store_context("cannot measure the database", e))
    }

    fn restore(&self, layout: &WorkspaceLayout, source: &Path) -> AppResult<RestoreReport> {
        let source = absolute(source)?;
        // Exclude concurrent configuration edits and index runs.
        let _config_lock = layout.lock_config()?;
        let cfg = config::load(&layout.config_path())?;
        let _index_locks = cfg
            .repositories
            .iter()
            .map(|r| layout.lock_index(&r.id))
            .collect::<Result<Vec<_>, _>>()?;

        let (_, workspaces) = self.stores.inspect_backup(&source).map_err(|e| {
            AppError::store_context(format!("{} is not a usable backup", source.display()), e)
        })?;
        if !workspaces.iter().any(|w| w.id.as_str() == cfg.workspace.id) {
            let found: Vec<String> = workspaces.iter().map(|w| w.id.to_string()).collect();
            return Err(AppError::InvalidInput(format!(
                "backup belongs to workspace(s) [{}], not `{}`",
                found.join(", "),
                cfg.workspace.id
            )));
        }

        let database = layout.database_path(&cfg);
        let outcome = self
            .stores
            .restore(&source, &database)
            .map_err(|e| AppError::store_context("restore failed", e))?;
        tracing::info!(source = %source.display(), "database restored");
        Ok(RestoreReport {
            database,
            source,
            pre_restore_backup: outcome.pre_restore_backup,
            restored_schema_version: outcome.restored_schema_version,
        })
    }
}
