//! Registered repositories and observed Git state.

use std::fmt;
use std::path::PathBuf;

use barnhouse_shared::{Slug, SlugError, Timestamp};
use serde::{Deserialize, Serialize};

use crate::workspace::WorkspaceId;

/// Stable, human-chosen repository identifier (slug rules apply).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RepositoryId(Slug);

impl RepositoryId {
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

impl fmt::Display for RepositoryId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Registration / availability state of a repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RepositoryStatus {
    /// Registered, present and a Git working tree.
    Active,
    /// Registered but the path does not exist.
    Missing,
    /// Registered but the path is no longer a Git working tree root.
    NotGit,
    /// Removed from the configuration; history is retained.
    Unregistered,
}

impl RepositoryStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            RepositoryStatus::Active => "active",
            RepositoryStatus::Missing => "missing",
            RepositoryStatus::NotGit => "not_git",
            RepositoryStatus::Unregistered => "unregistered",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "active" => RepositoryStatus::Active,
            "missing" => RepositoryStatus::Missing,
            "not_git" => RepositoryStatus::NotGit,
            "unregistered" => RepositoryStatus::Unregistered,
            _ => return None,
        })
    }
}

impl fmt::Display for RepositoryStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Persisted repository record (operational state; the registration itself
/// lives in `config.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Repository {
    pub id: RepositoryId,
    pub workspace_id: WorkspaceId,
    pub name: String,
    /// Canonical absolute path of the repository root.
    pub path: PathBuf,
    /// Primary remote URL with credentials redacted.
    pub remote_url: Option<String>,
    pub default_branch: Option<String>,
    pub current_branch: Option<String>,
    pub head_commit: Option<String>,
    /// Commit of the last complete index snapshot (set from M3).
    pub indexed_commit: Option<String>,
    pub status: RepositoryStatus,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub last_inspected_at: Option<Timestamp>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_round_trip() {
        for s in [
            RepositoryStatus::Active,
            RepositoryStatus::Missing,
            RepositoryStatus::NotGit,
            RepositoryStatus::Unregistered,
        ] {
            assert_eq!(RepositoryStatus::parse(s.as_str()), Some(s));
        }
        assert_eq!(RepositoryStatus::parse("x"), None);
    }
}
