//! The composition root shared by every adapter: all application services,
//! built once from a workspace layout, a store provider and a Git inspector.

use barnhouse_domain::ports::{AllStores, GitInspector, StoreProvider};
use barnhouse_workspace::WorkspaceLayout;

use crate::edit_context::LocalEditContextService;
use crate::{
    LocalActivityService, LocalAgentService, LocalContextService, LocalIndexService,
    LocalKnowledgeService, LocalMemoryService, LocalRepositoryService, LocalWorkspaceService,
};

/// All services, bound to one workspace. Clones of `stores` and `git` are
/// handed to each service, so a `git` that shares state between clones (see
/// `GitCli::reusing_status`) is shared by all of them.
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
    pub edit_context: LocalEditContextService<P, G>,
}

impl<P, G> Services<P, G>
where
    P: StoreProvider<Store: AllStores> + Clone,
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
            edit_context: LocalEditContextService::new(stores.clone(), git.clone()),
            agent: LocalAgentService::new(stores, git),
        }
    }
}
