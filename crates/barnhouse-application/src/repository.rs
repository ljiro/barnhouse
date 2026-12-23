//! Repository service: register, unregister, list and inspect repositories.
//!
//! Source of truth: `[[repositories]]` in `config.toml` (human-editable).
//! The database holds observed operational state (branch, head, remote,
//! availability) and is reconciled with the configuration on every
//! read-write operation. `config.toml` is written last and is the commit
//! point of a registration change.
//!
//! Barnhouse never modifies a registered repository's files.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use barnhouse_config::{self as config, Config, RepositoryEntry};
use barnhouse_domain::ports::{
    GitError, GitInspector, OpenMode, RepositoryStore, StoreError, StoreProvider, UntrackedCache,
};
use barnhouse_domain::{
    Event, EventType, GitSnapshot, Language, Repository, RepositoryId, RepositoryStatus,
    WorkspaceId,
};
use barnhouse_shared::{Slug, Timestamp};
use barnhouse_workspace::{PathScope, WorkspaceLayout};
use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::workspace::{Check, CheckStatus};

#[derive(Debug, Clone, Default)]
pub struct RegisterRepository {
    /// Path to the repository (or any directory inside it).
    pub path: PathBuf,
    /// Repository ID; derived from the directory name when absent.
    pub id: Option<String>,
    pub role: Option<String>,
    pub languages: Vec<String>,
}

/// Configuration plus observed state for one repository.
#[derive(Debug, Clone, Serialize)]
pub struct RepositoryView {
    pub id: String,
    pub name: String,
    /// Path exactly as written in `config.toml`.
    pub config_path: String,
    /// Resolved absolute path.
    pub path: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    pub languages: Vec<String>,
    pub status: RepositoryStatus,
    /// Live Git state, when the repository could be inspected.
    pub git: Option<GitSnapshot>,
    pub indexed_commit: Option<String>,
    pub registered_at: Option<Timestamp>,
    pub last_inspected_at: Option<Timestamp>,
    /// Human-readable explanation when the repository is not healthy.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RegisteredRepository {
    pub repository: RepositoryView,
    pub warnings: Vec<String>,
}

/// Repository use cases shared by all adapters.
pub trait RepositoryService {
    fn register(
        &self,
        layout: &WorkspaceLayout,
        request: RegisterRepository,
    ) -> AppResult<RegisteredRepository>;
    /// Remove a registration. Repository files are never touched; the record
    /// is kept with status `unregistered`.
    fn unregister(&self, layout: &WorkspaceLayout, id: &str) -> AppResult<RepositoryView>;
    /// All registered repositories with live Git state.
    fn list(&self, layout: &WorkspaceLayout) -> AppResult<Vec<RepositoryView>>;
    fn status(&self, layout: &WorkspaceLayout, id: &str) -> AppResult<RepositoryView>;
    /// Read-only health checks for `doctor`.
    fn checks(&self, layout: &WorkspaceLayout) -> Vec<Check>;
}

#[derive(Debug, Clone)]
pub struct LocalRepositoryService<P, G> {
    stores: P,
    git: G,
}

impl<P: StoreProvider<Store: RepositoryStore>, G: GitInspector> LocalRepositoryService<P, G> {
    pub fn new(stores: P, git: G) -> Self {
        Self { stores, git }
    }
}

/// Resolve a configured repository path (relative to the workspace root or absolute).
pub(crate) fn resolve_entry_path(layout: &WorkspaceLayout, entry: &RepositoryEntry) -> PathBuf {
    let raw = Path::new(&entry.path);
    let joined = if raw.is_absolute() {
        raw.to_owned()
    } else {
        layout.root().join(raw)
    };
    std::fs::canonicalize(&joined).unwrap_or(joined)
}

/// Result of inspecting a configured repository.
struct Observation {
    path: PathBuf,
    status: RepositoryStatus,
    git: Option<GitSnapshot>,
    problem: Option<String>,
}

pub(crate) fn workspace_id(cfg: &Config) -> AppResult<WorkspaceId> {
    WorkspaceId::new(cfg.workspace.id.clone()).map_err(|e| AppError::Internal(e.to_string()))
}

fn dir_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Describe how `candidate` overlaps an existing repository path, if it does.
fn overlap(candidate: &Path, existing: &Path) -> Option<&'static str> {
    if candidate == existing {
        Some("is the same directory as")
    } else if candidate.starts_with(existing) {
        Some("is nested inside")
    } else if existing.starts_with(candidate) {
        Some("contains")
    } else {
        None
    }
}

/// A repository with at least this many directories makes `git status` scan
/// them all for untracked files on every call (Phase 41e: 2,659 to 3,277
/// directories cost 42 to 52 ms; 102 cost 4.5 ms).
const UNTRACKED_CACHE_MIN_DIRECTORIES: usize = 1_500;

/// Directories that hold at least one of `paths` (repository-relative, `/`
/// separated), counting every ancestor once.
fn directory_count(paths: &[String]) -> usize {
    let mut dirs: HashSet<&str> = HashSet::new();
    for path in paths {
        let mut dir = path.as_str();
        while let Some((parent, _)) = dir.rsplit_once('/') {
            if !dirs.insert(parent) {
                break;
            }
            dir = parent;
        }
    }
    dirs.len()
}

impl<P: StoreProvider<Store: RepositoryStore>, G: GitInspector> LocalRepositoryService<P, G> {
    /// A hint, never a failure: repositories with many directories where
    /// Git's untracked cache is off. Barnhouse only prints the commands; it
    /// never runs them (it does not write Git state).
    fn untracked_cache_check(
        &self,
        resolved: &[(&RepositoryEntry, PathBuf)],
        min_directories: usize,
    ) -> Check {
        let mut hints = Vec::new();
        for (entry, path) in resolved {
            if self.git.discover_root(path).is_ok_and(|r| r == *path)
                && matches!(self.git.untracked_cache(path), Ok(UntrackedCache::Off))
                && let Ok(tracked) = self.git.tracked_paths(path, false)
            {
                let dirs = directory_count(&tracked);
                if dirs >= min_directories {
                    hints.push(format!(
                        "`{}` ({}) has {dirs} directories and Git's untracked cache is off, so every `git status` (and every search) scans them all",
                        entry.id,
                        path.display()
                    ));
                }
            }
        }
        if hints.is_empty() {
            return Check::new(
                "git.untracked_cache",
                CheckStatus::Pass,
                "no repository with many directories lacks Git's untracked cache",
            );
        }
        Check::new(
            "git.untracked_cache",
            CheckStatus::Warn,
            format!(
                "{}; in each, run `git config core.untrackedCache true`, `git update-index --untracked-cache` and one `git status` yourself (Barnhouse never changes Git state)",
                hints.join("; ")
            ),
        )
    }

    pub(crate) fn open(
        &self,
        layout: &WorkspaceLayout,
        cfg: &Config,
        mode: OpenMode,
    ) -> AppResult<P::Store> {
        self.stores
            .open(&layout.database_path(cfg), mode)
            .map_err(|e| {
                AppError::store_context(
                    "cannot open workspace database (run `barnhouse doctor`)",
                    e,
                )
            })
    }

    /// With `basic`, Git is not asked for the remotes and the default branch
    /// (see [`GitInspector::inspect_basic`]).
    fn observe(
        &self,
        layout: &WorkspaceLayout,
        entry: &RepositoryEntry,
        basic: bool,
    ) -> AppResult<Observation> {
        let path = resolve_entry_path(layout, entry);
        if !path.is_dir() {
            return Ok(Observation {
                problem: Some(format!("{} does not exist", path.display())),
                path,
                status: RepositoryStatus::Missing,
                git: None,
            });
        }
        let not_git = |path: PathBuf, msg: String| Observation {
            path,
            status: RepositoryStatus::NotGit,
            git: None,
            problem: Some(msg),
        };
        match self.git.discover_root(&path) {
            Ok(root) if root == path => match if basic {
                self.git.inspect_basic(&root)
            } else {
                self.git.inspect(&root)
            } {
                Ok(snapshot) => Ok(Observation {
                    path,
                    status: RepositoryStatus::Active,
                    git: Some(snapshot),
                    problem: None,
                }),
                Err(GitError::NotInstalled) => Err(GitError::NotInstalled.into()),
                Err(e) => Ok(Observation {
                    path,
                    status: RepositoryStatus::Active,
                    git: None,
                    problem: Some(e.to_string()),
                }),
            },
            Ok(root) => Ok(not_git(
                path,
                format!("not a repository root (it is inside {})", root.display()),
            )),
            Err(e @ (GitError::NotARepository { .. } | GitError::Bare { .. })) => {
                Ok(not_git(path, e.to_string()))
            }
            Err(GitError::NotInstalled) => Err(GitError::NotInstalled.into()),
            Err(e) => Ok(Observation {
                path,
                status: RepositoryStatus::Active,
                git: None,
                problem: Some(e.to_string()),
            }),
        }
    }

    fn record(
        ws: &WorkspaceId,
        entry: &RepositoryEntry,
        obs: &Observation,
        prior: Option<&Repository>,
        basic: bool,
    ) -> AppResult<Repository> {
        let now = Timestamp::now();
        let id =
            RepositoryId::new(entry.id.clone()).map_err(|e| AppError::Internal(e.to_string()))?;
        let git = obs.git.as_ref();
        let keep = |new: Option<String>, old: Option<&String>| {
            if git.is_some() { new } else { old.cloned() }
        };
        Ok(Repository {
            id,
            workspace_id: ws.clone(),
            name: dir_name(&obs.path),
            path: obs.path.clone(),
            // A basic observation did not ask for these two: keep the stored.
            remote_url: if basic {
                prior.and_then(|p| p.remote_url.clone())
            } else {
                keep(
                    git.and_then(|g| g.primary_remote_url().map(str::to_owned)),
                    prior.and_then(|p| p.remote_url.as_ref()),
                )
            },
            default_branch: if basic {
                prior.and_then(|p| p.default_branch.clone())
            } else {
                keep(
                    git.and_then(|g| g.default_branch.clone()),
                    prior.and_then(|p| p.default_branch.as_ref()),
                )
            },
            current_branch: keep(
                git.and_then(|g| g.branch.clone()),
                prior.and_then(|p| p.current_branch.as_ref()),
            ),
            head_commit: keep(
                git.and_then(|g| g.head_commit.clone()),
                prior.and_then(|p| p.head_commit.as_ref()),
            ),
            indexed_commit: prior.and_then(|p| p.indexed_commit.clone()),
            status: obs.status,
            created_at: prior.map_or(now, |p| p.created_at),
            updated_at: now,
            last_inspected_at: if git.is_some() {
                Some(now)
            } else {
                prior.and_then(|p| p.last_inspected_at)
            },
        })
    }

    fn view(
        entry: &RepositoryEntry,
        obs: Observation,
        record: Option<&Repository>,
    ) -> RepositoryView {
        RepositoryView {
            id: entry.id.clone(),
            name: dir_name(&obs.path),
            config_path: entry.path.clone(),
            path: obs.path,
            role: entry.role.clone(),
            languages: entry.languages.clone(),
            status: obs.status,
            git: obs.git,
            indexed_commit: record.and_then(|r| r.indexed_commit.clone()),
            registered_at: record.map(|r| r.created_at),
            last_inspected_at: record.and_then(|r| r.last_inspected_at),
            problem: obs.problem,
        }
    }

    /// Mark DB rows that are no longer in the configuration as unregistered.
    fn reconcile_removed(&self, store: &P::Store, ws: &WorkspaceId, cfg: &Config) -> AppResult<()> {
        let configured: HashSet<&str> = cfg.repositories.iter().map(|r| r.id.as_str()).collect();
        for mut repo in store.list_repositories(ws)? {
            if repo.status != RepositoryStatus::Unregistered
                && !configured.contains(repo.id.as_str())
            {
                repo.status = RepositoryStatus::Unregistered;
                repo.updated_at = Timestamp::now();
                let event = Event::new(
                    ws.clone(),
                    EventType::RepositoryUnregistered,
                    serde_json::json!({ "repository_id": repo.id, "reason": "removed_from_config" }),
                );
                store.upsert_repository(&repo, Some(&event))?;
            }
        }
        Ok(())
    }

    /// Inspect one configured repository and persist the observation.
    pub(crate) fn refresh_entry(
        &self,
        layout: &WorkspaceLayout,
        store: &P::Store,
        ws: &WorkspaceId,
        entry: &RepositoryEntry,
    ) -> AppResult<RepositoryView> {
        self.refresh_entry_with(layout, store, ws, entry, false)
    }

    /// As [`refresh_entry`](Self::refresh_entry), but a repository that has a
    /// stored record keeps its remote and default branch instead of asking
    /// Git for them (two processes, about 7 ms): for the edit hook, which
    /// refreshes after every edit. `index`, `repo` and `status` refresh them.
    pub(crate) fn refresh_entry_basic(
        &self,
        layout: &WorkspaceLayout,
        store: &P::Store,
        ws: &WorkspaceId,
        entry: &RepositoryEntry,
    ) -> AppResult<RepositoryView> {
        self.refresh_entry_with(layout, store, ws, entry, true)
    }

    fn refresh_entry_with(
        &self,
        layout: &WorkspaceLayout,
        store: &P::Store,
        ws: &WorkspaceId,
        entry: &RepositoryEntry,
        prefer_basic: bool,
    ) -> AppResult<RepositoryView> {
        let id =
            RepositoryId::new(entry.id.clone()).map_err(|e| AppError::Internal(e.to_string()))?;
        let prior = store.get_repository(&id)?;
        let basic = prefer_basic && prior.is_some();
        let mut obs = self.observe(layout, entry, basic)?;
        let record = Self::record(ws, entry, &obs, prior.as_ref(), basic)?;
        match store.upsert_repository(&record, None) {
            Ok(()) => Ok(Self::view(entry, obs, Some(&record))),
            Err(StoreError::Conflict(msg)) => {
                obs.problem = Some(format!("{msg}; fix the duplicate entry in config.toml"));
                Ok(Self::view(entry, obs, prior.as_ref()))
            }
            Err(e) => Err(e.into()),
        }
    }
}

impl<P: StoreProvider<Store: RepositoryStore>, G: GitInspector> RepositoryService
    for LocalRepositoryService<P, G>
{
    #[tracing::instrument(name = "barnhouse.repository.register", skip_all)]
    fn register(
        &self,
        layout: &WorkspaceLayout,
        request: RegisterRepository,
    ) -> AppResult<RegisteredRepository> {
        let mut warnings = Vec::new();

        // Resolve and validate the target before taking any locks.
        let input = std::fs::canonicalize(&request.path).map_err(|e| {
            AppError::InvalidInput(format!("cannot access {}: {e}", request.path.display()))
        })?;
        if !input.is_dir() {
            return Err(AppError::InvalidInput(format!(
                "{} is not a directory",
                input.display()
            )));
        }
        let root = self.git.discover_root(&input)?;
        if root != input {
            warnings.push(format!(
                "{} is inside a repository; registering its root {}",
                input.display(),
                root.display()
            ));
        }
        if layout.root().starts_with(&root) {
            return Err(AppError::InvalidInput(format!(
                "{} contains the workspace root; register the repositories inside the workspace instead",
                root.display()
            )));
        }
        if root.starts_with(layout.state_dir()) || root.starts_with(layout.context_dir()) {
            return Err(AppError::InvalidInput(format!(
                "{} is inside Barnhouse-managed directories",
                root.display()
            )));
        }
        let root_str = root.to_str().ok_or_else(|| {
            AppError::InvalidInput(format!("{} is not valid UTF-8", root.display()))
        })?;

        let id = match &request.id {
            Some(id) => RepositoryId::new(id.clone()).map_err(|e| {
                AppError::InvalidInput(format!("invalid repository id `{id}`: {e}"))
            })?,
            None => {
                let name = dir_name(&root);
                RepositoryId::from_slug(Slug::suggest_from(&name).ok_or_else(|| {
                    AppError::InvalidInput(format!("cannot derive an id from `{name}`; pass --id"))
                })?)
            }
        };

        let lock = layout.lock_config()?;
        let original = layout.read_config_text()?;
        let cfg = config::parse(&original, &layout.config_path())?;
        let ws = workspace_id(&cfg)?;

        if cfg.repositories.iter().any(|r| r.id == id.as_str()) {
            return Err(AppError::AlreadyExists(format!(
                "repository `{id}` is already registered"
            )));
        }
        for existing in &cfg.repositories {
            let other = resolve_entry_path(layout, existing);
            if let Some(how) = overlap(&root, &other) {
                return Err(AppError::AlreadyExists(format!(
                    "{} {how} registered repository `{}` ({})",
                    root.display(),
                    existing.id,
                    other.display()
                )));
            }
        }

        let scope = PathScope::new(layout.root()).map_err(|e| AppError::Internal(e.to_string()))?;
        let config_path = match scope.relative(&root) {
            Some(rel) => format!("./{rel}"),
            None => root_str.to_owned(),
        };
        let entry = RepositoryEntry {
            id: id.to_string(),
            path: config_path,
            role: request.role.clone(),
            languages: request.languages.clone(),
        };
        // Validate the edited configuration before touching any state.
        let (new_text, new_cfg) =
            config::edit::add_repository(&original, &layout.config_path(), &entry)?;

        let snapshot = self.git.inspect(&root)?;
        let store = self.open(layout, &cfg, OpenMode::ExistingOnly)?;
        self.reconcile_removed(&store, &ws, &cfg)?;
        let prior = store.get_repository(&id)?;
        let obs = Observation {
            path: root.clone(),
            status: RepositoryStatus::Active,
            git: Some(snapshot),
            problem: None,
        };
        let record = Self::record(&ws, &entry, &obs, prior.as_ref(), false)?;
        let event = Event::new(
            ws.clone(),
            EventType::RepositoryRegistered,
            serde_json::json!({ "repository_id": id, "path": entry.path }),
        );
        store.upsert_repository(&record, Some(&event))?;

        // Commit point.
        layout.replace_config(&lock, &original, &new_text)?;
        drop(lock);
        debug_assert!(new_cfg.repositories.iter().any(|r| r.id == id.as_str()));
        tracing::info!(repository = %id, "repository registered");

        Ok(RegisteredRepository {
            repository: Self::view(&entry, obs, Some(&record)),
            warnings,
        })
    }

    #[tracing::instrument(name = "barnhouse.repository.unregister", skip_all, fields(id))]
    fn unregister(&self, layout: &WorkspaceLayout, id: &str) -> AppResult<RepositoryView> {
        let lock = layout.lock_config()?;
        let original = layout.read_config_text()?;
        let cfg = config::parse(&original, &layout.config_path())?;
        let ws = workspace_id(&cfg)?;
        let entry = cfg
            .repositories
            .iter()
            .find(|r| r.id == id)
            .cloned()
            .ok_or_else(|| {
                AppError::NotFound(barnhouse_shared::hints::unknown_repository(
                    id,
                    "is not registered",
                    cfg.repositories.iter().map(|r| r.id.as_str()),
                ))
            })?;
        let (new_text, _) = config::edit::remove_repository(&original, &layout.config_path(), id)?
            .ok_or_else(|| {
                AppError::NotFound(barnhouse_shared::hints::unknown_repository(
                    id,
                    "is not registered",
                    cfg.repositories.iter().map(|r| r.id.as_str()),
                ))
            })?;

        // Commit point first: config no longer lists the repository.
        layout.replace_config(&lock, &original, &new_text)?;
        drop(lock);

        let store = self.open(layout, &cfg, OpenMode::ExistingOnly)?;
        let rid = RepositoryId::new(id).map_err(|e| AppError::Internal(e.to_string()))?;
        let prior = store.get_repository(&rid)?;
        let obs = Observation {
            path: resolve_entry_path(layout, &entry),
            status: RepositoryStatus::Unregistered,
            git: None,
            problem: None,
        };
        let record = Self::record(&ws, &entry, &obs, prior.as_ref(), false)?;
        let event = Event::new(
            ws,
            EventType::RepositoryUnregistered,
            serde_json::json!({ "repository_id": id, "reason": "user_request" }),
        );
        store.upsert_repository(&record, Some(&event))?;
        tracing::info!(repository = %id, "repository unregistered");
        Ok(Self::view(&entry, obs, Some(&record)))
    }

    fn list(&self, layout: &WorkspaceLayout) -> AppResult<Vec<RepositoryView>> {
        let cfg = config::load(&layout.config_path())?;
        let ws = workspace_id(&cfg)?;
        let store = self.open(layout, &cfg, OpenMode::ExistingOnly)?;
        self.reconcile_removed(&store, &ws, &cfg)?;
        cfg.repositories
            .iter()
            .map(|entry| self.refresh_entry(layout, &store, &ws, entry))
            .collect()
    }

    fn status(&self, layout: &WorkspaceLayout, id: &str) -> AppResult<RepositoryView> {
        let cfg = config::load(&layout.config_path())?;
        let ws = workspace_id(&cfg)?;
        let entry = cfg
            .repositories
            .iter()
            .find(|r| r.id == id)
            .ok_or_else(|| {
                AppError::NotFound(barnhouse_shared::hints::unknown_repository(
                    id,
                    "is not registered",
                    cfg.repositories.iter().map(|r| r.id.as_str()),
                ))
            })?;
        let store = self.open(layout, &cfg, OpenMode::ExistingOnly)?;
        self.refresh_entry(layout, &store, &ws, entry)
    }

    fn checks(&self, layout: &WorkspaceLayout) -> Vec<Check> {
        use CheckStatus::{Fail, Pass, Warn};
        let mut checks = Vec::new();
        let Ok(cfg) = config::load(&layout.config_path()) else {
            return checks;
        };

        match self.git.version() {
            Ok(v) => checks.push(git_version_check(&v)),
            Err(e) => {
                let status = if cfg.repositories.is_empty() {
                    Warn
                } else {
                    Fail
                };
                checks.push(Check::new("git.available", status, e.to_string()));
                return checks;
            }
        }

        if cfg.repositories.is_empty() {
            checks.push(Check::new(
                "repositories.paths",
                Pass,
                "no repositories registered",
            ));
            return checks;
        }

        let resolved: Vec<(&RepositoryEntry, PathBuf)> = cfg
            .repositories
            .iter()
            .map(|e| (e, resolve_entry_path(layout, e)))
            .collect();

        let mut overlaps = Vec::new();
        for (i, (a, pa)) in resolved.iter().enumerate() {
            for (b, pb) in &resolved[i + 1..] {
                if let Some(how) = overlap(pa, pb) {
                    overlaps.push(format!("`{}` {how} `{}`", a.id, b.id));
                }
            }
        }
        if overlaps.is_empty() {
            checks.push(Check::new(
                "repositories.overlap",
                Pass,
                "no overlapping repositories",
            ));
        } else {
            checks.push(Check::new(
                "repositories.overlap",
                Fail,
                overlaps.join("; "),
            ));
        }

        let mut problems = Vec::new();
        for (entry, path) in &resolved {
            if !path.is_dir() {
                problems.push(format!("`{}`: {} does not exist", entry.id, path.display()));
                continue;
            }
            match self.git.discover_root(path) {
                Ok(root) if root == *path => {}
                Ok(root) => problems.push(format!(
                    "`{}`: not a repository root (inside {})",
                    entry.id,
                    root.display()
                )),
                Err(e) => problems.push(format!("`{}`: {e}", entry.id)),
            }
        }
        if problems.is_empty() {
            checks.push(Check::new(
                "repositories.paths",
                Pass,
                format!("{} repositories reachable", resolved.len()),
            ));
        } else {
            checks.push(Check::new("repositories.paths", Warn, problems.join("; ")));
        }

        let odd: Vec<String> = resolved
            .iter()
            .filter_map(|(e, _)| {
                unknown_languages_note(&e.languages).map(|n| format!("`{}`: {n}", e.id))
            })
            .collect();
        if !odd.is_empty() {
            checks.push(Check::new("repositories.languages", Warn, odd.join("; ")));
        }

        checks.push(self.untracked_cache_check(&resolved, UNTRACKED_CACHE_MIN_DIRECTORIES));

        let records = self
            .stores
            .open(&layout.database_path(&cfg), OpenMode::ReadOnlyAnySchema)
            .map_err(AppError::from)
            .and_then(|store| {
                let ws = workspace_id(&cfg)?;
                Ok(store.list_repositories(&ws)?)
            });
        match records {
            Ok(rows) => {
                let by_id: HashMap<&str, &Repository> =
                    rows.iter().map(|r| (r.id.as_str(), r)).collect();
                let unsynced: Vec<&str> = resolved
                    .iter()
                    .filter(|(e, p)| {
                        by_id.get(e.id.as_str()).is_none_or(|r| {
                            r.status == RepositoryStatus::Unregistered || r.path != *p
                        })
                    })
                    .map(|(e, _)| e.id.as_str())
                    .collect();
                if unsynced.is_empty() {
                    checks.push(Check::new(
                        "repositories.records",
                        Pass,
                        "database records match config.toml",
                    ));
                } else {
                    checks.push(Check::new(
                        "repositories.records",
                        Warn,
                        format!(
                            "records out of date for {}; run `barnhouse repo list` to refresh",
                            unsynced.join(", ")
                        ),
                    ));
                }
                let never: Vec<&str> = resolved
                    .iter()
                    .filter(|(e, _)| {
                        by_id
                            .get(e.id.as_str())
                            .is_none_or(|r| r.indexed_commit.is_none())
                    })
                    .map(|(e, _)| e.id.as_str())
                    .collect();
                if never.is_empty() {
                    checks.push(Check::new(
                        "index.coverage",
                        Pass,
                        "every repository has an index snapshot",
                    ));
                } else {
                    checks.push(Check::new(
                        "index.coverage",
                        Warn,
                        format!("never indexed: {}; run `barnhouse index`", never.join(", ")),
                    ));
                }
            }
            Err(e) => checks.push(Check::new("repositories.records", Fail, e.to_string())),
        }
        checks
    }
}

/// First Git version with `GIT_NO_LAZY_FETCH` (see the threat model).
const GIT_MIN_VERSION: (u32, u32) = (2, 45);

/// `(major, minor)` of `git --version` output such as
/// `git version 2.39.5 (Apple Git-154)` or `git version 2.45.0.windows.1`.
pub(crate) fn parse_git_version(text: &str) -> Option<(u32, u32)> {
    let token = text
        .trim()
        .strip_prefix("git version")?
        .split_whitespace()
        .next()?;
    let mut parts = token.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

/// `git.available`: passes with the version; warns when Git is older than
/// 2.45 (it never fails on the version).
pub(crate) fn git_version_check(version: &str) -> Check {
    let shown = barnhouse_shared::text::one_line(version);
    match parse_git_version(version) {
        Some(v) if v < GIT_MIN_VERSION => Check::new(
            "git.available",
            CheckStatus::Warn,
            format!(
                "{shown}; older than {}.{}: Barnhouse works, but lazy-fetch protection \
                 (GIT_NO_LAZY_FETCH) is off in partial clones; upgrade Git",
                GIT_MIN_VERSION.0, GIT_MIN_VERSION.1
            ),
        ),
        _ => Check::new("git.available", CheckStatus::Pass, shown.into_owned()),
    }
}

/// A note for language names that are not ones Barnhouse indexes. Such names are
/// still accepted (an existing config may use them) but match no files.
pub fn unknown_languages_note(names: &[String]) -> Option<String> {
    let unknown: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|n| Language::parse(n).is_none())
        .collect();
    if unknown.is_empty() {
        return None;
    }
    let known: Vec<&str> = Language::ALL.iter().map(Language::as_str).collect();
    Some(format!(
        "unknown language {} (known: {})",
        unknown
            .iter()
            .map(|n| format!("`{n}`"))
            .collect::<Vec<_>>()
            .join(", "),
        known.join(", ")
    ))
}

#[cfg(test)]
#[path = "repository_tests.rs"]
mod tests;
