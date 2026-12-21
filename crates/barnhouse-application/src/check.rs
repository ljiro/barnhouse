//! `barnhouse check` (ADR 0019): what a change touches that the team decided
//! or that other repositories depend on. Report-only; the caller decides
//! whether findings fail a build (`--fail-on`).
//!
//! For each registered repository, the files that differ from a base
//! revision (where the branch forked from it) or from HEAD:
//! - approved memories citing the file, or a symbol defined in it without a
//!   path, from the workspace and from exported memory files (`--memories`,
//!   for CI without a local database); whether the cited file changed or was
//!   deleted since the memory recorded it;
//! - code in *other* repositories that imports the file, calls symbols
//!   defined in it, or sends HTTP requests to its routes.
//!
//! Severity comes from the memory type: constraints and API contracts are
//! high; decisions, conventions and known bugs medium; learnings low.
//! Consumers in other repositories are medium.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use barnhouse_config as config;
use barnhouse_domain::memory::{MemoryRecord, MemoryScope, MemorySource, MemoryType, SourceKind};
use barnhouse_domain::ports::{
    ChangedPath, FileStatus, GitInspector, IndexStore, MemoryStore, OpenMode, StoreProvider,
};
use barnhouse_domain::{RepositoryId, SymbolKind};
use barnhouse_shared::{CancelToken, Uid};
use barnhouse_workspace::{PathScope, WorkspaceLayout};
use serde::Serialize;

use crate::edit_context::{Dependent, LocalEditContextService};
use crate::error::{AppError, AppResult};
use crate::memory::{ParsedMemoryFile, read_memory_dir};

/// Changed files examined per repository.
pub const MAX_CHANGED_FILES: usize = 2_000;
/// Changed files whose consumers are looked up, per run.
pub const MAX_CONSUMER_FILES: usize = 200;
const MAX_MEMORIES_PER_FILE: u32 = 50;
const MAX_SYMBOLS_PER_FILE: usize = 50;
const MAX_HASHED_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Low,
    Medium,
    High,
}

impl Severity {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "low" => Some(Self::Low),
            "medium" => Some(Self::Medium),
            "high" => Some(Self::High),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
        }
    }
}

/// Constraint > decision > learning.
pub fn severity_of(t: MemoryType) -> Severity {
    match t {
        MemoryType::TechnicalConstraint | MemoryType::ApiContract => Severity::High,
        MemoryType::ArchitectureDecision
        | MemoryType::RepositoryConvention
        | MemoryType::PackageConvention
        | MemoryType::KnownBug => Severity::Medium,
        _ => Severity::Low,
    }
}

#[derive(Debug, Clone, Default)]
pub struct CheckRequest {
    /// Compare with where the branch forked from this revision; `None`
    /// compares with HEAD (uncommitted changes).
    pub base: Option<String>,
    /// Empty means every registered repository.
    pub repositories: Vec<RepositoryId>,
    /// Directories of exported memory files, treated as approved.
    pub memory_dirs: Vec<PathBuf>,
    /// Look up consumers in other repositories.
    pub consumers: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CheckedRepository {
    pub repository_id: RepositoryId,
    pub compared_to: Option<String>,
    pub changed: Vec<ChangedPath>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FindingKind {
    /// An approved memory cites the changed file.
    Memory,
    /// Code in other repositories uses the changed file.
    Consumers,
}

/// Whether the cited file still has the content the memory recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CitedState {
    Unchanged,
    Changed,
    Deleted,
    /// No content hash was recorded.
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct CitedMemoryRef {
    pub lineage_id: Uid,
    pub title: String,
    pub memory_type: MemoryType,
    pub content: String,
    /// `workspace` (database) or the memory file name.
    pub from: String,
    pub cited: CitedState,
}

#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    pub severity: Severity,
    pub kind: FindingKind,
    pub repository_id: RepositoryId,
    pub path: String,
    pub status: FileStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub memory: Option<CitedMemoryRef>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub consumers: Vec<Dependent>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CheckCounts {
    pub high: usize,
    pub medium: usize,
    pub low: usize,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CheckReport {
    pub base: Option<String>,
    pub repositories: Vec<CheckedRepository>,
    /// Most severe first.
    pub findings: Vec<Finding>,
    pub counts: CheckCounts,
    pub warnings: Vec<String>,
}

impl CheckReport {
    /// Findings at or above `severity`.
    pub fn at_least(&self, severity: Severity) -> usize {
        self.findings
            .iter()
            .filter(|f| f.severity >= severity)
            .count()
    }

    pub fn any_repository_failed(&self) -> bool {
        self.repositories.iter().any(|r| r.error.is_some())
    }
}

pub trait CheckService {
    fn check(
        &self,
        layout: &WorkspaceLayout,
        request: &CheckRequest,
        cancel: &CancelToken,
    ) -> AppResult<CheckReport>;
}

#[derive(Debug, Clone)]
pub struct LocalCheckService<P, G> {
    stores: P,
    git: G,
    edit: LocalEditContextService<P, G>,
}

impl<P: StoreProvider<Store: crate::stores::EditStores> + Clone, G: GitInspector + Clone>
    LocalCheckService<P, G>
{
    pub fn new(stores: P, git: G) -> Self {
        Self {
            edit: LocalEditContextService::new(stores.clone(), git.clone()),
            stores,
            git,
        }
    }
}

/// A memory from a file, when it cites `repo:path` (or a symbol there).
fn file_memory_cites(
    m: &ParsedMemoryFile,
    repo: &RepositoryId,
    path: &str,
    symbols: &BTreeSet<String>,
) -> bool {
    !matches!(m.draft.scope, MemoryScope::Session { .. })
        && m.draft
            .sources
            .iter()
            .any(|s| source_cites(s, repo, path, symbols))
}

fn source_cites(
    s: &MemorySource,
    repo: &RepositoryId,
    path: &str,
    symbols: &BTreeSet<String>,
) -> bool {
    if s.repository_id.as_ref() != Some(repo) {
        return false;
    }
    match (s.kind(), s.path.as_deref()) {
        (SourceKind::File | SourceKind::Symbol, Some(p)) => p == path,
        (SourceKind::Symbol, None) => s.symbol.as_ref().is_some_and(|q| symbols.contains(q)),
        _ => false,
    }
}

/// Compare the hashes recorded for `repo:path` with the working tree.
fn cited_state(
    sources: &[MemorySource],
    repo: &RepositoryId,
    path: &str,
    current: Option<&str>,
) -> CitedState {
    let recorded: Vec<&str> = sources
        .iter()
        .filter(|s| s.repository_id.as_ref() == Some(repo) && s.path.as_deref() == Some(path))
        .filter_map(|s| s.content_hash.as_deref())
        .collect();
    match (recorded.is_empty(), current) {
        (true, _) => CitedState::Unknown,
        (false, None) => CitedState::Deleted,
        (false, Some(h)) if recorded.contains(&h) => CitedState::Unchanged,
        (false, Some(_)) => CitedState::Changed,
    }
}

fn shorten(text: &str, max: usize) -> String {
    let flat = barnhouse_shared::text::one_line(text);
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    barnhouse_shared::text::truncate_chars(&flat, max).into_owned()
}

impl<P: StoreProvider<Store: crate::stores::EditStores> + Clone, G: GitInspector + Clone>
    CheckService for LocalCheckService<P, G>
{
    #[expect(
        clippy::too_many_lines,
        reason = "the function is longer than clippy allows; kept from the original allow"
    )]
    fn check(
        &self,
        layout: &WorkspaceLayout,
        request: &CheckRequest,
        cancel: &CancelToken,
    ) -> AppResult<CheckReport> {
        let cfg = config::load(&layout.config_path())?;
        let ws = crate::repository::workspace_id(&cfg)?;
        for r in &request.repositories {
            if !cfg.repositories.iter().any(|e| e.id == r.as_str()) {
                return Err(AppError::InvalidInput(
                    barnhouse_shared::hints::unknown_repository(
                        r.as_str(),
                        "is not registered",
                        cfg.repositories.iter().map(|e| e.id.as_str()),
                    ),
                ));
            }
        }
        let mut report = CheckReport {
            base: request.base.clone(),
            ..CheckReport::default()
        };
        let mut file_memories: Vec<(String, ParsedMemoryFile)> = Vec::new();
        for dir in &request.memory_dirs {
            if !dir.is_dir() {
                return Err(AppError::NotFound(format!(
                    "memory directory {} does not exist",
                    dir.display()
                )));
            }
            let (found, warnings) = read_memory_dir(dir)?;
            file_memories.extend(found);
            report.warnings.extend(warnings);
        }
        let store = self
            .stores
            .open(&layout.database_path(&cfg), OpenMode::ReadOnly)
            .map_err(|e| AppError::store_context("cannot open workspace database", e))?;

        let mut consumer_files = 0usize;
        for entry in &cfg.repositories {
            if cancel.is_cancelled() {
                return Err(AppError::Internal("cancelled".into()));
            }
            let Ok(repo) = RepositoryId::new(entry.id.clone()) else {
                continue;
            };
            if !request.repositories.is_empty() && !request.repositories.contains(&repo) {
                continue;
            }
            let root = crate::repository::resolve_entry_path(layout, entry);
            let changes = match self.git.changed_since(&root, request.base.as_deref()) {
                Ok(c) => c,
                Err(e) => {
                    report.repositories.push(CheckedRepository {
                        repository_id: repo,
                        compared_to: None,
                        changed: vec![],
                        error: Some(e.to_string()),
                    });
                    continue;
                }
            };
            let mut changed = changes.files;
            if changed.len() > MAX_CHANGED_FILES {
                report.warnings.push(format!(
                    "{repo}: {} changed files; only the first {MAX_CHANGED_FILES} were checked",
                    changed.len()
                ));
                changed.truncate(MAX_CHANGED_FILES);
            }
            let scope = PathScope::new(&root).ok();
            let snapshot = store
                .current_snapshot(&repo)
                .map_err(|e| AppError::store_context("snapshot lookup failed", e))?;

            for file in &changed {
                let path = file.path.as_str();
                // Symbols defined in the file (last indexed version).
                let mut symbols = BTreeSet::new();
                if let Some(s) = &snapshot
                    && let Some(f) = store
                        .snapshot_file(&s.id, path)
                        .map_err(|e| AppError::store_context("snapshot lookup failed", e))?
                {
                    symbols.extend(
                        f.extraction
                            .symbols
                            .iter()
                            .filter(|s| s.kind != SymbolKind::ApiEndpoint)
                            .map(|s| s.qualified_name.clone()),
                    );
                }
                let current_hash = match (&scope, file.status) {
                    (_, FileStatus::Deleted) | (None, _) => None,
                    (Some(scope), _) => scope
                        .resolve(path)
                        .ok()
                        .filter(|p| {
                            fs::symlink_metadata(p)
                                .is_ok_and(|m| m.is_file() && m.len() <= MAX_HASHED_BYTES)
                        })
                        .and_then(|p| fs::read(p).ok())
                        .map(|b| blake3::hash(&b).to_hex().to_string()),
                };

                let symbol_list: Vec<String> = symbols.iter().cloned().collect();
                let cited: Vec<MemoryRecord> = store
                    .memories_citing(&ws, &repo, path, &symbol_list, MAX_MEMORIES_PER_FILE)
                    .map_err(|e| AppError::store_context("memory lookup failed", e))?;
                let mut seen: BTreeSet<Uid> = BTreeSet::new();
                for m in cited {
                    seen.insert(m.lineage_id);
                    report.findings.push(Finding {
                        severity: severity_of(m.memory_type),
                        kind: FindingKind::Memory,
                        repository_id: repo.clone(),
                        path: path.to_owned(),
                        status: file.status,
                        memory: Some(CitedMemoryRef {
                            cited: cited_state(&m.sources, &repo, path, current_hash.as_deref()),
                            lineage_id: m.lineage_id,
                            title: m.title,
                            memory_type: m.memory_type,
                            content: shorten(&m.content, 300),
                            from: "workspace".into(),
                        }),
                        consumers: vec![],
                        truncated: false,
                    });
                }
                for (name, m) in &file_memories {
                    if !file_memory_cites(m, &repo, path, &symbols) {
                        continue;
                    }
                    let lineage = m.lineage.unwrap_or_default();
                    if m.lineage.is_some() && !seen.insert(lineage) {
                        continue;
                    }
                    report.findings.push(Finding {
                        severity: severity_of(m.draft.memory_type),
                        kind: FindingKind::Memory,
                        repository_id: repo.clone(),
                        path: path.to_owned(),
                        status: file.status,
                        memory: Some(CitedMemoryRef {
                            cited: cited_state(
                                &m.draft.sources,
                                &repo,
                                path,
                                current_hash.as_deref(),
                            ),
                            lineage_id: lineage,
                            title: m.draft.title.clone(),
                            memory_type: m.draft.memory_type,
                            content: shorten(&m.draft.content, 300),
                            from: name.clone(),
                        }),
                        consumers: vec![],
                        truncated: false,
                    });
                }

                // A new file has no consumers yet.
                if !request.consumers || file.status == FileStatus::Added {
                    continue;
                }
                if consumer_files == MAX_CONSUMER_FILES {
                    report.warnings.push(format!(
                        "consumers were looked up for the first {MAX_CONSUMER_FILES} changed files only"
                    ));
                }
                consumer_files += 1;
                if consumer_files > MAX_CONSUMER_FILES {
                    continue;
                }
                let traced: Vec<String> = symbol_list
                    .iter()
                    .take(MAX_SYMBOLS_PER_FILE)
                    .cloned()
                    .collect();
                let mut warnings = Vec::new();
                let (dependents, truncated) =
                    self.edit
                        .dependents_of(layout, &repo, path, &traced, &mut warnings, cancel);
                for w in warnings {
                    if !report.warnings.contains(&w) {
                        report.warnings.push(w);
                    }
                }
                let consumers: Vec<Dependent> = dependents
                    .into_iter()
                    .filter(|d| d.repository_id != repo.as_str())
                    .collect();
                if !consumers.is_empty() {
                    report.findings.push(Finding {
                        severity: Severity::Medium,
                        kind: FindingKind::Consumers,
                        repository_id: repo.clone(),
                        path: path.to_owned(),
                        status: file.status,
                        memory: None,
                        consumers,
                        truncated,
                    });
                }
            }
            report.repositories.push(CheckedRepository {
                repository_id: repo,
                compared_to: changes.compared_to,
                changed,
                error: None,
            });
        }
        report.findings.sort_by(|a, b| {
            b.severity
                .cmp(&a.severity)
                .then_with(|| a.repository_id.cmp(&b.repository_id))
                .then_with(|| a.path.cmp(&b.path))
        });
        for f in &report.findings {
            match f.severity {
                Severity::High => report.counts.high += 1,
                Severity::Medium => report.counts.medium += 1,
                Severity::Low => report.counts.low += 1,
            }
        }
        Ok(report)
    }
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;
