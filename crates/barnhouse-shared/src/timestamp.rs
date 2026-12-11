//! UTC timestamps serialized as RFC 3339 strings with millisecond precision.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use time::format_description::well_known::Rfc3339;
use time::{OffsetDateTime, UtcOffset};

/// A point in time, always normalized to UTC.
///
/// Stored and serialized as RFC 3339 (e.g. `2026-11-28T15:48:00.123Z`) so that
/// lexical ordering of the text form matches chronological ordering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(OffsetDateTime);

#[derive(Debug, thiserror::Error)]
#[error("invalid RFC 3339 timestamp `{input}`: {reason}")]
pub struct TimestampError {
    input: String,
    reason: String,
}

impl Timestamp {
    /// Current time in UTC, truncated to millisecond precision.
    pub fn now() -> Self {
        Self::from_offset_datetime(OffsetDateTime::now_utc())
    }

    fn from_offset_datetime(value: OffsetDateTime) -> Self {
        let utc = value.to_offset(UtcOffset::UTC);
        let millis = utc.millisecond();
        // `replace_nanosecond` only fails for values >= 1e9, which cannot happen here.
        let truncated = utc
            .replace_nanosecond(u32::from(millis) * 1_000_000)
            .unwrap_or(utc);
        Self(truncated)
    }

    /// RFC 3339 representation in UTC with a `Z` suffix and millisecond precision.
    pub fn to_rfc3339(&self) -> String {
        let d = self.0;
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
            d.year(),
            u8::from(d.month()),
            d.day(),
            d.hour(),
            d.minute(),
            d.second(),
            d.millisecond()
        )
    }

    /// This instant minus whole days (saturating at the earliest representable time).
    pub fn minus_days(&self, days: i64) -> Self {
        Self::from_offset_datetime(
            self.0
                .checked_sub(time::Duration::days(days))
                .unwrap_or(time::OffsetDateTime::UNIX_EPOCH),
        )
    }

    /// Whole seconds since the Unix epoch (before it: negative).
    pub fn unix_seconds(&self) -> i64 {
        self.0.unix_timestamp()
    }

    pub fn parse(input: &str) -> Result<Self, TimestampError> {
        OffsetDateTime::parse(input, &Rfc3339)
            .map(Self::from_offset_datetime)
            .map_err(|e| TimestampError {
                input: input.to_owned(),
                reason: e.to_string(),
            })
    }
}

impl fmt::Display for Timestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_rfc3339())
    }
}

impl FromStr for Timestamp {
    type Err = TimestampError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_rfc3339())
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn minus_days() {
        let t = Timestamp::parse("2026-12-01T10:00:00.000Z").unwrap();
        assert_eq!(t.minus_days(14).to_rfc3339(), "2026-11-17T10:00:00.000Z");
    }

    use super::*;

    #[test]
    fn round_trips_through_rfc3339() {
        let now = Timestamp::now();
        let text = now.to_rfc3339();
        assert!(text.ends_with('Z'));
        assert_eq!(Timestamp::parse(&text).unwrap(), now);
    }

    #[test]
    fn normalizes_offsets_to_utc() {
        let ts = Timestamp::parse("2026-01-01T10:00:00.5+02:00").unwrap();
        assert_eq!(ts.to_rfc3339(), "2026-01-01T08:00:00.500Z");
    }

    #[test]
    fn lexical_order_matches_chronological_order() {
        let a = Timestamp::parse("2026-01-01T08:00:00.001Z").unwrap();
        let b = Timestamp::parse("2026-01-01T08:00:00.010Z").unwrap();
        assert!(a < b);
        assert!(a.to_rfc3339() < b.to_rfc3339());
    }

    #[test]
    fn rejects_garbage() {
        assert!(Timestamp::parse("yesterday").is_err());
    }

    #[test]
    fn serde_uses_string_form() {
        let ts = Timestamp::parse("2026-11-28T00:00:00Z").unwrap();
        let json = serde_json::to_string(&ts).unwrap();
        assert_eq!(json, "\"2026-11-28T00:00:00.000Z\"");
        let back: Timestamp = serde_json::from_str(&json).unwrap();
        assert_eq!(back, ts);
    }
}
