//! Engineering memory: structured, provenance-carrying knowledge that
//! survives sessions and agents.
//!
//! Rules (enforced here and in the store):
//! - Versions are immutable. A change is a new version (a proposal).
//! - Agent-created memories are proposals; only humans approve or reject.
//! - At most one version of a memory (lineage) is approved at a time;
//!   approving a version supersedes the previously approved one.
//! - OBSERVED memories must cite verifiable sources; DERIVED memories must
//!   cite what they were derived from.
//! - Content is bounded and must not contain credential-like text.

use std::fmt;

use barnhouse_shared::{Timestamp, Uid};
use serde::{Deserialize, Serialize};

use crate::repository::RepositoryId;

pub const MAX_TITLE_CHARS: usize = 200;
/// Bounds content so memories hold distilled knowledge, not transcripts.
pub const MAX_CONTENT_CHARS: usize = 8_000;
pub const MAX_SOURCES: usize = 50;
pub const MAX_REF_CHARS: usize = 200;

string_enum! {
    MemoryType {
        ArchitectureDecision => "architecture_decision",
        TechnicalConstraint => "technical_constraint",
        RepositoryConvention => "repository_convention",
        PackageConvention => "package_convention",
        ApiContract => "api_contract",
        ImplementationLearning => "implementation_learning",
        KnownBug => "known_bug",
        TaskOutcome => "task_outcome",
        OperationalKnowledge => "operational_knowledge",
    }
}

string_enum! {
    /// How the knowledge was obtained.
    MemoryCategory {
        /// Extracted from verifiable artifacts (source, configuration, tests, Git).
        Observed => "observed",
        /// Produced by analysis of observed evidence.
        Derived => "derived",
        /// Proposed from agent or human experience.
        Learned => "learned",
    }
}

string_enum! {
    MemoryStatus {
        Proposed => "proposed",
        Approved => "approved",
        Rejected => "rejected",
        Superseded => "superseded",
    }
}

string_enum! {
    /// Whether cited sources still match the current index.
    MemoryVerification {
        /// Never checked, or nothing verifiable is cited.
        Unverified => "unverified",
        Verified => "verified",
        /// A cited file or symbol changed or disappeared.
        Stale => "stale",
    }
}

string_enum! {
    ActorKind {
        Human => "human",
        Agent => "agent",
        Barnhouse => "barnhouse",
    }
}

string_enum! {
    SourceKind {
        File => "file",
        Symbol => "symbol",
        Commit => "commit",
        Url => "url",
        Memory => "memory",
        Note => "note",
    }
}

/// Who created or decided a memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Actor {
    pub kind: ActorKind,
    /// Free-form identifier, e.g. `local-user` or `claude-code`.
    pub id: String,
    /// Agent session, when known.
    pub session: Option<String>,
}

impl Actor {
    pub fn human(id: impl Into<String>) -> Self {
        Self {
            kind: ActorKind::Human,
            id: id.into(),
            session: None,
        }
    }
}

impl fmt::Display for Actor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.kind, self.id)
    }
}

/// Where a memory applies.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum MemoryScope {
    Workspace,
    Repository {
        repository_id: RepositoryId,
    },
    /// A package or directory inside a repository.
    Package {
        repository_id: RepositoryId,
        path: String,
    },
    Task {
        task: String,
    },
    Session {
        session: String,
    },
}

impl MemoryScope {
    pub fn kind_str(&self) -> &'static str {
        match self {
            MemoryScope::Workspace => "workspace",
            MemoryScope::Repository { .. } => "repository",
            MemoryScope::Package { .. } => "package",
            MemoryScope::Task { .. } => "task",
            MemoryScope::Session { .. } => "session",
        }
    }

    /// Whether this is a package scope containing the repository-relative
    /// `path`: the package path itself or anything below it. A package path
    /// containing `*` is a glob: `*` stands for any part of one name, `**`
    /// for any number of directories; a match of a directory covers
    /// everything below it.
    pub fn covers(&self, repository: &RepositoryId, path: &str) -> bool {
        let MemoryScope::Package {
            repository_id,
            path: package,
        } = self
        else {
            return false;
        };
        if repository_id != repository {
            return false;
        }
        let package = package.trim_start_matches("./").trim_end_matches('/');
        if package.contains('*') {
            let pattern: Vec<&str> = package.split('/').collect();
            let names: Vec<&str> = path.split('/').collect();
            return wildcard(&pattern, &names, |p| *p == "**", segment_matches, true);
        }
        package.is_empty()
            || package == "."
            || path
                .strip_prefix(package)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    }

    pub fn repository_id(&self) -> Option<&RepositoryId> {
        match self {
            MemoryScope::Repository { repository_id }
            | MemoryScope::Package { repository_id, .. } => Some(repository_id),
            _ => None,
        }
    }
}

/// Match `text` against `pattern`, where items for which `is_star` holds
/// match any run of items. With `prefix`, text may continue past the end of
/// the pattern. Backtracks to the last star only, so it cannot blow up.
fn wildcard<P, T>(
    pattern: &[P],
    text: &[T],
    is_star: impl Fn(&P) -> bool,
    same: impl Fn(&P, &T) -> bool,
    prefix: bool,
) -> bool {
    let (mut p, mut t, mut star) = (0, 0, None);
    while t < text.len() {
        if p == pattern.len() && prefix {
            return true;
        }
        if p < pattern.len() && is_star(&pattern[p]) {
            star = Some((p, t));
            p += 1;
        } else if p < pattern.len() && same(&pattern[p], &text[t]) {
            p += 1;
            t += 1;
        } else if let Some((at, from)) = star {
            star = Some((at, from + 1));
            p = at + 1;
            t = from + 1;
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(is_star)
}

fn segment_matches(pattern: &&str, name: &&str) -> bool {
    wildcard(
        pattern.as_bytes(),
        name.as_bytes(),
        |c| *c == b'*',
        |a, b| a == b,
        false,
    )
}

/// A reference to evidence behind a memory.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemorySource {
    pub kind: Option<SourceKind>,
    pub repository_id: Option<RepositoryId>,
    pub path: Option<String>,
    /// Qualified symbol name (symbol sources).
    pub symbol: Option<String>,
    /// 1-based inclusive line range.
    pub lines: Option<(u32, u32)>,
    /// BLAKE3 of the cited file version when recorded (enables verification).
    pub content_hash: Option<String>,
    pub commit_sha: Option<String>,
    /// http(s) URL (url sources) or memory id (memory sources).
    pub uri: Option<String>,
    pub note: Option<String>,
}

impl MemorySource {
    pub fn kind(&self) -> SourceKind {
        self.kind.unwrap_or(SourceKind::Note)
    }

    /// Whether this source can be checked against the index.
    pub fn is_verifiable(&self) -> bool {
        matches!(
            self.kind(),
            SourceKind::File | SourceKind::Symbol | SourceKind::Commit
        )
    }

    fn problems(&self, index: usize, out: &mut Vec<String>) {
        let at = |m: &str| format!("sources[{index}]: {m}");
        let relative_ok = |p: &str| {
            !p.is_empty()
                && !p.starts_with('/')
                && !p.contains('\0')
                && !p.split('/').any(|s| s == "..")
        };
        match self.kind() {
            SourceKind::File | SourceKind::Symbol => {
                if self.repository_id.is_none() {
                    out.push(at("file and symbol sources need a repository"));
                }
                match &self.path {
                    Some(p) if relative_ok(p) => {}
                    Some(_) => out.push(at("path must be repository-relative without `..`")),
                    None => out.push(at("file and symbol sources need a path")),
                }
                if self.kind() == SourceKind::Symbol
                    && self.symbol.as_deref().is_none_or(str::is_empty)
                {
                    out.push(at("symbol sources need a qualified name"));
                }
            }
            SourceKind::Commit => {
                let ok = self.commit_sha.as_deref().is_some_and(|s| {
                    (7..=64).contains(&s.len()) && s.chars().all(|c| c.is_ascii_hexdigit())
                });
                if !ok || self.repository_id.is_none() {
                    out.push(at(
                        "commit sources need a repository and a hexadecimal commit id",
                    ));
                }
            }
            SourceKind::Url => {
                let ok = self.uri.as_deref().is_some_and(|u| {
                    (u.starts_with("https://") || u.starts_with("http://")) && u.len() <= 2_000
                });
                if !ok {
                    out.push(at("url sources need an http(s) URL"));
                }
            }
            SourceKind::Memory => {
                if self
                    .uri
                    .as_deref()
                    .is_none_or(|u| u.parse::<Uid>().is_err())
                {
                    out.push(at("memory sources need a memory id"));
                }
            }
            SourceKind::Note => {
                if self.note.as_deref().is_none_or(|n| n.trim().is_empty()) {
                    out.push(at("note sources need text"));
                }
            }
        }
        if let Some((a, b)) = self.lines
            && (a == 0 || b < a)
        {
            out.push(at(&format!("invalid line range {a}-{b}")));
        }
        for (field, value) in [("symbol", &self.symbol), ("note", &self.note)] {
            if value
                .as_ref()
                .is_some_and(|v| v.chars().count() > MAX_REF_CHARS)
            {
                out.push(at(&format!("{field} exceeds {MAX_REF_CHARS} characters")));
            }
        }
    }
}

/// Input for a new memory or a new version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryDraft {
    pub scope: MemoryScope,
    pub memory_type: MemoryType,
    pub category: MemoryCategory,
    pub title: String,
    pub content: String,
    /// 0–1; omit rather than guess.
    pub confidence: Option<f64>,
    pub sources: Vec<MemorySource>,
    /// Another memory (lineage) this one replaces once approved.
    pub supersedes: Option<Uid>,
}

impl MemoryDraft {
    /// Contract violations; empty means valid.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let title = self.title.trim();
        if title.is_empty() {
            out.push("title must not be blank".into());
        } else if title.chars().count() > MAX_TITLE_CHARS {
            out.push(format!("title exceeds {MAX_TITLE_CHARS} characters"));
        } else if title.chars().any(char::is_control) {
            out.push("title must not contain control characters".into());
        }
        let content = self.content.trim();
        if content.is_empty() {
            out.push("content must not be blank".into());
        } else if content.chars().count() > MAX_CONTENT_CHARS {
            out.push(format!(
                "content exceeds {MAX_CONTENT_CHARS} characters; store distilled knowledge, not transcripts"
            ));
        }
        if let Some(c) = self.confidence
            && !(0.0..=1.0).contains(&c)
        {
            out.push(format!("confidence {c} is outside 0..=1"));
        }
        match &self.scope {
            MemoryScope::Package { path, .. }
                if path.is_empty()
                    || path.starts_with('/')
                    || path.split('/').any(|s| s == "..") =>
            {
                out.push("package scope needs a repository-relative path without `..`".into());
            }
            MemoryScope::Task { task } | MemoryScope::Session { session: task }
                if task.trim().is_empty() || task.chars().count() > MAX_REF_CHARS =>
            {
                out.push("task and session scopes need an identifier".into());
            }
            _ => {}
        }
        if self.sources.len() > MAX_SOURCES {
            out.push(format!("at most {MAX_SOURCES} sources"));
        }
        for (i, s) in self.sources.iter().enumerate() {
            s.problems(i, &mut out);
        }
        match self.category {
            MemoryCategory::Observed if !self.sources.iter().any(MemorySource::is_verifiable) => {
                out.push("observed memories must cite a file, symbol or commit".into());
            }
            MemoryCategory::Derived
                if !self.sources.iter().any(|s| s.kind() != SourceKind::Note) =>
            {
                out.push("derived memories must cite what they were derived from".into());
            }
            _ => {}
        }
        let secrets = barnhouse_shared::secrets::find_secrets(&format!(
            "{}\n{}\n{}",
            self.title,
            self.content,
            self.sources
                .iter()
                .filter_map(|s| s.note.as_deref().or(s.uri.as_deref()))
                .collect::<Vec<_>>()
                .join("\n")
        ));
        if !secrets.is_empty() {
            let kinds: Vec<&str> = secrets.iter().map(|f| f.kind).collect();
            out.push(format!(
                "content looks like it contains credentials ({}); memories must never store secrets",
                kinds.join(", ")
            ));
        }
        out
    }
}

/// A human decision on a proposal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryDecisionRecord {
    pub by: Actor,
    pub at: Timestamp,
    pub reason: Option<String>,
}

/// One immutable version of a memory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryRecord {
    /// Version id.
    pub id: Uid,
    /// Stable id shared by every version (the first version's id).
    pub lineage_id: Uid,
    pub version: u32,
    pub scope: MemoryScope,
    pub memory_type: MemoryType,
    pub category: MemoryCategory,
    pub title: String,
    pub content: String,
    pub confidence: Option<f64>,
    pub status: MemoryStatus,
    pub verification: MemoryVerification,
    pub verified_at: Option<Timestamp>,
    /// Version this proposal was based on (the approved version at the time).
    pub base_version_id: Option<Uid>,
    pub supersedes_lineage_id: Option<Uid>,
    pub superseded_by_id: Option<Uid>,
    pub author: Actor,
    pub decision: Option<MemoryDecisionRecord>,
    pub sources: Vec<MemorySource>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// Approve or reject a proposed version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionKind {
    Approve,
    Reject,
}

/// Filters for listing or searching memories.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemoryQuery {
    /// Full-text terms (all must match unless `match_any`); empty lists
    /// everything.
    pub text: Option<String>,
    /// Match memories containing any of the terms instead of all of them.
    pub match_any: bool,
    pub statuses: Vec<MemoryStatus>,
    pub types: Vec<MemoryType>,
    pub categories: Vec<MemoryCategory>,
    /// Scope kinds (`workspace`, `repository`, ...).
    pub scope_kinds: Vec<String>,
    pub repositories: Vec<RepositoryId>,
    pub limit: u32,
    pub offset: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> MemoryDraft {
        MemoryDraft {
            scope: MemoryScope::Workspace,
            memory_type: MemoryType::ArchitectureDecision,
            category: MemoryCategory::Learned,
            title: "Use the shared User type".into(),
            content: "Frontend and backend import User from shared-library.".into(),
            confidence: None,
            sources: vec![],
            supersedes: None,
        }
    }

    fn file_source(path: &str) -> MemorySource {
        MemorySource {
            kind: Some(SourceKind::File),
            repository_id: Some(RepositoryId::new("backend").unwrap()),
            path: Some(path.into()),
            ..MemorySource::default()
        }
    }

    #[test]
    fn valid_learned_memory() {
        assert!(draft().problems().is_empty(), "{:?}", draft().problems());
    }

    #[test]
    fn bounds_and_blank_fields() {
        let mut d = draft();
        d.title = " ".into();
        d.content = "x".repeat(MAX_CONTENT_CHARS + 1);
        d.confidence = Some(2.0);
        let p = d.problems();
        assert_eq!(p.len(), 3, "{p:?}");
        assert!(p.iter().any(|m| m.contains("not transcripts")));
    }

    #[test]
    fn category_source_requirements() {
        let mut d = draft();
        d.category = MemoryCategory::Observed;
        assert!(d.problems().iter().any(|m| m.contains("must cite a file")));
        d.sources = vec![file_source("src/users/model.ts")];
        assert!(d.problems().is_empty(), "{:?}", d.problems());

        d.category = MemoryCategory::Derived;
        d.sources = vec![MemorySource {
            kind: Some(SourceKind::Note),
            note: Some("discussion".into()),
            ..MemorySource::default()
        }];
        assert!(d.problems().iter().any(|m| m.contains("derived memories")));
    }

    #[test]
    fn source_validation() {
        let mut d = draft();
        d.sources = vec![
            file_source("../etc/passwd"),
            MemorySource {
                kind: Some(SourceKind::Url),
                uri: Some("file:///etc/passwd".into()),
                ..MemorySource::default()
            },
            MemorySource {
                kind: Some(SourceKind::Commit),
                repository_id: Some(RepositoryId::new("backend").unwrap()),
                commit_sha: Some("not-hex".into()),
                ..MemorySource::default()
            },
            MemorySource {
                kind: Some(SourceKind::Symbol),
                repository_id: Some(RepositoryId::new("backend").unwrap()),
                path: Some("src/a.ts".into()),
                lines: Some((5, 2)),
                ..MemorySource::default()
            },
        ];
        let p = d.problems();
        assert_eq!(p.len(), 5, "{p:?}");
    }

    #[test]
    fn rejects_secrets() {
        let mut d = draft();
        d.content = "Staging uses DB_PASSWORD=correct-horse-battery-staple".into();
        assert!(d.problems().iter().any(|m| m.contains("credentials")));
        let mut d = draft();
        d.sources = vec![MemorySource {
            kind: Some(SourceKind::Url),
            uri: Some("https://bob:hunter22@example.com/x".into()),
            ..MemorySource::default()
        }];
        assert!(d.problems().iter().any(|m| m.contains("credentials")));
    }

    #[test]
    fn scope_validation() {
        let mut d = draft();
        d.scope = MemoryScope::Package {
            repository_id: RepositoryId::new("backend").unwrap(),
            path: "../x".into(),
        };
        assert_eq!(d.problems().len(), 1);
        d.scope = MemoryScope::Task { task: " ".into() };
        assert_eq!(d.problems().len(), 1);
        assert_eq!(MemoryScope::Workspace.kind_str(), "workspace");
    }

    #[test]
    fn package_scope_covers_its_directory_only() {
        let repo = RepositoryId::new("app").unwrap();
        let scope = |path: &str| MemoryScope::Package {
            repository_id: repo.clone(),
            path: path.into(),
        };
        for package in ["src/api", "src/api/", "./src/api"] {
            assert!(
                scope(package).covers(&repo, "src/api/users.ts"),
                "{package}"
            );
        }
        assert!(scope("src/api.ts").covers(&repo, "src/api.ts"));
        assert!(scope(".").covers(&repo, "src/api.ts"));
        assert!(!scope("src/api").covers(&repo, "src/apiary/a.ts"));
        assert!(!scope("src/api").covers(&RepositoryId::new("other").unwrap(), "src/api/a.ts"));
        assert!(!MemoryScope::Workspace.covers(&repo, "src/api/a.ts"));
    }

    #[test]
    fn package_scope_globs() {
        let repo = RepositoryId::new("app").unwrap();
        let covers = |pattern: &str, path: &str| {
            MemoryScope::Package {
                repository_id: repo.clone(),
                path: pattern.into(),
            }
            .covers(&repo, path)
        };
        assert!(covers("packages/*", "packages/api/src/a.ts"));
        assert!(covers("packages/*/src", "packages/api/src/a.ts"));
        assert!(covers("**/*.test.ts", "a.test.ts"));
        assert!(covers("**/*.test.ts", "src/deep/a.test.ts"));
        assert!(covers("src/**/api", "src/api/a.ts"));
        assert!(covers("src/*-service", "src/auth-service/a.ts"));
        assert!(!covers("src/*.ts", "src/deep/a.ts"));
        assert!(!covers("packages/*/src", "packages/api/test/a.ts"));
        assert!(!covers("**/*.test.ts", "src/a.ts"));
        assert!(!covers("packages/*", "packages"));
    }

    #[test]
    fn wire_names_are_stable() {
        assert_eq!(
            serde_json::to_value(MemoryType::KnownBug).unwrap(),
            "known_bug"
        );
        assert_eq!(
            serde_json::to_value(MemoryCategory::Observed).unwrap(),
            "observed"
        );
        let scope = MemoryScope::Repository {
            repository_id: RepositoryId::new("backend").unwrap(),
        };
        assert_eq!(
            serde_json::to_value(&scope).unwrap(),
            serde_json::json!({"kind": "repository", "repository_id": "backend"})
        );
        assert_eq!(MemoryType::ALL.len(), 9);
    }
}
