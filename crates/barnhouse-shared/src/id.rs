//! Opaque, time-ordered unique identifiers (UUIDv7) for Barnhouse records.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A time-ordered UUIDv7 identifier. Used for records that do not have a
/// user-chosen stable ID (events, jobs, packets, ...).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Uid(Uuid);

impl Uid {
    pub fn new() -> Self {
        Self(Uuid::now_v7())
    }
}

impl Default for Uid {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for Uid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.hyphenated().fmt(f)
    }
}

impl FromStr for Uid {
    type Err = uuid::Error;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Uuid::parse_str(s).map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_ordered() {
        let a = Uid::new();
        let b = Uid::new();
        assert_ne!(a, b);
        assert!(a < b, "UUIDv7 values generated in sequence must be ordered");
    }

    #[test]
    fn round_trips_through_string() {
        let id = Uid::new();
        assert_eq!(id.to_string().parse::<Uid>().unwrap(), id);
    }
}
