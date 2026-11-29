//! Knowledge backends.
//!
//! - [`resolve`]: TypeScript/JavaScript module specifier classification and
//!   relative-import resolution (pure functions).
//! - [`native`]: the native Barnhouse index as a `KnowledgeBackend`.

mod excerpt;
pub mod native;
pub mod resolve;

pub use native::{IMPORTS, NATIVE_BACKEND_ID, NativeBackend};
