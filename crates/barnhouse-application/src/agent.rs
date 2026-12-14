//! Work continuity: tasks, checkpoints, recovery briefs, agent sessions and
//! the agent-agnostic event intake used by hook adapters. Shared by the CLI,
//! MCP and hooks.
//!
//! Records hold identifiers, paths, Git state and short summaries written by
//! people or agents — never transcripts, prompts, file contents or
//! credentials. Nothing here runs a model.

use std::path::{Path, PathBuf};

use barnhouse_config::{self as config, Config};
use barnhouse_domain::activity::{ActivityKind, ActivitySource};
use barnhouse_domain::agent::{
    AgentEvent, AgentEventBody, AgentSession, Checkpoint, FileChange, MAX_NEXT_STEPS,
    MAX_STEP_CHARS, MAX_TEXT_CHARS, MAX_TITLE_CHARS, RecoveryBrief, RepositoryDrift,
    RepositoryState, SESSION_EXPIRED, SESSION_IDLE_DAYS, SessionStatus, Task, TaskMemory,
    TaskStatus, text_problems,
};
use barnhouse_domain::memory::{Actor, MemoryQuery, MemoryScope, MemoryStatus};
use barnhouse_domain::ports::{
    AgentStore, FileChangeFilter, GitInspector, OpenMode, RepositoryStore, StoreProvider,
};
use barnhouse_domain::{Event, EventType, RepositoryId, WorkspaceId};
use barnhouse_shared::{Timestamp, Uid};
use barnhouse_workspace::WorkspaceLayout;
use serde::Serialize;

use crate::activity::ActivityInput;
use crate::error::{AppError, AppResult};
use crate::memory::{LocalMemoryService, MemoryService};
use crate::repository::resolve_entry_path;

/// Repository ids named in the orientation before "and N more".
const ORIENTATION_IDS: usize = 12;

/// The two-line session orientation: (repository id, indexed) pairs and the
/// lookup tool names. Ids are configuration text, so each is made one line.
pub fn render_orientation(repositories: &[(&str, bool)]) -> String {
    use crate::edit_context::one_line;
    let n = repositories.len();
    let mut ids: Vec<String> = repositories
        .iter()
        .take(ORIENTATION_IDS)
        .map(|(id, _)| one_line(id).into_owned())
        .collect();
    if n > ORIENTATION_IDS {
        ids.push(format!("and {} more", n - ORIENTATION_IDS));
    }
    let mut out = format!(
        "Barnhouse indexes {n} {}: {}",
        if n == 1 { "repository" } else { "repositories" },
        ids.join(", ")
    );
    let pending: Vec<String> = repositories
        .iter()
        .filter(|(_, indexed)| !indexed)
        .take(ORIENTATION_IDS)
        .map(|(id, _)| one_line(id).into_owned())
        .collect();
    if !pending.is_empty() {
        out.push_str(&format!(" (not yet indexed: {})", pending.join(", ")));
    }
    out.push_str(
        ".\nMCP tools: barnhouse_context_compile (task context), barnhouse_search (symbols, paths), \
         barnhouse_trace (callers, imports, impact), barnhouse_file_context (before editing a file).",
    );
    out
}

/// Changed files listed in a recovery brief.
pub const BRIEF_FILES: usize = 50;
/// Repositories whose Git state a checkpoint records.
const MAX_CHECKPOINT_REPOSITORIES: usize = 20;
const MAX_LIST: u32 = 200;

#[derive(Debug, Clone, Default)]
pub struct NewTask {
    pub title: String,
    pub description: Option<String>,
    pub repositories: Vec<String>,
    /// Mark in progress and focus it.
    pub start: bool,
}

/// `None` keeps the current value.
#[derive(Debug, Clone, Default)]
pub struct TaskChanges {
    pub title: Option<String>,
    pub description: Option<String>,
    pub status: Option<TaskStatus>,
    pub outcome: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskDetail {
    pub task: Task,
    pub focused: bool,
    /// Newest first (at most 10).
    pub checkpoints: Vec<Checkpoint>,
    pub checkpoint_count: u32,
    /// Most recently seen first (at most 20).
    pub sessions: Vec<AgentSession>,
    /// Most recent first (at most 100).
    pub file_changes: Vec<FileChange>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskList {
    pub items: Vec<Task>,
    pub focused_task_id: Option<Uid>,
}

#[derive(Debug, Clone, Serialize)]
pub struct IngestOutcome {
    pub event_type: &'static str,
    pub session: AgentSession,
    /// `repo:path` of recorded file changes or reads.
    pub recorded: Vec<String>,
    /// Paths outside registered repositories (or inside `.git`), not recorded.
    pub ignored: u32,
    /// For `SESSION_STARTED` with a focused task: what to resume.
    pub brief: Option<RecoveryBrief>,
    /// Re-indexing of the edited files (`FILES_MODIFIED` with
    /// `indexing.auto_refresh`), filled in by the adapter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index_refresh: Option<crate::index::RefreshReport>,
}

pub trait AgentService {
    fn create_task(&self, layout: &WorkspaceLayout, actor: &Actor, new: NewTask)
    -> AppResult<Task>;
    fn update_task(
        &self,
        layout: &WorkspaceLayout,
        actor: &Actor,
        reference: &str,
        changes: TaskChanges,
    ) -> AppResult<Task>;
    /// Mark in progress and focus: new agent work is attributed to it.
    fn start_task(
        &self,
        layout: &WorkspaceLayout,
        actor: &Actor,
        reference: &str,
    ) -> AppResult<Task>;
    /// `None` means the focused task.
    fn get_task(&self, layout: &WorkspaceLayout, reference: Option<&str>) -> AppResult<TaskDetail>;
    /// Empty `statuses` means open, in progress and blocked.
    fn list_tasks(
        &self,
        layout: &WorkspaceLayout,
        statuses: &[TaskStatus],
        limit: u32,
    ) -> AppResult<TaskList>;
    /// Record a checkpoint with the current Git state of the task's
    /// repositories. `None` means the focused task.
    fn checkpoint(
        &self,
        layout: &WorkspaceLayout,
        actor: &Actor,
        reference: Option<&str>,
        summary: &str,
        next_steps: &[String],
    ) -> AppResult<Checkpoint>;
    /// What to resume: latest checkpoint, changes since, Git drift, memories.
    fn recover(
        &self,
        layout: &WorkspaceLayout,
        reference: Option<&str>,
    ) -> AppResult<RecoveryBrief>;
    /// Orientation for a session that starts with no focused task: the
    /// registered repositories (ids; those not yet indexed flagged) and the
    /// lookup tool names. `None` when `[context] session_orientation` is
    /// off or no repository is registered. Reads configuration and the
    /// database only: no Git calls, no repository scans.
    fn orientation(&self, layout: &WorkspaceLayout) -> AppResult<Option<String>>;
    /// Accept one agent event (see `AgentEvent`).
    fn ingest(&self, layout: &WorkspaceLayout, event: AgentEvent) -> AppResult<IngestOutcome>;
    fn sessions(
        &self,
        layout: &WorkspaceLayout,
        active_only: bool,
        limit: u32,
    ) -> AppResult<Vec<AgentSession>>;
    /// Remember the client process ids running a known session (from its
    /// hooks), so an MCP server started by the same client can find it.
    /// Unknown sessions are ignored.
    fn note_client_processes(
        &self,
        layout: &WorkspaceLayout,
        client_kind: &str,
        external_session: &str,
        pids: &[u32],
    ) -> AppResult<()>;
    /// Reactivate a session that expired while idle, for hook events that do
    /// not otherwise record the session. Writes only if it had expired.
    fn reactivate_session(
        &self,
        layout: &WorkspaceLayout,
        client_kind: &str,
        external_session: &str,
    ) -> AppResult<()>;
    /// The open session whose client is process `pid` (most recent first).
    fn session_for_process(
        &self,
        layout: &WorkspaceLayout,
        pid: u32,
    ) -> AppResult<Option<AgentSession>>;
}

#[derive(Debug, Clone)]
pub struct LocalAgentService<P, G> {
    stores: P,
    git: G,
}

impl<P: StoreProvider<Store: crate::stores::AgentStores> + Clone, G: GitInspector>
    LocalAgentService<P, G>
{
    pub fn new(stores: P, git: G) -> Self {
        Self { stores, git }
    }
}

/// The error for a task reference matching several tasks: their ids and
/// (flattened, cut) titles.
fn ambiguous_task_ref<S: AgentStore>(store: &S, r: &str, ids: &[Uid]) -> AppError {
    AppError::InvalidInput(format!(
        "`{r}` is ambiguous: {}",
        ids.iter()
            .map(|id| {
                let title = store
                    .get_task(id)
                    .ok()
                    .flatten()
                    .map(|t| {
                        let flat = crate::edit_context::one_line(&t.title);
                        let cut: String = flat.chars().take(60).collect();
                        format!(" ({cut})")
                    })
                    .unwrap_or_default();
                format!("{id}{title}")
            })
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

/// A context request's `task_ref` as the full task id when it is a unique id
/// suffix (6+ characters; one indexed lookup). A reference matching no task
/// is kept as given (it may name something outside the task table); an
/// ambiguous one is an error.
pub(crate) fn resolve_task_ref<S: AgentStore>(store: &S, r: String) -> AppResult<String> {
    let ids = store
        .find_task_ids(&r)
        .map_err(|e| AppError::store_context("task lookup failed", e))?;
    match ids.as_slice() {
        [one] => Ok(one.to_string()),
        [] => Ok(r),
        many => Err(ambiguous_task_ref(store, r.trim(), many)),
    }
}

fn check(problems: Vec<String>) -> AppResult<()> {
    if problems.is_empty() {
        Ok(())
    } else {
        Err(AppError::InvalidInput(problems.join("; ")))
    }
}

fn short(id: &Uid) -> String {
    let s = id.to_string();
    s[s.len() - 8..].to_owned()
}

fn non_empty(s: Option<String>) -> Option<String> {
    s.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

/// Canonical roots of registered repositories.
pub(crate) fn repository_roots(
    layout: &WorkspaceLayout,
    cfg: &Config,
) -> Vec<(RepositoryId, PathBuf)> {
    cfg.repositories
        .iter()
        .filter_map(|e| {
            Some((
                RepositoryId::new(&e.id).ok()?,
                resolve_entry_path(layout, e),
            ))
        })
        .collect()
}

/// Audit event for a session transition: identifiers only.
fn session_event(
    ws: &WorkspaceId,
    session: &AgentSession,
    kind: EventType,
    detail: serde_json::Value,
) -> Event {
    let mut e = Event::new(
        ws.clone(),
        kind,
        serde_json::json!({ "session_id": session.id, "client": session.client.kind, "detail": detail }),
    );
    e.task_id = session.task_id.map(|t| t.to_string());
    e
}

/// Canonicalize a possibly deleted file through its nearest existing parent.
fn canonical(path: &Path) -> Option<PathBuf> {
    if let Ok(p) = std::fs::canonicalize(path) {
        return Some(p);
    }
    let parent = std::fs::canonicalize(path.parent()?).ok()?;
    Some(parent.join(path.file_name()?))
}

/// A relative path with `/` between components, whatever the platform's
/// separator is.
fn slashed(path: &Path) -> Option<String> {
    let parts: Option<Vec<&str>> = path.components().map(|c| c.as_os_str().to_str()).collect();
    Some(parts?.join("/"))
}

/// `repo` or `repo:dir` for a directory inside a registered repository.
fn locate_dir(raw: &str, roots: &[(RepositoryId, PathBuf)]) -> Option<String> {
    let path = Path::new(raw);
    if path.is_absolute() {
        let abs = std::fs::canonicalize(path).ok()?;
        if let Some((id, _)) = roots.iter().find(|(_, root)| *root == abs) {
            return Some(id.to_string());
        }
    }
    locate(raw, roots).map(|(id, rel)| format!("{id}:{rel}"))
}

/// Map a reported path to a registered repository and a relative path.
pub(crate) fn locate(
    raw: &str,
    roots: &[(RepositoryId, PathBuf)],
) -> Option<(RepositoryId, String)> {
    let relative_ok = |p: &str| {
        !p.is_empty()
            && !p.starts_with('/')
            && !p.contains('\\')
            && !p.split('/').any(|s| s == ".." || s == ".git")
    };
    let path = Path::new(raw);
    if path.is_absolute() {
        let abs = canonical(path)?;
        let (id, root) = roots
            .iter()
            .filter(|(_, root)| abs.starts_with(root))
            .max_by_key(|(_, root)| root.as_os_str().len())?;
        let rel = slashed(abs.strip_prefix(root).ok()?)?;
        return relative_ok(&rel).then(|| (id.clone(), rel));
    }
    let (repo, rel) = raw.split_once(':')?;
    let id = roots.iter().find(|(id, _)| id.as_str() == repo)?.0.clone();
    relative_ok(rel).then(|| (id, rel.to_owned()))
}

impl<P: StoreProvider<Store: crate::stores::AgentStores> + Clone, G: GitInspector>
    LocalAgentService<P, G>
{
    fn open(
        &self,
        layout: &WorkspaceLayout,
        write: bool,
    ) -> AppResult<(Config, WorkspaceId, P::Store)> {
        let cfg = config::load(&layout.config_path())?;
        let ws = WorkspaceId::new(cfg.workspace.id.clone())
            .map_err(|e| AppError::Internal(e.to_string()))?;
        let mode = if write {
            OpenMode::ExistingOnly
        } else {
            OpenMode::ReadOnly
        };
        let store = self
            .stores
            .open(&layout.database_path(&cfg), mode)
            .map_err(|e| {
                AppError::store_context(
                    "cannot open workspace database (run `barnhouse doctor`)",
                    e,
                )
            })?;
        Ok((cfg, ws, store))
    }

    /// A full id, the last 6+ characters, or `None` for the focused task.
    fn resolve(store: &P::Store, ws: &WorkspaceId, reference: Option<&str>) -> AppResult<Task> {
        let id = match reference.map(str::trim).filter(|r| !r.is_empty()) {
            None => store
                .focus(ws)
                .map_err(|e| AppError::store_context("task lookup failed", e))?
                .ok_or_else(|| {
                    AppError::NotFound(
                        "no task is focused; give a task id or start one (barnhouse_task_update with start, CLI: `barnhouse task start`)"
                            .into(),
                    )
                })?,
            Some(r) => {
                let ids = store
                    .find_task_ids(r)
                    .map_err(|e| AppError::store_context("task lookup failed", e))?;
                match ids.as_slice() {
                    [one] => *one,
                    [] => {
                        return Err(AppError::NotFound(format!(
                            "no task matches `{r}` (use a full id or at least its last 6 characters); barnhouse_task_list shows ids"
                        )));
                    }
                    many => return Err(ambiguous_task_ref(store, r, many)),
                }
            }
        };
        store
            .get_task(&id)
            .map_err(|e| AppError::store_context("task lookup failed", e))?
            .ok_or_else(|| AppError::NotFound(format!("task {id} not found")))
    }

    fn task_event(ws: &WorkspaceId, kind: EventType, task: &Task, actor: &Actor) -> Event {
        let mut e = Event::new(
            ws.clone(),
            kind,
            serde_json::json!({ "task_id": task.id, "status": task.status, "actor": actor.to_string() }),
        );
        e.task_id = Some(task.id.to_string());
        e
    }

    fn repository_state(&self, id: &RepositoryId, root: &Path) -> RepositoryState {
        match self.git.inspect(root) {
            Ok(s) => RepositoryState {
                repository_id: id.clone(),
                branch: s.branch,
                head_commit: s.head_commit,
                changes: s.changes,
                error: None,
            },
            Err(e) => RepositoryState {
                repository_id: id.clone(),
                branch: None,
                head_commit: None,
                changes: Default::default(),
                error: Some(e.to_string()),
            },
        }
    }

    /// The task's repositories, or every registered one when it names none.
    fn task_roots(
        layout: &WorkspaceLayout,
        cfg: &Config,
        task: &Task,
    ) -> Vec<(RepositoryId, PathBuf)> {
        let roots = repository_roots(layout, cfg);
        let mut out: Vec<_> = if task.repositories.is_empty() {
            roots
        } else {
            roots
                .into_iter()
                .filter(|(id, _)| task.repositories.contains(id))
                .collect()
        };
        out.truncate(MAX_CHECKPOINT_REPOSITORIES);
        out
    }

    fn validate_repositories(cfg: &Config, raw: &[String]) -> AppResult<Vec<RepositoryId>> {
        let mut out = Vec::new();
        for r in raw {
            if !cfg.repositories.iter().any(|e| e.id == *r) {
                return Err(AppError::NotFound(
                    barnhouse_shared::hints::unknown_repository(
                        r,
                        "is not registered",
                        cfg.repositories.iter().map(|e| e.id.as_str()),
                    ),
                ));
            }
            let id = RepositoryId::new(r)
                .map_err(|e| AppError::InvalidInput(format!("invalid repository `{r}`: {e}")))?;
            if !out.contains(&id) {
                out.push(id);
            }
        }
        Ok(out)
    }

    fn brief(
        &self,
        layout: &WorkspaceLayout,
        cfg: &Config,
        ws: &WorkspaceId,
        store: &P::Store,
        task: Task,
    ) -> AppResult<RecoveryBrief> {
        let err = |e| AppError::store_context("recovery failed", e);
        let focused = store.focus(ws).map_err(err)? == Some(task.id);
        let latest = store.list_checkpoints(&task.id, 1).map_err(err)?.pop();
        let checkpoint_count = store.count_checkpoints(&task.id).map_err(err)?;
        let mut changed_files = store
            .list_file_changes(&FileChangeFilter {
                task_id: Some(task.id),
                session_id: None,
                since: latest.as_ref().map(|c| c.created_at),
                limit: BRIEF_FILES as u32 + 1,
            })
            .map_err(err)?;
        let changed_files_truncated = changed_files.len() > BRIEF_FILES;
        changed_files.truncate(BRIEF_FILES);
        let repositories = Self::task_roots(layout, cfg, &task)
            .into_iter()
            .map(|(id, root)| {
                let now = self.repository_state(&id, &root);
                let at_checkpoint = latest
                    .as_ref()
                    .and_then(|c| c.repositories.iter().find(|r| r.repository_id == id))
                    .cloned();
                let head_moved = at_checkpoint
                    .as_ref()
                    .is_some_and(|c| c.head_commit != now.head_commit);
                RepositoryDrift {
                    repository_id: id,
                    at_checkpoint,
                    now,
                    head_moved,
                }
            })
            .collect();
        Ok(RecoveryBrief {
            memories: self.task_memories(layout, &task)?,
            focused,
            latest_checkpoint: latest,
            checkpoint_count,
            changed_files,
            changed_files_truncated,
            repositories,
            generated_at: Timestamp::now(),
            task,
        })
    }

    /// Approved and proposed memories scoped to this task (scope `task`
    /// with the task id).
    fn task_memories(&self, layout: &WorkspaceLayout, task: &Task) -> AppResult<Vec<TaskMemory>> {
        let list = LocalMemoryService::new(self.stores.clone()).search(
            layout,
            MemoryQuery {
                text: None,
                statuses: vec![MemoryStatus::Approved, MemoryStatus::Proposed],
                types: Vec::new(),
                categories: Vec::new(),
                scope_kinds: vec!["task".into()],
                repositories: Vec::new(),
                limit: 200,
                offset: 0,
                ..MemoryQuery::default()
            },
            None,
        )?;
        let id = task.id.to_string();
        Ok(list
            .items
            .into_iter()
            .filter(|m| matches!(&m.scope, MemoryScope::Task { task } if *task == id))
            .take(10)
            .map(|m| TaskMemory {
                id: m.id,
                title: m.title,
                memory_type: m.memory_type.to_string(),
                status: m.status.to_string(),
            })
            .collect())
    }
}

impl<P: StoreProvider<Store: crate::stores::AgentStores> + Clone, G: GitInspector> AgentService
    for LocalAgentService<P, G>
{
    fn create_task(
        &self,
        layout: &WorkspaceLayout,
        actor: &Actor,
        new: NewTask,
    ) -> AppResult<Task> {
        let title = new.title.trim().to_owned();
        let description = non_empty(new.description);
        let mut problems = text_problems("title", &title, MAX_TITLE_CHARS, true);
        if let Some(d) = &description {
            problems.extend(text_problems("description", d, MAX_TEXT_CHARS, false));
        }
        check(problems)?;
        let (cfg, ws, store) = self.open(layout, true)?;
        let now = Timestamp::now();
        let task = Task {
            id: Uid::new(),
            workspace_id: ws.clone(),
            title,
            description,
            status: if new.start {
                TaskStatus::InProgress
            } else {
                TaskStatus::Open
            },
            outcome: None,
            repositories: Self::validate_repositories(&cfg, &new.repositories)?,
            created_by: actor.clone(),
            created_at: now,
            updated_at: now,
            completed_at: None,
        };
        store
            .insert_task(
                &task,
                &Self::task_event(&ws, EventType::TaskCreated, &task, actor),
            )
            .map_err(|e| AppError::store_context("cannot create task", e))?;
        if new.start {
            store
                .set_focus(&ws, Some(&task.id), now)
                .map_err(|e| AppError::store_context("cannot focus task", e))?;
        }
        Ok(task)
    }

    fn update_task(
        &self,
        layout: &WorkspaceLayout,
        actor: &Actor,
        reference: &str,
        changes: TaskChanges,
    ) -> AppResult<Task> {
        let mut problems = Vec::new();
        if let Some(t) = &changes.title {
            problems.extend(text_problems("title", t.trim(), MAX_TITLE_CHARS, true));
        }
        for (field, value) in [
            ("description", &changes.description),
            ("outcome", &changes.outcome),
        ] {
            if let Some(v) = value {
                problems.extend(text_problems(field, v, MAX_TEXT_CHARS, false));
            }
        }
        check(problems)?;
        let (_, ws, store) = self.open(layout, true)?;
        let mut task = Self::resolve(&store, &ws, Some(reference))?;
        let now = Timestamp::now();
        if let Some(t) = changes.title {
            task.title = t.trim().to_owned();
        }
        if let Some(d) = changes.description {
            task.description = non_empty(Some(d));
        }
        if let Some(o) = changes.outcome {
            task.outcome = non_empty(Some(o));
        }
        if let Some(s) = changes.status {
            task.completed_at = if s.is_closed() {
                task.completed_at.or(Some(now))
            } else {
                None
            };
            task.status = s;
        }
        task.updated_at = now;
        store
            .update_task(
                &task,
                &Self::task_event(&ws, EventType::TaskUpdated, &task, actor),
            )
            .map_err(|e| AppError::store_context("cannot update task", e))?;
        if task.status.is_closed()
            && store
                .focus(&ws)
                .map_err(|e| AppError::store_context("focus", e))?
                == Some(task.id)
        {
            store
                .set_focus(&ws, None, now)
                .map_err(|e| AppError::store_context("cannot clear focus", e))?;
        }
        Ok(task)
    }

    fn start_task(
        &self,
        layout: &WorkspaceLayout,
        actor: &Actor,
        reference: &str,
    ) -> AppResult<Task> {
        let (_, ws, store) = self.open(layout, true)?;
        let mut task = Self::resolve(&store, &ws, Some(reference))?;
        if task.status.is_closed() {
            return Err(AppError::InvalidInput(format!(
                "task {} is {}; reopen it first (status open)",
                short(&task.id),
                task.status
            )));
        }
        let now = Timestamp::now();
        if task.status != TaskStatus::InProgress {
            task.status = TaskStatus::InProgress;
            task.updated_at = now;
            store
                .update_task(
                    &task,
                    &Self::task_event(&ws, EventType::TaskUpdated, &task, actor),
                )
                .map_err(|e| AppError::store_context("cannot start task", e))?;
        }
        store
            .set_focus(&ws, Some(&task.id), now)
            .map_err(|e| AppError::store_context("cannot focus task", e))?;
        Ok(task)
    }

    fn get_task(&self, layout: &WorkspaceLayout, reference: Option<&str>) -> AppResult<TaskDetail> {
        let (_, ws, store) = self.open(layout, false)?;
        let task = Self::resolve(&store, &ws, reference)?;
        let err = |e| AppError::store_context("task lookup failed", e);
        Ok(TaskDetail {
            focused: store.focus(&ws).map_err(err)? == Some(task.id),
            checkpoints: store.list_checkpoints(&task.id, 10).map_err(err)?,
            checkpoint_count: store.count_checkpoints(&task.id).map_err(err)?,
            sessions: store
                .list_sessions(&ws, false, Some(&task.id), 20)
                .map_err(err)?,
            file_changes: store
                .list_file_changes(&FileChangeFilter {
                    task_id: Some(task.id),
                    limit: 100,
                    ..FileChangeFilter::default()
                })
                .map_err(err)?,
            task,
        })
    }

    fn list_tasks(
        &self,
        layout: &WorkspaceLayout,
        statuses: &[TaskStatus],
        limit: u32,
    ) -> AppResult<TaskList> {
        if limit == 0 || limit > MAX_LIST {
            return Err(AppError::InvalidInput(format!(
                "limit must be between 1 and {MAX_LIST}"
            )));
        }
        let (_, ws, store) = self.open(layout, false)?;
        let statuses = if statuses.is_empty() {
            vec![
                TaskStatus::Open,
                TaskStatus::InProgress,
                TaskStatus::Blocked,
            ]
        } else {
            statuses.to_vec()
        };
        let err = |e| AppError::store_context("task list failed", e);
        Ok(TaskList {
            items: store.list_tasks(&ws, &statuses, limit).map_err(err)?,
            focused_task_id: store.focus(&ws).map_err(err)?,
        })
    }

    fn checkpoint(
        &self,
        layout: &WorkspaceLayout,
        actor: &Actor,
        reference: Option<&str>,
        summary: &str,
        next_steps: &[String],
    ) -> AppResult<Checkpoint> {
        let summary = summary.trim().to_owned();
        let next_steps: Vec<String> = next_steps
            .iter()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect();
        let mut problems = text_problems("summary", &summary, MAX_TEXT_CHARS, true);
        if next_steps.len() > MAX_NEXT_STEPS {
            problems.push(format!("at most {MAX_NEXT_STEPS} next steps"));
        }
        for s in &next_steps {
            problems.extend(text_problems("next step", s, MAX_STEP_CHARS, true));
        }
        check(problems)?;
        let (cfg, ws, store) = self.open(layout, true)?;
        let task = Self::resolve(&store, &ws, reference)?;
        let repositories = Self::task_roots(layout, &cfg, &task)
            .into_iter()
            .map(|(id, root)| self.repository_state(&id, &root))
            .collect();
        let checkpoint = Checkpoint {
            id: Uid::new(),
            task_id: task.id,
            session_id: None,
            summary,
            next_steps,
            repositories,
            created_by: actor.clone(),
            created_at: Timestamp::now(),
        };
        let mut event = Event::new(
            ws,
            EventType::TaskCheckpointed,
            serde_json::json!({ "task_id": task.id, "checkpoint_id": checkpoint.id, "actor": actor.to_string() }),
        );
        event.task_id = Some(task.id.to_string());
        store
            .insert_checkpoint(&checkpoint, &event)
            .map_err(|e| AppError::store_context("cannot record checkpoint", e))?;
        Ok(checkpoint)
    }

    fn recover(
        &self,
        layout: &WorkspaceLayout,
        reference: Option<&str>,
    ) -> AppResult<RecoveryBrief> {
        let (cfg, ws, store) = self.open(layout, false)?;
        let task = Self::resolve(&store, &ws, reference)?;
        self.brief(layout, &cfg, &ws, &store, task)
    }

    fn orientation(&self, layout: &WorkspaceLayout) -> AppResult<Option<String>> {
        let (cfg, ws, store) = self.open(layout, false)?;
        if !cfg.context.clone().unwrap_or_default().session_orientation
            || cfg.repositories.is_empty()
        {
            return Ok(None);
        }
        let indexed: std::collections::HashSet<String> = store
            .list_repositories(&ws)
            .map_err(|e| AppError::store_context("cannot list repositories", e))?
            .into_iter()
            .filter(|r| r.indexed_commit.is_some())
            .map(|r| r.id.to_string())
            .collect();
        let repositories: Vec<(&str, bool)> = cfg
            .repositories
            .iter()
            .map(|e| (e.id.as_str(), indexed.contains(&e.id)))
            .collect();
        Ok(Some(render_orientation(&repositories)))
    }

    fn ingest(&self, layout: &WorkspaceLayout, event: AgentEvent) -> AppResult<IngestOutcome> {
        check(event.problems())?;
        let (cfg, ws, store) = self.open(layout, true)?;
        let err = |e| AppError::store_context("cannot record agent event", e);
        let at = event.occurred_at.unwrap_or_else(Timestamp::now);
        let focus = store.focus(&ws).map_err(err)?;
        // One transaction for everything the hook records, because hooks of
        // one session run concurrently (reads in the background): only the
        // session start and end write the status. Work is attributed to the
        // task focused when it is reported. The plan below only reads; the
        // writes land together in `apply_hook`.
        let seen = AgentSession {
            id: Uid::new(),
            workspace_id: ws.clone(),
            client: event.client.clone(),
            external_id: event.session_id.clone(),
            task_id: focus,
            status: SessionStatus::Active,
            start_source: None,
            end_reason: None,
            started_at: at,
            last_seen_at: at,
            ended_at: None,
        };
        let event_type = event.event_type();
        let limits = cfg.activity.unwrap_or_default();
        let (session, (recorded, ignored, brief)) =
            crate::activity::apply_hook(&store, &seen, |mut writes| {
                let mut session = writes.expected.clone();
                let mut recorded = Vec::new();
                let mut ignored = 0;
                let mut brief = None;
                let mut activity: Vec<ActivityInput> = Vec::new();
                let actor = event.client.kind.clone();
                let entry = |kind: ActivityKind, session: &AgentSession| {
                    let mut i = ActivityInput::new(ActivitySource::Hook, kind, actor.clone());
                    i.session_id = Some(session.id);
                    i.occurred_at = Some(at);
                    i
                };
                match &event.body {
                    AgentEventBody::SessionStarted { source } => {
                        session.status = SessionStatus::Active;
                        session.start_source.clone_from(source);
                        session.end_reason = None;
                        session.ended_at = None;
                        writes.events.push(session_event(
                            &ws,
                            &session,
                            EventType::AgentSessionStarted,
                            serde_json::json!({ "source": source }),
                        ));
                        // Once per session start, never per edit.
                        let now = Timestamp::now();
                        writes.expire_idle =
                            Some((ws.clone(), now.minus_days(SESSION_IDLE_DAYS), now));
                        // Compaction summarises earlier context away: memories
                        // given before it may be gone, so they can be given
                        // again.
                        if source.as_deref() == Some("compact") {
                            writes.forget_delivered = Some("memory:".into());
                        }
                        let mut started = entry(ActivityKind::SessionStarted, &session);
                        started.summary.clone_from(source);
                        activity.push(started);
                        if let Some(id) = focus
                            && let Some(task) = store.get_task(&id).map_err(err)?
                        {
                            let mut given = entry(ActivityKind::ContextInjected, &session);
                            given.tool = Some("recovery brief".into());
                            given.target = Some(format!("task {}", short(&task.id)));
                            given.summary = Some(task.title.clone());
                            activity.push(given);
                            brief = Some(self.brief(layout, &cfg, &ws, &store, task)?);
                        }
                        writes.save = Some(session.clone());
                    }
                    AgentEventBody::FilesModified { paths, tool } => {
                        let roots = repository_roots(layout, &cfg);
                        let mut changes: Vec<FileChange> = Vec::new();
                        for raw in paths {
                            match locate(raw, &roots) {
                                Some((repository_id, path)) => {
                                    if changes
                                        .iter()
                                        .any(|c| c.repository_id == repository_id && c.path == path)
                                    {
                                        continue;
                                    }
                                    recorded.push(format!("{repository_id}:{path}"));
                                    let mut edit = entry(ActivityKind::FileEdit, &session);
                                    edit.tool.clone_from(tool);
                                    edit.target = Some(format!("{repository_id}:{path}"));
                                    activity.push(edit);
                                    changes.push(FileChange {
                                        session_id: session.id,
                                        task_id: session.task_id,
                                        repository_id,
                                        path,
                                        tool: tool.clone(),
                                        count: 1,
                                        first_at: at,
                                        last_at: at,
                                    });
                                }
                                None => ignored += 1,
                            }
                        }
                        writes.file_changes = changes;
                    }
                    AgentEventBody::SessionEnded { reason } => {
                        session.status = SessionStatus::Ended;
                        session.end_reason.clone_from(reason);
                        session.ended_at = Some(at);
                        writes.events.push(session_event(
                            &ws,
                            &session,
                            EventType::AgentSessionEnded,
                            serde_json::json!({ "reason": reason }),
                        ));
                        writes.save = Some(session.clone());
                        let mut ended = entry(ActivityKind::SessionEnded, &session);
                        ended.summary.clone_from(reason);
                        activity.push(ended);
                    }
                    AgentEventBody::FilesRead { paths, tool } => {
                        let roots = repository_roots(layout, &cfg);
                        for raw in paths {
                            match locate(raw, &roots) {
                                Some((repository_id, path)) => {
                                    let target = format!("{repository_id}:{path}");
                                    if recorded.contains(&target) {
                                        continue;
                                    }
                                    let mut read = entry(ActivityKind::FileRead, &session);
                                    read.tool.clone_from(tool);
                                    read.target = Some(target.clone());
                                    activity.push(read);
                                    recorded.push(target);
                                }
                                None => ignored += 1,
                            }
                        }
                    }
                    AgentEventBody::ToolUsed { tool, path } => {
                        let roots = repository_roots(layout, &cfg);
                        let mut used = entry(ActivityKind::ToolUsed, &session);
                        used.tool = Some(tool.clone());
                        // Only directories inside registered repositories are named.
                        used.target = path.as_deref().and_then(|p| locate_dir(p, &roots));
                        if path.is_some() && used.target.is_none() {
                            ignored += 1;
                        }
                        activity.push(used);
                    }
                }
                writes.activity = activity
                    .into_iter()
                    .map(|i| crate::activity::to_new(&ws, session.task_id, i))
                    .collect();
                crate::activity::with_pruning(&mut writes, &ws, &limits);
                Ok((writes, (recorded, ignored, brief)))
            })?;
        Ok(IngestOutcome {
            event_type,
            session,
            recorded,
            ignored,
            brief,
            index_refresh: None,
        })
    }

    fn sessions(
        &self,
        layout: &WorkspaceLayout,
        active_only: bool,
        limit: u32,
    ) -> AppResult<Vec<AgentSession>> {
        if limit == 0 || limit > MAX_LIST {
            return Err(AppError::InvalidInput(format!(
                "limit must be between 1 and {MAX_LIST}"
            )));
        }
        let (_, ws, store) = self.open(layout, false)?;
        store
            .list_sessions(&ws, active_only, None, limit)
            .map_err(|e| AppError::store_context("session list failed", e))
    }

    fn note_client_processes(
        &self,
        layout: &WorkspaceLayout,
        client_kind: &str,
        external_session: &str,
        pids: &[u32],
    ) -> AppResult<()> {
        if pids.is_empty() {
            return Ok(());
        }
        let (_, ws, store) = self.open(layout, true)?;
        let Some(session) = store
            .find_session(&ws, client_kind, external_session)
            .map_err(|e| AppError::store_context("session lookup failed", e))?
        else {
            return Ok(());
        };
        store
            .record_session_processes(&session.id, pids, Timestamp::now())
            .map_err(|e| AppError::store_context("cannot record session process", e))
    }

    fn reactivate_session(
        &self,
        layout: &WorkspaceLayout,
        client_kind: &str,
        external_session: &str,
    ) -> AppResult<()> {
        let err = |e| AppError::store_context("cannot reactivate the session", e);
        let (_, ws, store) = self.open(layout, false)?;
        let expired = store
            .find_session(&ws, client_kind, external_session)
            .map_err(err)?
            .filter(|s| s.end_reason.as_deref() == Some(SESSION_EXPIRED));
        if expired.is_none() {
            return Ok(());
        }
        let (_, ws, store) = self.open(layout, true)?;
        if let Some(mut session) = store
            .find_session(&ws, client_kind, external_session)
            .map_err(err)?
            && session.reactivate_if_expired()
        {
            session.last_seen_at = Timestamp::now();
            store.save_session(&session, None).map_err(err)?;
        }
        Ok(())
    }

    fn session_for_process(
        &self,
        layout: &WorkspaceLayout,
        pid: u32,
    ) -> AppResult<Option<AgentSession>> {
        let (_, ws, store) = self.open(layout, false)?;
        store
            .session_for_process(&ws, pid, Timestamp::now().minus_days(SESSION_IDLE_DAYS))
            .map_err(|e| AppError::store_context("session lookup failed", e))
    }
}

#[cfg(test)]
#[path = "agent_tests.rs"]
mod tests;
