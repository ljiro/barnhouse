//! The agent activity timeline: record what agents asked for, were given,
//! read and edited, and read it back (dashboard, shell, CLI). Entries carry
//! labels, paths, counts and ids only; summaries are bounded and screened
//! for credentials. Old entries are pruned on every write.

use barnhouse_config as config;
use barnhouse_domain::WorkspaceId;
use barnhouse_domain::activity::{
    ActivityEntry, ActivityKind, ActivitySource, NewActivity, summarize,
};
use barnhouse_domain::context::PacketSummary;
use barnhouse_domain::ports::{ActivityFilter, AgentStore, ContextStore, OpenMode, StoreProvider};
use barnhouse_shared::{Timestamp, Uid};
use barnhouse_workspace::WorkspaceLayout;

use crate::error::{AppError, AppResult};

const MAX_LIST: u32 = 1_000;

/// One thing to record. The workspace and focused task are filled in.
#[derive(Debug, Clone)]
pub struct ActivityInput {
    pub source: ActivitySource,
    pub kind: ActivityKind,
    pub actor: String,
    pub session_id: Option<Uid>,
    pub tool: Option<String>,
    pub target: Option<String>,
    /// Raw text; stored bounded and screened.
    pub summary: Option<String>,
    pub result_count: Option<u32>,
    pub packet_id: Option<Uid>,
    pub duration_ms: Option<u64>,
    pub is_error: bool,
    /// Default: now.
    pub occurred_at: Option<Timestamp>,
}

impl ActivityInput {
    pub fn new(source: ActivitySource, kind: ActivityKind, actor: impl Into<String>) -> Self {
        Self {
            source,
            kind,
            actor: actor.into(),
            session_id: None,
            tool: None,
            target: None,
            summary: None,
            result_count: None,
            packet_id: None,
            duration_ms: None,
            is_error: false,
            occurred_at: None,
        }
    }
}

pub(crate) fn to_new(ws: &WorkspaceId, task_id: Option<Uid>, i: ActivityInput) -> NewActivity {
    let label = |s: Option<String>| {
        s.map(|v| v.chars().take(300).collect::<String>())
            .filter(|v| !v.is_empty())
    };
    NewActivity {
        workspace_id: ws.clone(),
        occurred_at: i.occurred_at.unwrap_or_else(Timestamp::now),
        source: i.source,
        kind: i.kind,
        actor: i.actor.chars().take(64).collect(),
        session_id: i.session_id,
        task_id,
        tool: label(i.tool),
        target: label(i.target).map(|t| {
            // `summarize` is `None` for text with no visible characters;
            // keep it single-line then as well.
            summarize(&t).unwrap_or_else(|| barnhouse_shared::text::one_line(&t).into_owned())
        }),
        summary: i.summary.as_deref().and_then(summarize),
        result_count: i.result_count,
        packet_id: i.packet_id,
        duration_ms: i.duration_ms,
        is_error: i.is_error,
    }
}

/// Insert entries and prune: older than the retention period, or beyond the
/// per-workspace cap (`[activity]` in the configuration).
pub(crate) fn store_entries<S: AgentStore>(
    store: &S,
    ws: &WorkspaceId,
    limits: &barnhouse_config::ActivityConfig,
    entries: &[NewActivity],
) -> AppResult<()> {
    if entries.is_empty() {
        return Ok(());
    }
    let err = |e| AppError::store_context("cannot record activity", e);
    store.insert_activity(entries).map_err(err)?;
    store
        .prune_activity(
            ws,
            Timestamp::now().minus_days(i64::from(limits.retention_days)),
            limits.max_entries,
        )
        .map_err(err)?;
    Ok(())
}

/// Prune after inserting `writes.activity`, as `store_entries` does.
pub(crate) fn with_pruning(
    writes: &mut barnhouse_domain::ports::HookWrites,
    ws: &WorkspaceId,
    limits: &barnhouse_config::ActivityConfig,
) {
    writes.prune_activity = (!writes.activity.is_empty()).then(|| {
        (
            ws.clone(),
            Timestamp::now().minus_days(i64::from(limits.retention_days)),
            limits.max_entries,
        )
    });
}

/// How often a hook plans again when another process changes its session
/// between the plan's reads and its write.
const HOOK_ATTEMPTS: usize = 4;

/// Plan a hook's writes (reads only: refresh, Git and parsing stay out of
/// the transaction) and apply them in one write transaction. `seen` is the
/// session as the hook saw it; `plan` gets writes holding the session as it
/// would be stored (`expected`) and fills in the rest. If the stored session
/// changed first, nothing was written and `plan` runs again.
pub(crate) fn apply_hook<S: AgentStore, T>(
    store: &S,
    seen: &barnhouse_domain::agent::AgentSession,
    mut plan: impl FnMut(
        barnhouse_domain::ports::HookWrites,
    ) -> AppResult<(barnhouse_domain::ports::HookWrites, T)>,
) -> AppResult<(barnhouse_domain::agent::AgentSession, T)> {
    let err = |e| AppError::store_context("cannot record the hook", e);
    for _ in 0..HOOK_ATTEMPTS {
        let found = store
            .find_session(&seen.workspace_id, &seen.client.kind, &seen.external_id)
            .map_err(err)?;
        let expected = barnhouse_domain::agent::AgentSession::touched(found, seen);
        let (writes, extra) = plan(barnhouse_domain::ports::HookWrites::new(
            seen.clone(),
            expected,
        ))?;
        if let Some(stored) = store.apply_hook_writes(&writes).map_err(err)? {
            return Ok((stored, extra));
        }
    }
    Err(AppError::Internal(
        "the agent session kept changing while recording a hook".into(),
    ))
}

pub trait ActivityService {
    /// Record entries, attributed to the task focused now.
    fn record(&self, layout: &WorkspaceLayout, entries: Vec<ActivityInput>) -> AppResult<()>;
    /// Newest first; `after_id` returns only newer entries (for live views).
    fn recent(
        &self,
        layout: &WorkspaceLayout,
        after_id: Option<i64>,
        session: Option<Uid>,
        limit: u32,
    ) -> AppResult<Vec<ActivityEntry>>;
    /// Recently compiled context packets, newest first.
    fn packets(&self, layout: &WorkspaceLayout, limit: u32) -> AppResult<Vec<PacketSummary>>;
}

#[derive(Debug, Clone)]
pub struct LocalActivityService<P> {
    stores: P,
}

impl<P: StoreProvider<Store: crate::stores::ActivityStores>> LocalActivityService<P> {
    pub fn new(stores: P) -> Self {
        Self { stores }
    }

    fn open(
        &self,
        layout: &WorkspaceLayout,
        write: bool,
    ) -> AppResult<(WorkspaceId, P::Store, barnhouse_config::ActivityConfig)> {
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
        Ok((ws, store, cfg.activity.unwrap_or_default()))
    }
}

fn check_limit(limit: u32) -> AppResult<()> {
    if limit == 0 || limit > MAX_LIST {
        return Err(AppError::InvalidInput(format!(
            "limit must be between 1 and {MAX_LIST}"
        )));
    }
    Ok(())
}

impl<P: StoreProvider<Store: crate::stores::ActivityStores>> ActivityService
    for LocalActivityService<P>
{
    fn record(&self, layout: &WorkspaceLayout, entries: Vec<ActivityInput>) -> AppResult<()> {
        if entries.is_empty() {
            return Ok(());
        }
        let (ws, store, limits) = self.open(layout, true)?;
        let focus = store
            .focus(&ws)
            .map_err(|e| AppError::store_context("cannot record activity", e))?;
        let entries: Vec<NewActivity> =
            entries.into_iter().map(|i| to_new(&ws, focus, i)).collect();
        store_entries(&store, &ws, &limits, &entries)
    }

    fn recent(
        &self,
        layout: &WorkspaceLayout,
        after_id: Option<i64>,
        session: Option<Uid>,
        limit: u32,
    ) -> AppResult<Vec<ActivityEntry>> {
        check_limit(limit)?;
        let (ws, store, _) = self.open(layout, false)?;
        store
            .list_activity(
                &ws,
                &ActivityFilter {
                    after_id,
                    session_id: session,
                    limit,
                },
            )
            .map_err(|e| AppError::store_context("cannot read activity", e))
    }

    fn packets(&self, layout: &WorkspaceLayout, limit: u32) -> AppResult<Vec<PacketSummary>> {
        check_limit(limit)?;
        let (ws, store, _) = self.open(layout, false)?;
        store
            .list_packets(&ws, limit)
            .map_err(|e| AppError::store_context("cannot list packets", e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inputs_are_bounded_and_screened() {
        let ws = WorkspaceId::new("w").unwrap();
        let mut i =
            ActivityInput::new(ActivitySource::Mcp, ActivityKind::ToolCall, "x".repeat(100));
        i.summary = Some(format!("use AKIA{}", "Q".repeat(16)));
        i.target = Some("t".repeat(1000));
        i.tool = Some(String::new());
        let n = to_new(&ws, None, i);
        assert_eq!(n.actor.len(), 64);
        assert_eq!(n.summary.as_deref(), Some("[withheld]"));
        assert!(n.target.unwrap().chars().count() <= 200);
        assert_eq!(n.tool, None);
    }

    #[test]
    fn targets_never_keep_control_characters() {
        let ws = WorkspaceId::new("w").unwrap();
        for (raw, want) in [("a\x1b[31mb\nc", "a [31mb c"), ("\x1b", " "), ("\n\0", " ")] {
            let mut i = ActivityInput::new(ActivitySource::Mcp, ActivityKind::ToolCall, "a");
            i.target = Some(raw.into());
            assert_eq!(
                to_new(&ws, None, i).target.as_deref(),
                Some(want),
                "{raw:?}"
            );
        }
    }
}
