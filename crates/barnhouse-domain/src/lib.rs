//! Barnhouse domain model.
//!
//! Domain types and the *ports* (traits) that infrastructure implements. This
//! crate must not depend on CLI, MCP, HTTP, SQLite or dashboard frameworks.

#[macro_use]
mod macros;

pub mod activity;
pub mod agent;
pub mod api;
pub mod context;
pub mod event;
pub mod git;
pub mod history;
pub mod index;
pub mod knowledge;
pub mod map;
pub mod memory;
pub mod ports;
pub mod repository;
pub mod search;
pub mod workspace;

pub use event::{Event, EventType};
pub use git::{GitRemote, GitSnapshot, WorkingTreeChanges};
pub use index::{
    BaselineFile, ExportKind, ExtractedApiCall, ExtractedCall, ExtractedExport, ExtractedImport,
    ExtractedSymbol, Extraction, ExtractionMethod, FileStatus, ImportBinding, ImportKind,
    IndexCounters, IndexFreshness, IndexedFile, Language, LanguageCoverage, NewSnapshot,
    SnapshotEntry, SnapshotStatus, SnapshotSummary, StoredFile, SymbolKind,
    classify_index_freshness,
};
pub use repository::{Repository, RepositoryId, RepositoryStatus};
pub use workspace::{Workspace, WorkspaceId, WorkspaceName, WorkspaceNameError};
