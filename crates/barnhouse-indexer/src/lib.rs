//! Native indexing engine (spec §5).

pub mod discovery;
mod inplace;
mod path_set;
pub mod pipeline;

pub use barnhouse_parsers::PARSER_VERSION;
pub use discovery::{Candidate, DiscoveryOptions, DiscoveryStats, discover};
pub use path_set::{PathSet, PathSetBuilder};
pub use pipeline::{
    IndexError, IndexOptions, IndexProgress, IndexRun, RefreshRun, RunOutcome, Verifiable,
    index_repository, refresh_paths,
};
// Re-exported for existing callers; the rules live in `barnhouse_shared::paths`.
pub use barnhouse_shared::paths::{is_secret_file, is_valid_relative_path};
