//! Observed Git state, independent of how it was obtained.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitRemote {
    pub name: String,
    /// Remote URL with credentials redacted.
    pub url: String,
}

/// Counts of working-tree changes. Barnhouse never modifies these files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkingTreeChanges {
    pub staged: u32,
    pub unstaged: u32,
    pub untracked: u32,
    pub conflicted: u32,
}

impl WorkingTreeChanges {
    pub fn is_clean(&self) -> bool {
        self.staged == 0 && self.unstaged == 0 && self.untracked == 0 && self.conflicted == 0
    }
}

/// Point-in-time view of a Git working tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitSnapshot {
    /// Canonical working tree root.
    pub root: PathBuf,
    /// `None` for a repository without commits.
    pub head_commit: Option<String>,
    /// `None` when HEAD is detached.
    pub branch: Option<String>,
    pub detached: bool,
    pub upstream: Option<String>,
    pub ahead: Option<u32>,
    pub behind: Option<u32>,
    /// Default branch advertised by `origin/HEAD`, when known locally.
    pub default_branch: Option<String>,
    pub remotes: Vec<GitRemote>,
    pub changes: WorkingTreeChanges,
}

impl GitSnapshot {
    /// `origin` if present, otherwise the first remote.
    pub fn primary_remote_url(&self) -> Option<&str> {
        self.remotes
            .iter()
            .find(|r| r.name == "origin")
            .or_else(|| self.remotes.first())
            .map(|r| r.url.as_str())
    }
}
