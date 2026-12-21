//! Barnhouse's automatic backups: list, size and prune them.
//!
//! Four kinds, each written by one place:
//!
//! - pre-migration: `<database dir>/backups/pre-migration-v<from>-to-v<to>-<stamp>.db`
//! - pre-restore: `<database dir>/backups/pre-restore-<stamp>.db`
//! - setup: `.barnhouse/backups/setup/<stamp>/` (a directory per run)
//! - config: `.barnhouse/backups/config/<stamp>/` (a directory per run)
//!
//! (`<database dir>` is `.barnhouse/state/` by default, so the database backups
//! and the other two kinds live in different `backups/` directories.)
//!
//! The stamps have exact shapes (`20261201T000000000Z` in database file names,
//! `2026-12-01T00-00-00-000Z` in run directories). Anything else
//! (`db backup <dest>` files, strays such as `notes/`, even inside those
//! directories) does not match and is never counted, sized or deleted. (A file
//! a user saved there under exactly one of these name shapes is
//! indistinguishable from ours and would be pruned.)
//!
//! Each entry and the directories `backups/`, `backups/setup` and
//! `backups/config` are checked with `symlink_metadata`: links are skipped and
//! a linked backup directory is refused. Ancestor directories (`.barnhouse`,
//! `.barnhouse/state`, the database's parent) are not checked for links, and
//! check-then-delete is not atomic (the parent is re-checked just before each
//! delete, which narrows the window only). This assumes no hostile local
//! writer to `.barnhouse/`. A directory that cannot be read is reported, not
//! treated as empty.

use std::fs;
use std::path::{Path, PathBuf};

use barnhouse_config as config;
use barnhouse_workspace::WorkspaceLayout;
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
    /// Entries that could not be deleted, with the reason; the rest went on.
    pub failed: Vec<(PathBuf, String)>,
    pub bytes_freed: u64,
}

/// `text` has the shape of `pattern`: `D` is an ASCII digit, any other
/// character stands for itself.
fn has_shape(text: &str, pattern: &str) -> bool {
    text.len() == pattern.len()
        && text.bytes().zip(pattern.bytes()).all(|(t, p)| match p {
            b'D' => t.is_ascii_digit(),
            _ => t == p,
        })
}

/// `Timestamp::to_rfc3339` without `-`, `:` and `.`
/// (`backup::automatic_backup_path`).
fn db_stamp_ok(s: &str) -> bool {
    has_shape(s, "DDDDDDDDTDDDDDDDDDZ")
}

/// `Timestamp::to_rfc3339` with `:` and `.` replaced by `-` (`setup.rs`,
/// `config_migrate.rs`).
fn run_stamp_ok(s: &str) -> bool {
    has_shape(s, "DDDD-DD-DDTDD-DD-DD-DDDZ")
}

/// Kind and stamp of a database backup file name, if it is one of ours.
fn parse_db_backup(name: &str) -> Option<(BackupKind, String)> {
    let stem = name.strip_suffix(".db")?;
    if let Some(stamp) = stem.strip_prefix("pre-restore-") {
        return db_stamp_ok(stamp).then(|| (BackupKind::PreRestore, stamp.to_owned()));
    }
    let rest = stem.strip_prefix("pre-migration-v")?;
    let (from, rest) = rest.split_once("-to-v")?;
    let (to, stamp) = rest.split_once('-')?;
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    (digits(from) && digits(to) && db_stamp_ok(stamp))
        .then(|| (BackupKind::PreMigration, stamp.to_owned()))
}

/// The entries of `dir`; a directory (or an entry) that cannot be read is
/// recorded in `unreadable` instead of passing for empty.
fn read_entries(dir: &Path, unreadable: &mut Vec<PathBuf>) -> Vec<fs::DirEntry> {
    let mut out = Vec::new();
    match fs::read_dir(dir) {
        Ok(rd) => {
            for entry in rd {
                match entry {
                    Ok(e) => out.push(e),
                    Err(_) => unreadable.push(dir.to_owned()),
                }
            }
        }
        Err(_) => unreadable.push(dir.to_owned()),
    }
    out
}

/// Size of a real file or, for a directory, of the real files below it.
/// Symbolic links count as nothing. Unreadable directories go to `unreadable`.
fn tree_bytes(path: &Path, unreadable: &mut Vec<PathBuf>) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.is_file() {
        return meta.len();
    }
    if !meta.is_dir() {
        return 0;
    }
    read_entries(path, unreadable)
        .iter()
        .map(|e| tree_bytes(&e.path(), unreadable))
        .sum()
}

fn scan_database_backups(
    database: &Path,
    out: &mut Vec<BackupEntry>,
    unreadable: &mut Vec<PathBuf>,
) {
    let dir = database
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(BACKUP_DIR);
    for entry in read_entries(&dir, unreadable) {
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

fn scan_run_directories(
    dir: &Path,
    kind: BackupKind,
    out: &mut Vec<BackupEntry>,
    unreadable: &mut Vec<PathBuf>,
) {
    for entry in read_entries(dir, unreadable) {
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        if !meta.is_dir() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if run_stamp_ok(&name) {
            out.push(BackupEntry {
                kind,
                path: entry.path(),
                bytes: tree_bytes(&entry.path(), unreadable),
                stamp: name,
            });
        }
    }
}

/// The automatic backups found, and the backup directories that were refused.
#[derive(Debug, Default)]
pub struct Inventory {
    /// Oldest first within each kind.
    pub entries: Vec<BackupEntry>,
    /// Backup directories that exist but are not real directories (a symbolic
    /// link): never scanned.
    pub refused: Vec<PathBuf>,
    /// Directories that could not be read (permissions, I/O): their
    /// contents are unknown, not empty.
    pub unreadable: Vec<PathBuf>,
}

/// `Some(true)` for a real directory, `Some(false)` for anything else that
/// exists (a symbolic link, a file), `None` when nothing is there.
fn real_dir(path: &Path) -> Option<bool> {
    fs::symlink_metadata(path).ok().map(|m| m.is_dir())
}

/// Every automatic backup in the known directories.
pub fn inventory(layout: &WorkspaceLayout, database: &Path) -> Inventory {
    let mut out = Inventory::default();
    let mut entries = Vec::new();
    let db_dir = database
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(BACKUP_DIR);
    match real_dir(&db_dir) {
        Some(true) => scan_database_backups(database, &mut entries, &mut out.unreadable),
        Some(false) => out.refused.push(db_dir),
        None => {}
    }
    let base = layout.state_dir().join(BACKUP_DIR);
    match real_dir(&base) {
        Some(true) => {
            for (name, kind) in [("setup", BackupKind::Setup), ("config", BackupKind::Config)] {
                let dir = base.join(name);
                match real_dir(&dir) {
                    Some(true) => {
                        scan_run_directories(&dir, kind, &mut entries, &mut out.unreadable);
                    }
                    Some(false) => out.refused.push(dir),
                    None => {}
                }
            }
        }
        Some(false) => out.refused.push(base),
        None => {}
    }
    out.unreadable.sort();
    out.unreadable.dedup();
    entries.sort_by(|a, b| (a.kind, &a.stamp, &a.path).cmp(&(b.kind, &b.stamp, &b.path)));
    out.entries = entries;
    out
}

fn mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.0)
}

/// `doctor`'s `backups.size`. `database_bytes` is the database's size, or
/// `None` when it could not be read (the size comparison is then skipped).
pub fn backups_check(layout: &WorkspaceLayout, database_bytes: Option<u64>) -> Check {
    let cfg = match config::load(&layout.config_path()) {
        Ok(cfg) => cfg,
        Err(e) => {
            return Check::new(
                "backups.size",
                CheckStatus::Warn,
                format!("cannot read backups: {e}"),
            );
        }
    };
    let found = inventory(layout, &layout.database_path(&cfg));
    summarize(&found, database_bytes)
}

pub(crate) fn summarize(found: &Inventory, database_bytes: Option<u64>) -> Check {
    let entries = &found.entries;
    let refused = &found.refused;
    let total: u64 = entries.iter().map(|e| e.bytes).sum();
    let mut notes = Vec::new();
    if !refused.is_empty() {
        let names: Vec<String> = refused.iter().map(|p| p.display().to_string()).collect();
        notes.push(format!(
            "ignored (not a real directory): {}",
            names.join(", ")
        ));
    }
    if !found.unreadable.is_empty() {
        let names: Vec<String> = found
            .unreadable
            .iter()
            .map(|p| barnhouse_shared::text::one_line(&p.display().to_string()).into_owned())
            .collect();
        notes.push(format!("cannot read {}", names.join(", ")));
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
    let heavy = total > WARN_TOTAL_BYTES || database_bytes.is_some_and(|d| total > d);
    let mut detail = if entries.is_empty() {
        "no automatic backups".to_owned()
    } else {
        format!("{}: {} in total", per_kind.join(", "), mb(total))
    };
    if database_bytes.is_none() && !entries.is_empty() {
        notes.push("database size unknown, not compared".to_owned());
    }
    if heavy {
        notes.push(
            "run `barnhouse db maintain --prune-backups` to keep the newest two of each kind"
                .to_owned(),
        );
    }
    for n in notes {
        detail.push_str("; ");
        detail.push_str(&n);
    }
    let warn = heavy || !refused.is_empty() || !found.unreadable.is_empty();
    Check::new(
        "backups.size",
        if warn {
            CheckStatus::Warn
        } else {
            CheckStatus::Pass
        },
        detail,
    )
}

/// Delete automatic backups beyond the newest `keep` of each kind (at least
/// one is always kept: `keep = 0` acts as 1). With `dry_run`, only list them.
/// A deletion that fails is recorded in `failed` and does not stop the rest;
/// an entry that is already gone is skipped. A backup directory that is a
/// symbolic link is an error, before anything is deleted.
pub fn prune(layout: &WorkspaceLayout, keep: usize, dry_run: bool) -> AppResult<PruneReport> {
    let cfg = config::load(&layout.config_path())?;
    let found = inventory(layout, &layout.database_path(&cfg));
    if let Some(dir) = found.refused.first() {
        return Err(AppError::InvalidInput(format!(
            "{} is not a real directory (a symbolic link?); refusing to delete backups there",
            dir.display()
        )));
    }
    if let Some(dir) = found.unreadable.first() {
        return Err(AppError::InvalidInput(format!(
            "cannot read {}; refusing to delete backups until it can be listed",
            barnhouse_shared::text::one_line(&dir.display().to_string())
        )));
    }
    let keep = keep.max(1);
    let mut report = PruneReport {
        dry_run,
        keep,
        ..PruneReport::default()
    };
    for kind in BackupKind::ALL {
        let of_kind: Vec<&BackupEntry> = found.entries.iter().filter(|e| e.kind == kind).collect();
        let surplus = of_kind.len().saturating_sub(keep);
        report.kept += of_kind.len() - surplus;
        for e in &of_kind[..surplus] {
            if !dry_run {
                // Cheap hardening against a swap since the scan: the parent
                // must still be a real directory and the entry not a link.
                let parent_ok = e.path.parent().is_some_and(|p| real_dir(p) == Some(true));
                match fs::symlink_metadata(&e.path) {
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(err) => {
                        report.failed.push((e.path.clone(), err.to_string()));
                        continue;
                    }
                    Ok(m) if m.is_symlink() || !parent_ok => {
                        report
                            .failed
                            .push((e.path.clone(), "changed since the scan; not deleted".into()));
                        continue;
                    }
                    Ok(_) => {}
                }
                let result = if e.kind == BackupKind::Setup || e.kind == BackupKind::Config {
                    fs::remove_dir_all(&e.path)
                } else {
                    fs::remove_file(&e.path)
                };
                match result {
                    Ok(()) => {}
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => continue,
                    Err(err) => {
                        report.failed.push((e.path.clone(), err.to_string()));
                        continue;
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
