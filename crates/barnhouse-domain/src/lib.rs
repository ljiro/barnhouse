//! Barnhouse domain model.
//!
//! Domain types and the *ports* (traits) that infrastructure implements. This
//! crate must not depend on CLI, MCP, HTTP, SQLite or dashboard frameworks.

pub mod event;
pub mod ports;
pub mod workspace;

pub use event::{Event, EventType};
pub use workspace::{Workspace, WorkspaceId, WorkspaceName, WorkspaceNameError};
