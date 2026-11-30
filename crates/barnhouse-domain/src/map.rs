//! The workspace map: registered repositories and the relationships between
//! them, inferred from the native index (package imports and HTTP calls).

use barnhouse_shared::Timestamp;
use serde::{Deserialize, Serialize};

use crate::repository::RepositoryId;

/// Evidence listed per link; `count` gives the total.
pub const MAX_LINK_EVIDENCE: usize = 10;

string_enum! {
    LinkKind {
        /// A file imports a package declared by another repository's
        /// `package.json`.
        PackageImport => "package_import",
        /// An HTTP client call matches a route registered in another
        /// repository (same method and normalized path).
        HttpCall => "http_call",
    }
}

/// One repository on the map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepositoryNode {
    pub id: RepositoryId,
    /// Whether a complete native index snapshot exists.
    pub indexed: bool,
    pub commit_sha: Option<String>,
    pub files: u64,
    pub symbols: u64,
    /// Package names declared by `package.json` files in the repository.
    pub packages: Vec<String>,
    /// Route registrations found (e.g. `app.get('/users/:id', …)`).
    pub endpoints: u32,
    /// Outgoing HTTP calls found (e.g. `fetch('/api/users')`).
    pub http_calls: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkEvidence {
    /// File in the `from` repository.
    pub path: String,
    pub line: u32,
    /// The import specifier or client expression.
    pub detail: String,
    /// Where the target is defined in the `to` repository, when known.
    pub target_path: Option<String>,
    pub target_line: Option<u32>,
}

/// `from` depends on `to`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepositoryLink {
    pub from: RepositoryId,
    pub to: RepositoryId,
    pub kind: LinkKind,
    /// Package name, or `METHOD /normalized/path`.
    pub label: String,
    /// Number of matching import sites or call sites.
    pub count: u32,
    /// Always `inferred`: matched by name or route, not resolved by a build.
    pub evidence_class: String,
    pub confidence: f64,
    pub evidence: Vec<LinkEvidence>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceMap {
    pub repositories: Vec<RepositoryNode>,
    /// Sorted by `from`, `to`, kind, label.
    pub links: Vec<RepositoryLink>,
    /// Caveats, e.g. repositories that are not indexed.
    pub notes: Vec<String>,
    pub generated_at: Timestamp,
}
