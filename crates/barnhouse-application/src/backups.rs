//! Barnhouse's automatic backups: list, size and prune them.
//!
//! Four kinds, each written by one place:
//!
//! - pre-migration: `<database dir>/backups/pre-migration-v<from>-to-v<to>-<stamp>.db`
//! - pre-restore: `<database dir>/backups/pre-restore-<stamp>.db`
//! - setup: `.barnhouse/backups/setup/<stamp>/` (a directory per run)
//! - config: `.barnhouse/backups/config/<stamp>/` (a directory per run)
//!
//! Anything else (`db backup <dest>` files, even inside those directories)
//! does not match these patterns and is never listed or deleted. Symbolic
//! links are skipped, never followed.

use std::fs;
use std::path::{Path, PathBuf};

use barnhouse_config as config;
use barnhouse_workspace::{WorkspaceError, WorkspaceLayout};
use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::workspace::{Check, CheckStatus};

/// Directory next to the database file holding its backups (the same name as
/// `barnhouse_database::BACKUP_DIR`, which this crate does not depend on; a
/// test compares them).
const BACKUP_DIR: &str = "backups";

/// Backups kept per kind by `--prune-backups` without a value.
pub const DEFAULT_KEEP: usize = 2;

/// Total backup size above which `backups.size` warns (1 GiB).
pub const WARN_TOTAL_BYTES: u64 = 1 << 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum BackupKind {
    PreMigration,
    PreRestore,
    Setup,
    Config,
}

impl BackupKind {
    pub const ALL: [BackupKind; 4] = [
        BackupKind::PreMigration,
        BackupKind::PreRestore,
        BackupKind::Setup,
        BackupKind::Config,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BackupKind::PreMigration => "pre-migration",
            BackupKind::PreRestore => "pre-restore",
            BackupKind::Setup => "setup",
            BackupKind::Config => "config",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupEntry {
    pub kind: BackupKind,
    pub path: PathBuf,
    pub bytes: u64,
    /// The timestamp in the name; orders backups of one kind.
    #[serde(skip)]
    pub stamp: String,
}

/// What `--prune-backups` removed (or would remove).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct PruneReport {
    pub dry_run: bool,
    /// Newest backups kept per kind.
    pub keep: usize,
    pub kept: usize,
    pub deleted: Vec<PathBuf>,
    pub bytes_freed: u64,
}

fn stamp_ok(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Kind and stamp of a database backup file name, if it is one of ours.
fn parse_db_backup(name: &str) -> Option<(BackupKind, String)> {
    let stem = name.strip_suffix(".db")?;
    if let Some(stamp) = stem.strip_prefix("pre-restore-") {
        return stamp_ok(stamp).then(|| (BackupKind::PreRestore, stamp.to_owned()));
    }
    let rest = stem.strip_prefix("pre-migration-v")?;
    let (from, rest) = rest.split_once("-to-v")?;
    let (to, stamp) = rest.split_once('-')?;
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    (digits(from) && digits(to) && stamp_ok(stamp))
        .then(|| (BackupKind::PreMigration, stamp.to_owned()))
}

/// Size of a real file or, for a directory, of the real files below it.
/// Symbolic links count as nothing.
fn tree_bytes(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| tree_bytes(&e.path()))
        .sum()
}

fn scan_database_backups(database: &Path, out: &mut Vec<BackupEntry>) {
    let dir = database
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(BACKUP_DIR);
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if let Some((kind, stamp)) = parse_db_backup(&name) {
            out.push(BackupEntry {
                kind,
                path: entry.path(),
                bytes: meta.len(),
                stamp,
            });
        }
    }
}

fn scan_run_directories(dir: &Path, kind: BackupKind, out: &mut Vec<BackupEntry>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if !meta.is_dir() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if stamp_ok(&name.replace(['.', ':'], "-")) {
            out.push(BackupEntry {
                kind,
                path: entry.path(),
                bytes: tree_bytes(&entry.path()),
                stamp: name,
            });
        }
    }
}

/// Every automatic backup, oldest first within each kind.
pub fn inventory(layout: &WorkspaceLayout, database: &Path) -> Vec<BackupEntry> {
    let mut out = Vec::new();
    scan_database_backups(database, &mut out);
    let base = layout.state_dir().join("backups");
    scan_run_directories(&base.join("setup"), BackupKind::Setup, &mut out);
    scan_run_directories(&base.join("config"), BackupKind::Config, &mut out);
    out.sort_by(|a, b| (a.kind, &a.stamp, &a.path).cmp(&(b.kind, &b.stamp, &b.path)));
    out
}

fn mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.0)
}

/// `doctor`'s `backups.size`. `database_bytes` is the database's size.
pub fn backups_check(layout: &WorkspaceLayout, database_bytes: u64) -> Option<Check> {
    let cfg = config::load(&layout.config_path()).ok()?;
    let entries = inventory(layout, &layout.database_path(&cfg));
    Some(summarize(&entries, database_bytes))
}

pub(crate) fn summarize(entries: &[BackupEntry], database_bytes: u64) -> Check {
    let total: u64 = entries.iter().map(|e| e.bytes).sum();
    if entries.is_empty() {
        return Check::new("backups.size", CheckStatus::Pass, "no automatic backups");
    }
    let per_kind: Vec<String> = BackupKind::ALL
        .iter()
        .filter_map(|k| {
            let of_kind: Vec<&BackupEntry> = entries.iter().filter(|e| e.kind == *k).collect();
            (!of_kind.is_empty()).then(|| {
                format!(
                    "{} {} ({})",
                    of_kind.len(),
                    k.label(),
                    mb(of_kind.iter().map(|e| e.bytes).sum())
                )
            })
        })
        .collect();
    let heavy = total > database_bytes || total > WARN_TOTAL_BYTES;
    let mut detail = format!("{}: {} in total", per_kind.join(", "), mb(total));
    if heavy {
        detail.push_str(
            "; run `barnhouse db maintain --prune-backups` to keep the newest two of each kind",
        );
    }
    Check::new(
        "backups.size",
        if heavy {
            CheckStatus::Warn
        } else {
            CheckStatus::Pass
        },
        detail,
    )
}

/// Delete automatic backups beyond the newest `keep` of each kind (at least
/// one is always kept). With `dry_run`, only list them.
pub fn prune(layout: &WorkspaceLayout, keep: usize, dry_run: bool) -> AppResult<PruneReport> {
    let cfg = config::load(&layout.config_path())?;
    let entries = inventory(layout, &layout.database_path(&cfg));
    let keep = keep.max(1);
    let mut report = PruneReport {
        dry_run,
        keep,
        ..PruneReport::default()
    };
    for kind in BackupKind::ALL {
        let of_kind: Vec<&BackupEntry> = entries.iter().filter(|e| e.kind == kind).collect();
        let surplus = of_kind.len().saturating_sub(keep);
        report.kept += of_kind.len() - surplus;
        for e in &of_kind[..surplus] {
            if !dry_run {
                let result = if e.kind == BackupKind::Setup || e.kind == BackupKind::Config {
                    fs::remove_dir_all(&e.path)
                } else {
                    fs::remove_file(&e.path)
                };
                match result {
                    Ok(()) => {}
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(err) => {
                        return Err(AppError::Workspace(WorkspaceError::io(&e.path, err)));
                    }
                }
            }
            report.bytes_freed += e.bytes;
            report.deleted.push(e.path.clone());
        }
    }
    Ok(report)
}

#[cfg(test)]
#[path = "backups_tests.rs"]
mod tests;
