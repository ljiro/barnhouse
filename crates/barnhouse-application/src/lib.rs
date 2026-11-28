//! Application services. Every interface adapter (CLI, MCP, local HTTP API)
//! calls these services; adapters must not re-implement business logic.

pub mod error;
pub mod workspace;

pub use error::{AppError, AppResult, ErrorKind};
pub use workspace::{
    Check, CheckStatus, InitializeWorkspace, InitializedWorkspace, LocalWorkspaceService,
    ValidationReport, WorkspaceOverview, WorkspaceService,
};
