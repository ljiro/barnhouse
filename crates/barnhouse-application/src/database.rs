//! Database maintenance: consistent backups and validated restores.

use std::path::{Path, PathBuf};

use barnhouse_config as config;
use barnhouse_domain::ports::{DatabaseMaintenance, StoreProvider};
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
            .map_err(|e| AppError::store("backup failed", e))?;
        tracing::info!(destination = %destination.display(), size_bytes, "database backed up");
        Ok(BackupReport {
            database,
            destination,
            size_bytes,
        })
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
            AppError::store(format!("{} is not a usable backup", source.display()), e)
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
            .map_err(|e| AppError::store("restore failed", e))?;
        tracing::info!(source = %source.display(), "database restored");
        Ok(RestoreReport {
            database,
            source,
            pre_restore_backup: outcome.pre_restore_backup,
            restored_schema_version: outcome.restored_schema_version,
        })
    }
}
