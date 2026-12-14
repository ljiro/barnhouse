//! The workspace aggregate: a group of independent repositories plus
//! Barnhouse-managed context. The workspace root need not be a Git repository.

use std::fmt;
use std::path::PathBuf;

use barnhouse_shared::{Slug, SlugError, Timestamp};
pub use barnhouse_shared::{WORKSPACE_NAME_MAX_CHARS, WorkspaceName, WorkspaceNameError};
use serde::{Deserialize, Serialize};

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
    fn id_uses_slug_rules() {
        assert!(WorkspaceId::new("main-workspace").is_ok());
        assert!(WorkspaceId::new("Main Workspace").is_err());
    }
}
