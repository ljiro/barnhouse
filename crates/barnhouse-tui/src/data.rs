//! Data for the terminal interfaces, loaded through the application services
//! (the same ones the CLI and MCP server use). Each section loads on its own
//! so one failure (e.g. an unavailable backend) does not hide the rest.

use barnhouse_application::{
    ActivityService, AgentService, AppResult, BackendStatus, IndexService, KnowledgeService,
    LocalActivityService, LocalAgentService, LocalContextService, LocalIndexService,
    LocalKnowledgeService, LocalMemoryService, LocalRepositoryService, LocalWorkspaceService,
    MemoryList, MemoryService, RepositoryIndexStatus, RepositoryService, RepositoryView, TaskList,
    WorkspaceOverview, WorkspaceService,
};
use barnhouse_domain::activity::ActivityEntry;
use barnhouse_domain::agent::{AgentSession, RecoveryBrief};
use barnhouse_domain::context::PacketSummary;
use barnhouse_domain::map::WorkspaceMap;
use barnhouse_domain::memory::{Actor, MemoryQuery, MemoryStatus};
use barnhouse_domain::ports::{GitInspector, StoreProvider};
use barnhouse_workspace::WorkspaceLayout;

/// The person at the terminal: like the CLI, the interfaces act as the
/// local human and may approve or reject memories.
pub fn local_user() -> Actor {
    Actor::human("local-user")
}

/// All services, bound to one workspace.
#[derive(Debug)]
pub struct Services<P, G> {
    pub layout: WorkspaceLayout,
    pub workspace: LocalWorkspaceService<P>,
    pub repositories: LocalRepositoryService<P, G>,
    pub index: LocalIndexService<P, G>,
    pub knowledge: LocalKnowledgeService<P, G>,
    pub memory: LocalMemoryService<P>,
    pub context: LocalContextService<P, G>,
    pub agent: LocalAgentService<P, G>,
    pub activity: LocalActivityService<P>,
}

impl<P, G> Services<P, G>
where
    P: StoreProvider<Store: barnhouse_domain::ports::AllStores> + Clone,
    G: GitInspector + Clone,
{
    pub fn new(layout: WorkspaceLayout, stores: P, git: G) -> Self {
        Self {
            layout,
            workspace: LocalWorkspaceService::new(stores.clone()),
            repositories: LocalRepositoryService::new(stores.clone(), git.clone()),
            index: LocalIndexService::new(stores.clone(), git.clone()),
            knowledge: LocalKnowledgeService::new(stores.clone(), git.clone()),
            memory: LocalMemoryService::new(stores.clone()),
            context: LocalContextService::new(stores.clone(), git.clone()),
            activity: LocalActivityService::new(stores.clone()),
            agent: LocalAgentService::new(stores, git),
        }
    }

    /// Memories with the given statuses, newest first.
    pub fn memories(&self, statuses: Vec<MemoryStatus>, limit: u32) -> AppResult<MemoryList> {
        self.memory.search(
            &self.layout,
            MemoryQuery {
                statuses,
                limit,
                ..MemoryQuery::default()
            },
            None,
        )
    }

    /// Everything the dashboard shows, loaded once (refresh reloads).
    pub fn snapshot(&self) -> Snapshot {
        let l = &self.layout;
        let s = |e: barnhouse_application::AppError| e.to_string();
        let tasks = self.agent.list_tasks(l, &[], 100).map_err(s);
        let brief = match &tasks {
            Ok(t) if t.focused_task_id.is_some() => self.agent.recover(l, None).ok(),
            _ => None,
        };
        Snapshot {
            overview: self.workspace.overview(l).map_err(s),
            repositories: self.repositories.list(l).map_err(s),
            index: self.index.status(l, &[]).map_err(s),
            backends: self.knowledge.backends(l).map_err(s),
            map: self.knowledge.map(l).map_err(s),
            proposed: self.memories(vec![MemoryStatus::Proposed], 200).map_err(s),
            approved: self.memories(vec![MemoryStatus::Approved], 200).map_err(s),
            tasks,
            focused_brief: brief,
            sessions: self.agent.sessions(l, false, 50).map_err(s),
            activity: self
                .activity
                .recent(l, None, None, ACTIVITY_SHOWN)
                .map_err(s),
            packets: self.activity.packets(l, 100).map_err(s),
        }
    }
}

/// A loaded view of the workspace.
#[derive(Debug)]
pub struct Snapshot {
    pub overview: Result<WorkspaceOverview, String>,
    pub repositories: Result<Vec<RepositoryView>, String>,
    pub index: Result<Vec<RepositoryIndexStatus>, String>,
    pub backends: Result<Vec<BackendStatus>, String>,
    pub map: Result<WorkspaceMap, String>,
    pub proposed: Result<MemoryList, String>,
    pub approved: Result<MemoryList, String>,
    pub tasks: Result<TaskList, String>,
    pub focused_brief: Option<RecoveryBrief>,
    pub sessions: Result<Vec<AgentSession>, String>,
    /// Newest first.
    pub activity: Result<Vec<ActivityEntry>, String>,
    /// Newest first.
    pub packets: Result<Vec<PacketSummary>, String>,
}

/// Timeline entries kept on screen.
pub const ACTIVITY_SHOWN: u32 = 500;

// Re-exported so front ends need not depend on the service traits directly.
pub use barnhouse_application::{SearchRequest, SearchTarget};
