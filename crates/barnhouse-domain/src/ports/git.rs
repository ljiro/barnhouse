use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::git::GitSnapshot;

/// A duration for messages: milliseconds under a second (so short budgets
/// never read "0s"), else seconds with at most one decimal.
fn format_millis(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms}ms")
    } else {
        let s = format!("{:.1}", ms as f64 / 1000.0);
        format!("{}s", s.strip_suffix(".0").unwrap_or(&s))
    }
}

/// Errors from a Git adapter.
#[derive(Debug, thiserror::Error)]
pub enum GitError {
    #[error("git executable not found; install Git and make sure it is on PATH")]
    NotInstalled,
    #[error("{path} is not inside a Git working tree")]
    NotARepository { path: PathBuf },
    #[error("{path} is a bare repository; register a working tree instead")]
    Bare { path: PathBuf },
    #[error("`{command}` failed: {message}")]
    Failed { command: String, message: String },
    #[error("`{command}` timed out after {}", format_millis(*millis))]
    Timeout { command: String, millis: u64 },
    #[error("unexpected git output: {0}")]
    InvalidOutput(String),
}

/// A line-anchored pull-request review comment. The reviewer's identity is
/// not carried: only whether the comment came from a bot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReviewComment {
    /// Web link to the comment (cited as the memory's source).
    pub url: String,
    pub pull_request: Option<u64>,
    /// Repository-relative path the comment is anchored to.
    pub path: String,
    /// Line range on the commented side, when GitHub still knows it.
    pub start_line: Option<u32>,
    pub line: Option<u32>,
    pub body: String,
    pub from_bot: bool,
    /// A reply in a thread (only thread-opening comments are captured).
    pub is_reply: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum ReviewError {
    #[error("the GitHub CLI (`gh`) was not found; install it and run `gh auth login`")]
    NotInstalled,
    #[error("`{command}` failed: {message}")]
    Failed { command: String, message: String },
    #[error("`{command}` timed out after {seconds}s")]
    Timeout { command: String, seconds: u64 },
    #[error("unexpected review comment data: {0}")]
    InvalidOutput(String),
}

/// Read-only access to pull-request review comments of the repository at
/// `root` (most recent first). Used only on an explicit user command.
pub trait ReviewSource {
    fn review_comments(&self, root: &Path, limit: u32) -> Result<Vec<ReviewComment>, ReviewError>;
}

/// Result of [`GitInspector::working_state`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkingState {
    pub head_commit: Option<String>,
    pub changes: crate::WorkingTreeChanges,
    /// Paths `git status` reports (both names of a rename; an untracked
    /// directory ends in `/`).
    pub paths: Vec<String>,
}

/// Read-only Git inspection. Implementations must never modify repositories.
pub trait GitInspector {
    /// A copy (clones of it share the effect) for one query that looks at
    /// the working tree several times in a row (the sync, a refresh inside
    /// it, then the freshness labels): where Git is slow, those looks may
    /// reuse the first one's answer while it is under a second old. Use it
    /// for one query only, never to keep a status between queries. Results
    /// can differ only by changes made during that second.
    #[must_use]
    fn sharing_status(&self) -> Self
    where
        Self: Clone,
    {
        self.clone()
    }

    /// A copy whose looks at the working tree ([`inspect`](Self::inspect),
    /// [`inspect_basic`](Self::inspect_basic) and
    /// [`working_state`](Self::working_state)) do not scan for untracked
    /// files: they report none (`changes.untracked` is 0, no untracked path
    /// is listed), and tracked changes are reported as before. On a tree with
    /// thousands of directories that scan is most of what Git spends on a
    /// status. Only for a caller that can do without new files (ADR 0069);
    /// [`untracked_paths`](Self::untracked_paths) still lists them.
    /// Implementations that cannot skip the scan return a plain copy.
    #[must_use]
    fn without_untracked_scan(&self) -> Self
    where
        Self: Clone,
    {
        self.clone()
    }

    /// Version string of the Git implementation.
    fn version(&self) -> Result<String, GitError>;

    /// Canonical root of the working tree containing `path`.
    fn discover_root(&self, path: &Path) -> Result<PathBuf, GitError>;

    /// Snapshot of branch, commit, remotes and working-tree changes at `root`.
    fn inspect(&self, root: &Path) -> Result<GitSnapshot, GitError>;

    /// [`inspect`](Self::inspect) without the remotes and the default branch
    /// (left empty): two Git processes less, for callers that keep the stored
    /// values of those two because they do not change between edits.
    fn inspect_basic(&self, root: &Path) -> Result<GitSnapshot, GitError> {
        self.inspect(root)
    }

    /// HEAD commit, working-tree change counts and changed paths only: a
    /// cheaper subset of [`inspect`](Self::inspect) for frequent freshness
    /// checks.
    fn working_state(&self, root: &Path) -> Result<WorkingState, GitError> {
        self.inspect(root).map(|g| WorkingState {
            head_commit: g.head_commit,
            changes: g.changes,
            paths: Vec::new(),
        })
    }

    /// A copy that may keep, in `dir`, what Git reports about the index (the
    /// flagged files and the tracked attributes files), keyed on a hash of
    /// the index file, so a later call on an unchanged index skips the Git
    /// processes. Never changes an answer; implementations without a cache
    /// return a plain copy.
    #[must_use]
    fn caching_flags(&self, dir: std::path::PathBuf) -> Self
    where
        Self: Clone,
    {
        let _ = dir;
        self.clone()
    }

    /// Tracked files under `root`: with `flagged`, those whose changes
    /// `git status` may hide (assume-unchanged, skip-worktree, unmerged),
    /// otherwise all the others.
    fn tracked_paths(&self, root: &Path, flagged: bool) -> Result<Vec<String>, GitError>;

    /// [`tracked_paths`](Self::tracked_paths), one path at a time in Git's
    /// order, without a `String` per path. The default collects the list;
    /// an implementation that can avoid the allocations overrides it. The
    /// same paths are passed whichever is used.
    fn for_each_tracked_path(
        &self,
        root: &Path,
        flagged: bool,
        each: &mut dyn FnMut(&str),
    ) -> Result<(), GitError> {
        for path in self.tracked_paths(root, flagged)? {
            each(&path);
        }
        Ok(())
    }

    /// Whether attributes of the repository, the user or the system let a
    /// content change stay out of `git status` (clean filters, `ident`,
    /// `working-tree-encoding`; line-ending conversion does not count).
    /// `reported` are the paths of [`working_state`](Self::working_state).
    fn can_hide_changes(&self, root: &Path, reported: &[String]) -> Result<bool, GitError>;

    /// Which files such attributes can hide a change in. The default knows
    /// only [`can_hide_changes`](Self::can_hide_changes): all or none.
    /// Implementations that can ask Git which tracked files carry the
    /// attributes return [`AttributeReach::Files`]; anything they cannot
    /// vouch for is [`AttributeReach::Everything`].
    fn attribute_reach(
        &self,
        root: &Path,
        reported: &[String],
    ) -> Result<AttributeReach, GitError> {
        Ok(if self.can_hide_changes(root, reported)? {
            AttributeReach::Everything
        } else {
            AttributeReach::Nothing
        })
    }

    /// Untracked, not ignored files under `root` (repository-relative, `/`
    /// separated), at most `limit + 1` so callers can tell the list was cut.
    fn untracked_paths(&self, root: &Path, limit: usize) -> Result<Vec<String>, GitError>;

    /// Whether Git's own untracked cache is in use in the repository at
    /// `root` (read-only: it looks at `core.untrackedCache` and at the
    /// index file, and never enables anything). The default does not know.
    fn untracked_cache(&self, root: &Path) -> Result<UntrackedCache, GitError> {
        let _ = root;
        Ok(UntrackedCache::Unknown)
    }

    /// Files that differ between the working tree and `base` (where the
    /// current branch forked from it), or HEAD without a base; untracked
    /// files count as added.
    fn changed_since(&self, root: &Path, base: Option<&str>) -> Result<ChangeSet, GitError>;
}

/// Whether Git's untracked cache speeds up `git status` in a repository
/// (see [`GitInspector::untracked_cache`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UntrackedCache {
    /// Configured on (`true` or `keep`), or the index carries the cache.
    On,
    /// Configured off, or neither configured nor present in the index.
    Off,
    /// The implementation cannot tell.
    Unknown,
}

/// The files whose changes `git status` may miss because of conversion
/// attributes (see [`GitInspector::attribute_reach`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttributeReach {
    /// No attribute can hide a change.
    Nothing,
    /// Only these tracked files (repository-relative, `/` separated) carry
    /// an attribute that can hide a change; Git vouches for the others.
    Files(Vec<String>),
    /// Not known: every file must be compared with the working tree.
    Everything,
}

/// How a file changed relative to a base revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileStatus {
    Added,
    Modified,
    Deleted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChangedPath {
    /// Repository-relative, `/` separated.
    pub path: String,
    pub status: FileStatus,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ChangeSet {
    /// Commit compared against (the fork point from the base, or HEAD).
    pub compared_to: Option<String>,
    pub files: Vec<ChangedPath>,
}
