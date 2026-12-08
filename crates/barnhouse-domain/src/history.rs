//! Commit history kept per repository as retrieval evidence ("similar past
//! commits"). A repository's history is replaced as a whole; it counts only
//! while it was read at the commit of the repository's current snapshot.

use serde::{Deserialize, Serialize};

use crate::repository::RepositoryId;

/// One commit to store. Only search terms are stored for the full-text
/// index, never the raw commit body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredCommit {
    pub sha: String,
    /// Commit time, Unix seconds.
    pub committed_at: i64,
    pub subject: String,
    /// Search terms of the subject (space separated).
    pub subject_terms: String,
    /// Search terms of the body (space separated).
    pub body_terms: String,
    /// Repository-relative, `/` separated paths the commit touched.
    pub paths: Vec<String>,
}

/// Search for past commits similar to a task.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HistoryQuery {
    /// Normalized terms; a commit matches any of them.
    pub terms: Vec<String>,
    /// Empty means all repositories.
    pub repositories: Vec<RepositoryId>,
    /// Best-matching commits kept per repository.
    pub commits: u32,
    /// Recency half-life in days; `None` disables the recency decay.
    pub half_life_days: Option<f64>,
    /// When set, a repository contributes hits only if it passes the gate.
    #[serde(default)]
    pub gate: Option<HistoryGate>,
}

/// Keeps generic tasks out of history: a repository passes if at least one
/// of `terms` matches one of its stored commits but no more than
/// `max(commits, max_share × stored)` of them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HistoryGate {
    /// The query terms that may make a task specific (a subset of
    /// [`HistoryQuery::terms`]; others are ignored).
    pub terms: Vec<String>,
    /// Largest share of a repository's commits a specific term matches.
    pub max_share: f64,
}

/// A current file touched by a matching past commit; higher `score` is
/// better. A file touched by several matching commits appears once per
/// commit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryHit {
    pub repository_id: RepositoryId,
    pub path: String,
    pub commit_sha: String,
    pub subject: String,
    /// Summed per-repository IDF of the query terms the commit matches, times
    /// `0.5^(age_days / half_life_days)`, where age is measured from the newest stored commit
    /// of the same repository (so scores do not depend on the wall clock).
    pub score: f64,
    /// 1-based rank of the commit within its repository.
    pub commit_rank: u32,
}
