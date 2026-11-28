//! Native indexing engine (spec §5).

pub mod discovery;

pub use discovery::{Candidate, DiscoveryOptions, DiscoveryStats, discover, is_secret_file};
