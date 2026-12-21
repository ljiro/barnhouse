//! `barnhouse config migrate` (ADR 0065): rewrite a version 1 `config.toml`
//! as version 2. Explicit only: nothing calls this on its own. The caller
//! shows [`ConfigMigration::diff`] and asks before [`apply`].
//!
//! The file is edited with `toml_edit` through `barnhouse_config::migrate`
//! (comments and order of the keys that stay are kept), the previous text is
//! copied to `.barnhouse/backups/config/<time>/config.toml`, and the new text
//! replaces the file atomically under the configuration lock.

use std::fs;
use std::path::{Path, PathBuf};

use barnhouse_config as config;
use barnhouse_shared::Timestamp;
use barnhouse_workspace::{WorkspaceError, WorkspaceLayout};
use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::setup::line_diff;

/// What migrating the current file would do.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConfigMigration {
    /// `config.toml`.
    pub path: PathBuf,
    /// Version the file has now.
    pub from_version: u32,
    /// Version after migrating (the same when there is nothing to do).
    pub to_version: u32,
    /// False when the file is already version 2.
    pub needed: bool,
    /// Keys that will be deleted (dotted paths).
    pub removed: Vec<String>,
    /// Line diff of the change (empty when nothing is needed).
    pub diff: String,
    #[serde(skip)]
    before: String,
    #[serde(skip)]
    after: String,
}

/// Compute the migration without touching anything. Fails when the file does
/// not load as it is.
pub fn plan(layout: &WorkspaceLayout) -> AppResult<ConfigMigration> {
    let path = layout.config_path();
    let before = layout.read_config_text()?;
    Ok(match config::migrate::to_v2(&before, &path)? {
        None => ConfigMigration {
            path,
            from_version: config::CURRENT_VERSION,
            to_version: config::CURRENT_VERSION,
            needed: false,
            removed: Vec::new(),
            diff: String::new(),
            after: before.clone(),
            before,
        },
        Some(m) => {
            // The migrated file gets the editor directive (unless it has one).
            let after = config::with_schema_directive(&m.text);
            ConfigMigration {
                path,
                from_version: 1,
                to_version: config::CURRENT_VERSION,
                needed: true,
                removed: m.removed,
                diff: line_diff(&before, &after),
                after,
                before,
            }
        }
    })
}

/// A written migration.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AppliedConfigMigration {
    pub path: PathBuf,
    pub backup: PathBuf,
}

/// Write a confirmed plan. The file must still hold what the plan read;
/// otherwise nothing is written.
pub fn apply(
    layout: &WorkspaceLayout,
    plan: &ConfigMigration,
) -> AppResult<AppliedConfigMigration> {
    if !plan.needed {
        return Err(AppError::InvalidInput(
            "the configuration is already version 2; nothing to migrate".into(),
        ));
    }
    let lock = layout.lock_config()?;
    // The text may have changed since the plan (hooks do not edit it, but
    // `repo add` does): recompute from what is there and insist on equality.
    if layout.read_config_text()? != plan.before {
        return Err(AppError::InvalidInput(format!(
            "{} changed since the plan was made; run `barnhouse config migrate` again",
            plan.path.display()
        )));
    }
    let stamp = Timestamp::now().to_rfc3339().replace([':', '.'], "-");
    let dir = layout.state_dir().join("backups/config").join(stamp);
    fs::create_dir_all(&dir).map_err(|e| io_error(&dir, e))?;
    let backup = dir.join("config.toml");
    fs::write(&backup, &plan.before).map_err(|e| io_error(&backup, e))?;
    fs::write(
        dir.join("ORIGINAL_PATH"),
        format!("{}\n", plan.path.display()),
    )
    .map_err(|e| io_error(&dir, e))?;
    // The schema copy the directive points at, before the commit point: a
    // failure here leaves the configuration untouched.
    let schema = config::schema_file_text(plan.to_version)
        .ok_or_else(|| AppError::Internal("no schema for the migrated version".into()))?;
    layout.write_schema_file(&schema)?;
    // Commit point. `replace_config` checks the contents once more.
    layout.replace_config(&lock, &plan.before, &plan.after)?;
    Ok(AppliedConfigMigration {
        path: plan.path.clone(),
        backup,
    })
}

fn io_error(path: &Path, source: std::io::Error) -> AppError {
    AppError::Workspace(WorkspaceError::io(path, source))
}
