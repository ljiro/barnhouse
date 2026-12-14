//! The store ports each service needs (ADR 0023). A service is generic over
//! `P: StoreProvider<Store: XStores>`; a provider only has to open stores
//! implementing the ports of the services it is used with.

use barnhouse_domain::ports::{
    AgentStore, ContextStore, HistoryStore, IndexStore, MemoryStore, RepositoryStore, SearchStore,
};

macro_rules! stores {
    ($(#[$doc:meta])* $name:ident: $($bound:path),+) => {
        $(#[$doc])*
        pub trait $name: $($bound +)+ {}
        impl<T: $($bound +)+> $name for T {}
    };
}

stores!(
    /// Indexing: repositories and their index snapshots.
    IndexStores: RepositoryStore, IndexStore, HistoryStore
);
stores!(
    /// Knowledge queries (search, trace, impact, map), with freshness sync.
    KnowledgeStores: RepositoryStore, IndexStore, SearchStore, HistoryStore
);
stores!(
    /// Engineering memory, verified against the index (`ContextStore`: usage counts for the audit).
    MemoryStores: IndexStore, SearchStore, MemoryStore, ContextStore
);
stores!(
    /// Context compilation: knowledge and memory, packets.
    ContextStores: RepositoryStore, IndexStore, SearchStore, MemoryStore, ContextStore, HistoryStore,
        AgentStore
);
stores!(
    /// Tasks, sessions and recovery briefs (which include task memories).
    AgentStores: RepositoryStore, IndexStore, SearchStore, MemoryStore, ContextStore, AgentStore
);
stores!(
    /// The activity timeline.
    ActivityStores: ContextStore, AgentStore
);
stores!(
    /// Edit-time context and change checks: every port but the workspace's.
    EditStores: RepositoryStore, IndexStore, SearchStore, MemoryStore, ContextStore, AgentStore,
        HistoryStore
);
