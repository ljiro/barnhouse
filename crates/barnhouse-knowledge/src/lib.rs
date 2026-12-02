//! Knowledge backends.
//!
//! - [`resolve`]: TypeScript/JavaScript module specifier classification and
//!   relative-import resolution (pure functions).
//! - [`native`]: the native Barnhouse index as a `KnowledgeBackend`.
//! - [`cbm`]: optional read-only adapter for the user's own codebase-memory-mcp.

pub mod calls;
pub mod cbm;
mod excerpt;
pub mod native;
pub mod resolve;

pub use cbm::{CBM_BACKEND_ID, CbmBackend};
pub use native::{IMPORTS, NATIVE_BACKEND_ID, NativeBackend};
