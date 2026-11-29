//! Pure, deterministic building blocks of the Context Intelligence Engine.
//! No I/O: the application layer gathers candidates from knowledge
//! backends and memory, then uses these functions to rank and bound them.

pub mod metrics;
pub mod render;
pub mod select;
pub mod terms;
pub mod tokens;

pub use render::render_markdown;
pub use select::{Candidate, Location, Selection, select};
pub use terms::{Terms, extract_terms};
pub use tokens::estimate_tokens;
