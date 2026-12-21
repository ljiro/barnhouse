//! Infrastructure ports. Application services depend on these traits;
//! infrastructure crates (e.g. `barnhouse-database`) implement them.
//!
//! No SQLite-specific types may appear here.

mod agent;
mod context;
mod git;
mod index;
mod maintenance;
mod memory;
mod search;
mod store;

pub use agent::{ActivityFilter, AgentStore, FileChangeFilter, HookWrites};
pub use context::ContextStore;
pub use git::{
    AttributeReach, ChangeSet, ChangedPath, FileStatus, GitError, GitInspector, ReviewComment,
    ReviewError, ReviewSource, UntrackedCache, WorkingState,
};
pub use index::IndexStore;
pub use maintenance::{
    DatabaseMaintenance, MaintenanceReport, RestoreOutcome, RetentionCutoffs, RetentionReport,
    SizeReport,
};
pub use memory::MemoryStore;
pub use search::SearchStore;
pub use store::{
    AllStores, AppliedMigration, OpenMode, RepositoryStore, SchemaStatus, StoreError, StoreHealth,
    StoreProvider, WorkspaceStore,
};
