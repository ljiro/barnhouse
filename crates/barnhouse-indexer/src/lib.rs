//! Native indexing engine (spec §5).

pub mod discovery;
pub mod pipeline;

pub use discovery::{Candidate, DiscoveryOptions, DiscoveryStats, discover, is_secret_file};
pub use pipeline::{
    IndexError, IndexOptions, IndexProgress, IndexRun, RunOutcome, index_repository,
};
