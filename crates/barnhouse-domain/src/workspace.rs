//! The workspace aggregate: a group of independent repositories plus
//! Barnhouse-managed context. The workspace root need not be a Git repository.

use std::fmt;
use std::path::PathBuf;

use barnhouse_shared::{Slug, SlugError, Timestamp};
use serde::{Deserialize, Deserializer, Serialize};

/// Stable, human-chosen workspace identifier (slug rules apply).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WorkspaceId(Slug);

impl WorkspaceId {
    pub fn new(value: impl Into<String>) -> Result<Self, SlugError> {
        Slug::new(value).map(Self)
    }

    pub fn from_slug(slug: Slug) -> Self {
        Self(slug)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Display for WorkspaceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Maximum length of a workspace display name, in characters.
pub const WORKSPACE_NAME_MAX_CHARS: usize = 128;

/// Human-readable workspace name: non-blank, at most 128 characters, no
/// control characters.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct WorkspaceName(String);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WorkspaceNameError {
    #[error("workspace name must not be blank")]
    Blank,
    #[error("workspace name is {chars} characters; the maximum is {WORKSPACE_NAME_MAX_CHARS}")]
    TooLong { chars: usize },
    #[error("workspace name must not contain control characters")]
    ControlChar,
}

impl WorkspaceName {
    pub fn new(value: impl Into<String>) -> Result<Self, WorkspaceNameError> {
        let value = value.into();
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return Err(WorkspaceNameError::Blank);
        }
        let chars = trimmed.chars().count();
        if chars > WORKSPACE_NAME_MAX_CHARS {
            return Err(WorkspaceNameError::TooLong { chars });
        }
        if trimmed.chars().any(char::is_control) {
            return Err(WorkspaceNameError::ControlChar);
        }
        Ok(Self(trimmed.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for WorkspaceName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for WorkspaceName {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        WorkspaceName::new(raw).map_err(serde::de::Error::custom)
    }
}

/// A persisted workspace record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub name: WorkspaceName,
    /// Canonical absolute path of the workspace root.
    pub root_path: PathBuf,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_is_trimmed_and_validated() {
        assert_eq!(WorkspaceName::new("  Main  ").unwrap().as_str(), "Main");
        assert_eq!(WorkspaceName::new("   "), Err(WorkspaceNameError::Blank));
        assert_eq!(
            WorkspaceName::new("bad\u{7}name"),
            Err(WorkspaceNameError::ControlChar)
        );
        assert!(matches!(
            WorkspaceName::new("x".repeat(129)),
            Err(WorkspaceNameError::TooLong { chars: 129 })
        ));
    }

    #[test]
    fn id_uses_slug_rules() {
        assert!(WorkspaceId::new("main-workspace").is_ok());
        assert!(WorkspaceId::new("Main Workspace").is_err());
    }
}
