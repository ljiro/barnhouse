//! Shared primitives used by every Barnhouse crate.
//!
//! This crate is deliberately small and dependency-light. It must not depend on
//! any other Barnhouse crate or on infrastructure (SQLite, CLI, MCP, HTTP).

pub mod cancel;
pub mod diag;
pub mod hints;
pub mod id;
pub mod paths;
pub mod process;
pub mod redact;
pub mod secrets;
pub mod slug;
pub mod text;
pub mod timestamp;
pub mod workspace_name;

pub use cancel::CancelToken;
pub use id::Uid;
pub use slug::{Slug, SlugError};
pub use timestamp::{Timestamp, TimestampError};
pub use workspace_name::{WORKSPACE_NAME_MAX_CHARS, WorkspaceName, WorkspaceNameError};
