//! Application services. Every interface adapter (CLI, MCP, local HTTP API)
//! calls these services; adapters must not re-implement business logic.

pub mod activity;
pub mod affected;
pub mod agent;
pub mod backends;
pub mod backups;
pub mod changes;
pub mod check;
pub mod config_migrate;
pub mod context;
pub mod database;
pub mod doctor;
pub mod edit_context;
pub mod error;
pub mod eval;
pub mod graph;
pub mod index;
pub mod knowledge;
pub mod map;
pub mod memory;
mod paths;
mod removed;
pub mod repository;
pub mod services;
pub mod setup;
pub mod stores;
pub mod trim;
pub mod workspace;

pub use activity::{ActivityInput, ActivityService, LocalActivityService};
pub use affected::{AffectedReport, AffectedTests};
pub use agent::{
    AgentService, IngestOutcome, LocalAgentService, NewTask, TaskChanges, TaskDetail, TaskList,
};
pub use backends::parse_backend_order;
/// Re-exported so adapters need not depend on the indexer crate.
pub use barnhouse_indexer::IndexProgress;
pub use check::{
    CheckReport, CheckRequest, CheckService, CitedState, Finding, FindingKind, LocalCheckService,
    Severity,
};
pub use context::{ContextService, ExpandedPacket, LocalContextService, PacketExplanation};
pub use database::{BackupReport, DatabaseService, LocalDatabaseService, RestoreReport};
pub use doctor::doctor;
pub use error::{AppError, AppResult, ErrorKind};
pub use eval::{
    CaseResult, EvalCase, EvalDataset, EvalReport, Summary, SystemResult, load_dataset, run_eval,
};
pub use index::{
    Freshness, FreshnessState, IndexOutcome, IndexReport, IndexRequest, IndexService,
    LocalIndexService, RefreshOutcome, RefreshReport, RefreshRequest, RepositoryIndexResult,
    RepositoryIndexStatus, RepositoryRefresh, RepositorySync, SyncOutcome,
};
pub use knowledge::{
    BackendStatus, BoundRepository, EvidencePage, KnowledgeService, LocalKnowledgeService,
    NodeTarget, SearchRequest, SearchTarget, TraceReport, parse_target,
};
pub use memory::{
    CaptureItem, CaptureOutcome, CaptureReport, DocCaptureOptions, ExportOptions, ExportReport,
    ImportItem, ImportOptions, ImportOutcome, ImportReport, LocalMemoryService,
    MemoryCaptureService, MemoryChanges, MemoryDetail, MemoryList, MemoryOutcome, MemoryService,
    MemoryShareService, ReviewCaptureOptions, StaleMemory, VerificationReport, build_scope,
    parse_source,
};
pub use repository::{
    LocalRepositoryService, RegisterRepository, RegisteredRepository, RepositoryService,
    RepositoryView, unknown_languages_note,
};
pub use services::Services;
pub use workspace::{
    Check, CheckStatus, InitializeWorkspace, InitializedWorkspace, LocalWorkspaceService,
    ValidationReport, WorkspaceOverview, WorkspaceService,
};
