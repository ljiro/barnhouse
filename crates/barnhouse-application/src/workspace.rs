//! Workspace service: initialize, inspect and validate workspaces.
//!
//! Repository registration/listing (`register_repository`,
//! `list_repositories`) arrives in M2 and will extend this trait.

use std::path::{Path, PathBuf};

use barnhouse_config::{self as config, Config};
use barnhouse_domain::ports::{
    OpenMode, RepositoryStore, SchemaStatus, StoreError, StoreHealth, StoreProvider, WorkspaceStore,
};
use barnhouse_domain::{Event, EventType, Workspace, WorkspaceId, WorkspaceName};
use barnhouse_shared::{Slug, Timestamp};
use barnhouse_workspace::{WorkspaceError, WorkspaceLayout};
use serde::Serialize;

use crate::error::{AppError, AppResult};

/// Request to initialize a workspace at `root`.
#[derive(Debug, Clone)]
pub struct InitializeWorkspace {
    /// Existing directory that becomes the workspace root.
    pub root: PathBuf,
    /// Workspace ID; derived from the directory name when absent.
    pub id: Option<String>,
    /// Display name; defaults to the directory name.
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct InitializedWorkspace {
    pub workspace: Workspace,
    pub config_path: PathBuf,
    pub database_path: PathBuf,
    /// Directories newly created by this call.
    pub created_paths: Vec<PathBuf>,
    /// True when a previous, interrupted initialization was completed.
    pub resumed: bool,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct WorkspaceOverview {
    pub workspace: Workspace,
    pub config_path: PathBuf,
    pub database_path: PathBuf,
    pub configured_repositories: usize,
    /// One entry per configured repository (no Git calls).
    pub repositories: Vec<RepositoryBrief>,
    pub schema: SchemaStatus,
    pub event_count: u64,
    pub warnings: Vec<String>,
}

/// A configured repository and whether it has been indexed, from stored
/// records only.
#[derive(Debug, Clone, Serialize)]
pub struct RepositoryBrief {
    pub id: String,
    /// Commit of the last complete index snapshot, if any.
    pub indexed_commit: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckStatus {
    Pass,
    Warn,
    Fail,
}

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    /// Stable check identifier, e.g. `config.valid`.
    pub id: String,
    pub status: CheckStatus,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ValidationReport {
    pub root: PathBuf,
    pub ok: bool,
    pub checks: Vec<Check>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_health: Option<StoreHealth>,
}

impl Check {
    pub fn new(id: impl Into<String>, status: CheckStatus, detail: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            status,
            detail: detail.into(),
        }
    }
}

impl ValidationReport {
    fn push(&mut self, id: &str, status: CheckStatus, detail: impl Into<String>) {
        self.add(Check::new(id, status, detail));
    }

    /// Append a check, updating `ok` when it fails.
    pub fn add(&mut self, check: Check) {
        if check.status == CheckStatus::Fail {
            self.ok = false;
        }
        self.checks.push(check);
    }

    /// Whether the configuration loaded successfully.
    pub fn config_ok(&self) -> bool {
        self.checks
            .iter()
            .any(|c| c.id == "config.valid" && c.status == CheckStatus::Pass)
    }
}

/// Workspace use cases shared by all adapters.
pub trait WorkspaceService {
    fn initialize(&self, request: InitializeWorkspace) -> AppResult<InitializedWorkspace>;
    fn overview(&self, layout: &WorkspaceLayout) -> AppResult<WorkspaceOverview>;
    /// Run health checks. Never modifies the workspace. Problems are reported
    /// in the returned report rather than as errors.
    fn validate(&self, layout: &WorkspaceLayout) -> ValidationReport;
    /// The effective (validated, defaults-applied) configuration.
    fn config(&self, layout: &WorkspaceLayout) -> AppResult<Config>;
}

/// [`WorkspaceService`] for local, embedded storage.
#[derive(Debug, Clone)]
pub struct LocalWorkspaceService<P> {
    stores: P,
}

impl<P: StoreProvider<Store: WorkspaceStore + RepositoryStore>> LocalWorkspaceService<P> {
    pub fn new(stores: P) -> Self {
        Self { stores }
    }
}

fn dir_name(root: &Path) -> Option<&str> {
    root.file_name().and_then(|n| n.to_str())
}

fn resolve_id(request: &InitializeWorkspace, root: &Path) -> AppResult<WorkspaceId> {
    match &request.id {
        Some(id) => WorkspaceId::new(id.clone())
            .map_err(|e| AppError::InvalidInput(format!("invalid workspace id `{id}`: {e}"))),
        None => Ok(WorkspaceId::from_slug(
            dir_name(root)
                .and_then(Slug::suggest_from)
                .unwrap_or_else(|| Slug::new("workspace").unwrap_or_else(|_| unreachable!())),
        )),
    }
}

fn resolve_name(
    request: &InitializeWorkspace,
    root: &Path,
    id: &WorkspaceId,
) -> AppResult<WorkspaceName> {
    let raw = request
        .name
        .clone()
        .or_else(|| dir_name(root).map(str::to_owned))
        .unwrap_or_else(|| id.to_string());
    WorkspaceName::new(raw)
        .map_err(|e| AppError::InvalidInput(format!("invalid workspace name: {e}")))
}

impl<P: StoreProvider<Store: WorkspaceStore + RepositoryStore>> LocalWorkspaceService<P> {
    fn load_config(&self, layout: &WorkspaceLayout) -> AppResult<Config> {
        Ok(config::load(&layout.config_path())?)
    }
}

impl<P: StoreProvider<Store: WorkspaceStore + RepositoryStore>> WorkspaceService
    for LocalWorkspaceService<P>
{
    #[tracing::instrument(name = "barnhouse.workspace.initialize", skip_all, fields(root = %request.root.display()))]
    fn initialize(&self, request: InitializeWorkspace) -> AppResult<InitializedWorkspace> {
        let layout = WorkspaceLayout::at(&request.root)?;
        if layout.is_initialized() {
            return Err(WorkspaceError::AlreadyInitialized {
                root: layout.root().to_owned(),
            }
            .into());
        }

        let id = resolve_id(&request, layout.root())?;
        let name = resolve_name(&request, layout.root(), &id)?;
        let cfg = Config::new(
            &Slug::new(id.as_str()).map_err(|e| AppError::Internal(e.to_string()))?,
            name.as_str(),
        );
        let diagnostics = cfg.validate();
        if !diagnostics.is_empty() {
            return Err(AppError::Internal(format!(
                "generated configuration failed validation: {diagnostics:?}"
            )));
        }
        // A new file starts with the editor directive (`config show` prints
        // `to_toml_string` alone: the directive is for the file, not for reading).
        let config_text = config::with_schema_directive(&config::to_toml_string(&cfg)?);
        let schema_text = config::schema_file_text(cfg.version)
            .ok_or_else(|| AppError::Internal("no schema for the generated version".into()))?;
        let config_json =
            serde_json::to_string(&cfg).map_err(|e| AppError::Internal(e.to_string()))?;

        let mut warnings = Vec::new();
        if let Some(parent) = layout.enclosing_workspace() {
            warnings.push(format!(
                "this directory is inside another Barnhouse workspace at {}; \
                 commands run here will use the nearest workspace",
                parent.display()
            ));
        }

        // 1. Directories (idempotent, symlink-escape checked).
        let created_paths = layout.create_dirs(&cfg)?;

        // 2. Database + workspace record (one transaction).
        let database_path = layout.database_path(&cfg);
        let store = self
            .stores
            .open(&database_path, OpenMode::CreateIfMissing)
            .map_err(|e| AppError::store_context("cannot open workspace database", e))?;
        let existing = store.list_workspaces()?;
        let resumed;
        let workspace = match existing.as_slice() {
            [] => {
                let now = Timestamp::now();
                let workspace = Workspace {
                    id: id.clone(),
                    name,
                    root_path: layout.root().to_owned(),
                    created_at: now,
                    updated_at: now,
                };
                let event = Event::new(
                    id.clone(),
                    EventType::WorkspaceInitialized,
                    serde_json::json!({ "config_version": config::CURRENT_VERSION }),
                );
                store.create_workspace(&workspace, &config_json, &event)?;
                resumed = false;
                workspace
            }
            [only] if only.id == id => {
                // A previous init created the record but did not finish
                // writing config.toml. Complete it without duplicating state.
                tracing::warn!(workspace = %id, "resuming interrupted initialization");
                resumed = true;
                only.clone()
            }
            others => {
                let ids: Vec<String> = others.iter().map(|w| w.id.to_string()).collect();
                return Err(AppError::AlreadyExists(format!(
                    "database {} already contains workspace(s) {} (expected `{id}`); \
                     rerun with --id {} to complete that initialization, or move the database aside",
                    database_path.display(),
                    ids.join(", "),
                    ids[0]
                )));
            }
        };

        // 3. The schema copy the directive points at, then config.toml last:
        // its presence marks the workspace initialized.
        layout.write_schema_file(&schema_text)?;
        let config_path = layout.write_config_new(&config_text)?;
        tracing::info!(workspace = %workspace.id, "workspace initialized");

        Ok(InitializedWorkspace {
            workspace,
            config_path,
            database_path,
            created_paths,
            resumed,
            warnings,
        })
    }

    fn overview(&self, layout: &WorkspaceLayout) -> AppResult<WorkspaceOverview> {
        let cfg = self.load_config(layout)?;
        let database_path = layout.database_path(&cfg);
        let store = self
            .stores
            .open(&database_path, OpenMode::ExistingOnly)
            .map_err(|e| {
                AppError::store_context(
                    "cannot open workspace database (run `barnhouse doctor`)",
                    e,
                )
            })?;
        let id = WorkspaceId::new(cfg.workspace.id.clone())
            .map_err(|e| AppError::Internal(e.to_string()))?;
        let workspace = store.get_workspace(&id)?.ok_or_else(|| {
            AppError::store_context(
                format!("workspace `{id}` from config.toml is missing from the database"),
                StoreError::Corrupt("workspace record missing".into()),
            )
        })?;
        let mut warnings: Vec<String> = cfg
            .warnings()
            .into_iter()
            .map(|d| format!("config.toml {d}"))
            .collect();
        if workspace.root_path != layout.root() {
            warnings.push(format!(
                "workspace was initialized at {} but is now at {}",
                workspace.root_path.display(),
                layout.root().display()
            ));
        }
        if workspace.name.as_str() != cfg.workspace.name.trim() {
            warnings.push(format!(
                "config.toml name `{}` differs from the recorded name `{}`",
                cfg.workspace.name, workspace.name
            ));
        }
        let records = store.list_repositories(&id)?;
        let repositories = cfg
            .repositories
            .iter()
            .map(|r| RepositoryBrief {
                id: r.id.clone(),
                indexed_commit: records
                    .iter()
                    .find(|rec| rec.id.as_str() == r.id)
                    .and_then(|rec| rec.indexed_commit.clone()),
            })
            .collect();
        Ok(WorkspaceOverview {
            configured_repositories: cfg.repositories.len(),
            repositories,
            schema: store.schema_status()?,
            event_count: store.count_events(&id)?,
            config_path: layout.config_path(),
            database_path,
            workspace,
            warnings,
        })
    }

    fn validate(&self, layout: &WorkspaceLayout) -> ValidationReport {
        use CheckStatus::{Fail, Pass, Warn};
        let mut report = ValidationReport {
            root: layout.root().to_owned(),
            ok: true,
            checks: Vec::new(),
            store_health: None,
        };

        let cfg = match self.load_config(layout) {
            Ok(cfg) => {
                report.push(
                    "config.valid",
                    Pass,
                    format!("{}", layout.config_path().display()),
                );
                let notes = cfg.warnings();
                if notes.is_empty() {
                    report.push(
                        "config.deprecations",
                        Pass,
                        "no deprecated or unused settings",
                    );
                } else {
                    let list: Vec<String> = notes.iter().map(ToString::to_string).collect();
                    let mut message = list.join("; ");
                    if !cfg.legacy_keys().is_empty() {
                        message.push_str(
                            "; `barnhouse config migrate` drops the removed keys (configuration version 2)",
                        );
                    }
                    report.push("config.deprecations", Warn, message);
                }
                cfg
            }
            Err(e) => {
                report.push("config.valid", Fail, e.to_string());
                return report;
            }
        };

        let missing = layout.missing_dirs(&cfg);
        if missing.is_empty() {
            report.push(
                "layout.directories",
                Pass,
                "all workspace directories present",
            );
        } else {
            let list: Vec<String> = missing.iter().map(|p| p.display().to_string()).collect();
            report.push(
                "layout.directories",
                Warn,
                format!("missing: {}", list.join(", ")),
            );
        }
        match layout.ensure_within_root(&layout.state_dir()) {
            Ok(_) => report.push(
                "layout.contained",
                Pass,
                "state directory is inside the workspace",
            ),
            Err(e) => report.push("layout.contained", Fail, e.to_string()),
        }

        let db = layout.database_path(&cfg);
        let store = match self.stores.open(&db, OpenMode::ReadOnlyAnySchema) {
            Ok(s) => {
                report.push("database.open", Pass, db.display().to_string());
                s
            }
            Err(e) => {
                report.push("database.open", Fail, e.to_string());
                return report;
            }
        };

        match store.schema_status() {
            Ok(s) if s.current_version == s.latest_version => report.push(
                "database.schema",
                Pass,
                format!("schema version {}", s.current_version),
            ),
            Ok(s) => report.push(
                "database.schema",
                Warn,
                format!(
                    "schema version {} of {}; pending migrations apply on the next write command",
                    s.current_version, s.latest_version
                ),
            ),
            Err(e) => report.push("database.schema", Fail, e.to_string()),
        }

        match store.health() {
            Ok(h) => {
                if h.integrity_errors.is_empty() {
                    report.push("database.integrity", Pass, "integrity check ok");
                } else {
                    report.push("database.integrity", Fail, h.integrity_errors.join("; "));
                }
                if h.foreign_key_violations == 0 {
                    report.push("database.foreign_keys", Pass, "no foreign key violations");
                } else {
                    report.push(
                        "database.foreign_keys",
                        Fail,
                        format!("{} foreign key violation(s)", h.foreign_key_violations),
                    );
                }
                if h.fts5_available {
                    report.push("database.fts5", Pass, "full-text search available");
                } else {
                    report.push("database.fts5", Warn, "SQLite build lacks FTS5");
                }
                report.store_health = Some(h);
            }
            Err(e) => report.push("database.integrity", Fail, e.to_string()),
        }

        match WorkspaceId::new(cfg.workspace.id.clone()) {
            Ok(id) => match store.get_workspace(&id) {
                Ok(Some(ws)) if ws.root_path == layout.root() => {
                    report.push(
                        "workspace.record",
                        Pass,
                        format!("workspace `{id}` recorded"),
                    );
                }
                Ok(Some(ws)) => report.push(
                    "workspace.record",
                    Warn,
                    format!(
                        "workspace `{id}` was initialized at {}; it now lives at {}",
                        ws.root_path.display(),
                        layout.root().display()
                    ),
                ),
                Ok(None) => report.push(
                    "workspace.record",
                    Fail,
                    format!("workspace `{id}` from config.toml is missing from the database"),
                ),
                Err(e) => report.push("workspace.record", Fail, e.to_string()),
            },
            Err(e) => report.push("workspace.record", Fail, e.to_string()),
        }

        report
    }

    fn config(&self, layout: &WorkspaceLayout) -> AppResult<Config> {
        self.load_config(layout)
    }
}

#[cfg(test)]
mod tests;
