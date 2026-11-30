//! Rows returned by the native search store. Results are always restricted
//! to each repository's **current** (last complete) snapshot.

use barnhouse_shared::Uid;
use serde::{Deserialize, Serialize};

use crate::index::{ExtractionMethod, FileStatus, ImportKind, Language, SymbolKind};
use crate::repository::RepositoryId;

/// Parameters for a native symbol or file search.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StoreSearch {
    /// Search terms; all must match (case-insensitive substring).
    pub terms: Vec<String>,
    /// The full query text, used to rank exact name matches first.
    pub exact: String,
    /// Empty means all repositories.
    pub repositories: Vec<RepositoryId>,
    /// Symbol kinds to include (symbol search only); empty means all.
    pub kinds: Vec<SymbolKind>,
    pub languages: Vec<Language>,
    /// Repository-relative path prefix.
    pub path_prefix: Option<String>,
    pub limit: u32,
    pub offset: u32,
}

/// Where a row came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotRef {
    pub repository_id: RepositoryId,
    pub snapshot_id: Uid,
    pub commit_sha: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SymbolHit {
    pub snapshot: SnapshotRef,
    pub path: String,
    pub language: Language,
    pub name: String,
    pub qualified_name: String,
    pub kind: SymbolKind,
    pub start_line: u32,
    pub end_line: u32,
    pub signature: Option<String>,
    pub method: ExtractionMethod,
    pub confidence: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileHit {
    pub snapshot: SnapshotRef,
    pub path: String,
    pub language: Language,
    pub status: FileStatus,
    pub error: Option<String>,
    /// BLAKE3 of the indexed file version (empty if unreadable when indexed).
    pub content_hash: String,
}

/// A route registration (API endpoint symbol) in a repository's current snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndpointRow {
    pub path: String,
    pub line: u32,
    /// Upper-case HTTP method.
    pub http_method: String,
    /// Normalized route pattern.
    pub pattern: String,
}

/// An outgoing HTTP call in a repository's current snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiCallRow {
    pub path: String,
    pub line: u32,
    pub http_method: String,
    pub pattern: String,
    pub client: String,
}

/// One import statement of a file in a current snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportRow {
    pub path: String,
    pub specifier: String,
    pub kind: ImportKind,
    pub type_only: bool,
    pub line: u32,
}
