//! Pure, deterministic building blocks of the Context Intelligence Engine.
//! No I/O: the application layer gathers candidates from knowledge
//! backends and memory, then uses these functions to rank and bound them.

pub mod metrics;
pub mod recovery;
pub mod render;
pub mod select;
pub mod terms;
pub mod tokens;

pub use recovery::render_recovery;
pub use render::{render_item, render_markdown, title};
pub use select::{
    Candidate, EARLY_STOP_MIN_ITEMS, EARLY_STOP_TOP_RATIO, Location, Selection, early_stop_len,
    select, select_one_pass,
};
pub use terms::{Terms, extract_terms};
pub use tokens::{estimate_text, estimate_tokens};
