//! Validated human-chosen identifiers such as workspace and repository IDs.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize};

/// Maximum length of a slug identifier.
pub const SLUG_MAX_LEN: usize = 64;

/// A stable, human-chosen identifier: 1–64 characters of lowercase ASCII
/// letters, digits, `-` and `_`, starting with a letter or digit.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct Slug(String);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SlugError {
    #[error("identifier must not be empty")]
    Empty,
    #[error("identifier is {len} characters; the maximum is {SLUG_MAX_LEN}")]
    TooLong { len: usize },
    #[error("identifier must start with a lowercase letter or digit")]
    BadStart,
    #[error(
        "identifier contains invalid character {ch:?}; use lowercase letters, digits, '-' or '_'"
    )]
    BadChar { ch: char },
}

impl Slug {
    pub fn new(value: impl Into<String>) -> Result<Self, SlugError> {
        let value = value.into();
        validate(&value)?;
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Derive a slug suggestion from arbitrary text (e.g. a directory name).
    /// Returns `None` when nothing usable remains.
    pub fn suggest_from(text: &str) -> Option<Self> {
        let mut out = String::with_capacity(text.len().min(SLUG_MAX_LEN));
        let mut last_dash = false;
        for ch in text.chars() {
            let c = ch.to_ascii_lowercase();
            if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' {
                out.push(c);
                last_dash = false;
            } else if !last_dash && !out.is_empty() {
                out.push('-');
                last_dash = true;
            }
            if out.len() >= SLUG_MAX_LEN {
                break;
            }
        }
        let trimmed = out.trim_matches(|c| c == '-' || c == '_');
        Slug::new(trimmed).ok()
    }
}

fn validate(value: &str) -> Result<(), SlugError> {
    let first = value.chars().next().ok_or(SlugError::Empty)?;
    if value.len() > SLUG_MAX_LEN {
        return Err(SlugError::TooLong { len: value.len() });
    }
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return Err(SlugError::BadStart);
    }
    if let Some(ch) = value
        .chars()
        .find(|c| !(c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-' || *c == '_'))
    {
        return Err(SlugError::BadChar { ch });
    }
    Ok(())
}

impl fmt::Display for Slug {
    /// Honours width and alignment (`{:<18}`), so ids line up in tables.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.pad(&self.0)
    }
}

impl FromStr for Slug {
    type Err = SlugError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Slug::new(s)
    }
}

impl<'de> Deserialize<'de> for Slug {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Slug::new(raw).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_honours_width() {
        let s = Slug::new("api").unwrap();
        assert_eq!(format!("[{s:<6}]"), "[api   ]");
        assert_eq!(format!("[{s:>6}]"), "[   api]");
        assert_eq!(format!("[{s}]"), "[api]");
    }

    #[test]
    fn accepts_valid_slugs() {
        for ok in ["main-workspace", "a", "auth_service", "repo2", "0abc"] {
            assert!(Slug::new(ok).is_ok(), "{ok}");
        }
    }

    #[test]
    fn rejects_invalid_slugs() {
        assert_eq!(Slug::new(""), Err(SlugError::Empty));
        assert_eq!(Slug::new("-x"), Err(SlugError::BadStart));
        assert_eq!(Slug::new("Upper"), Err(SlugError::BadStart));
        assert_eq!(Slug::new("a/b"), Err(SlugError::BadChar { ch: '/' }));
        assert_eq!(Slug::new("../etc"), Err(SlugError::BadStart));
        assert!(matches!(
            Slug::new("a".repeat(65)),
            Err(SlugError::TooLong { len: 65 })
        ));
    }

    #[test]
    fn suggests_from_directory_names() {
        assert_eq!(
            Slug::suggest_from("My Dev Workspace").unwrap().as_str(),
            "my-dev-workspace"
        );
        assert_eq!(Slug::suggest_from("--Foo__").unwrap().as_str(), "foo");
        assert!(Slug::suggest_from("!!!").is_none());
    }
}
