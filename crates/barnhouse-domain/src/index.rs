//! Indexing domain types: languages, extracted symbols, imports, exports and
//! snapshots. Extraction is *syntactic*: an import edge records what the
//! source text says, not a proven runtime dependency.

use barnhouse_shared::{Timestamp, Uid};
use serde::{Deserialize, Serialize};

use crate::repository::RepositoryId;

string_enum! {
    /// Detected source language. Only some languages have parsers; the rest
    /// still receive file metadata and content hashes.
    Language {
        TypeScript => "typescript",
        JavaScript => "javascript",
        Python => "python",
        Go => "go",
        Rust => "rust",
        Java => "java",
        CSharp => "csharp",
        Php => "php",
        C => "c",
        Cpp => "cpp",
        Json => "json",
        Yaml => "yaml",
        Toml => "toml",
        Markdown => "markdown",
        Html => "html",
        Css => "css",
        Shell => "shell",
        Sql => "sql",
        Other => "other",
    }
}

string_enum! {
    /// Symbol kinds (spec §4).
    SymbolKind {
        File => "file",
        Module => "module",
        Namespace => "namespace",
        Class => "class",
        Interface => "interface",
        Function => "function",
        Method => "method",
        Constructor => "constructor",
        Variable => "variable",
        Constant => "constant",
        Type => "type",
        Enum => "enum",
        Property => "property",
        ApiEndpoint => "api_endpoint",
    }
}

string_enum! {
    /// Per-file indexing outcome.
    FileStatus {
        Parsed => "parsed",
        ParsedWithErrors => "parsed_with_errors",
        Unsupported => "unsupported",
        SkippedLarge => "skipped_large",
        SkippedBinary => "skipped_binary",
        Failed => "failed",
    }
}

string_enum! {
    ImportKind {
        Static => "static",
        Dynamic => "dynamic",
        Require => "require",
        ReExport => "reexport",
    }
}

string_enum! {
    ExportKind {
        Named => "named",
        Default => "default",
        ReExport => "reexport",
        All => "all",
        CommonJs => "commonjs",
    }
}

string_enum! {
    /// How a fact was extracted; drives its confidence.
    ExtractionMethod {
        /// Directly from the syntax tree (high confidence about the text).
        Syntactic => "syntactic",
        /// Pattern-based guess (e.g. `app.get('/x', ...)` as an endpoint).
        Heuristic => "heuristic",
    }
}

string_enum! {
    SnapshotStatus {
        Running => "running",
        Complete => "complete",
        Failed => "failed",
        Cancelled => "cancelled",
        /// A running snapshot whose process died; detected on the next run.
        Interrupted => "interrupted",
    }
}

string_enum! {
    /// Freshness of a repository's current snapshot against live Git state.
    IndexFreshness {
        /// Indexed at the current HEAD with a clean working tree.
        Fresh => "fresh",
        /// HEAD or the parser version changed since the snapshot.
        Stale => "stale",
        /// Uncommitted changes exist (now or when indexed); content may differ.
        Dirty => "dirty",
        NeverIndexed => "never_indexed",
        /// The repository could not be inspected.
        Unavailable => "unavailable",
    }
}

/// The part of the live Git state that [`classify_index_freshness`] reads:
/// the HEAD commit and whether the working tree has changes.
#[derive(Debug, Clone, Copy)]
pub struct LiveGitState<'a> {
    pub head_commit: Option<&'a str>,
    pub changes: &'a crate::WorkingTreeChanges,
}

impl<'a> From<&'a crate::git::GitSnapshot> for LiveGitState<'a> {
    fn from(g: &'a crate::git::GitSnapshot) -> Self {
        Self {
            head_commit: g.head_commit.as_deref(),
            changes: &g.changes,
        }
    }
}

impl<'a> From<&'a crate::ports::WorkingState> for LiveGitState<'a> {
    fn from(w: &'a crate::ports::WorkingState) -> Self {
        Self {
            head_commit: w.head_commit.as_deref(),
            changes: &w.changes,
        }
    }
}

/// Classify a snapshot's freshness. `live` is the current Git state (`None`
/// if it could not be inspected); `parser_version` is the running parser's.
pub fn classify_index_freshness(
    current: Option<&SnapshotSummary>,
    live: Option<LiveGitState<'_>>,
    parser_version: &str,
) -> (IndexFreshness, &'static str) {
    match (current, live) {
        (None, _) => (IndexFreshness::NeverIndexed, "no complete snapshot"),
        (Some(_), None) => (
            IndexFreshness::Unavailable,
            "repository could not be inspected",
        ),
        (Some(c), Some(g)) => {
            if c.parser_version != parser_version {
                (
                    IndexFreshness::Stale,
                    "indexed with an older parser version; re-index",
                )
            } else if c.commit_sha.as_deref() != g.head_commit {
                (IndexFreshness::Stale, "HEAD changed since indexing")
            } else if !g.changes.is_clean() || c.dirty {
                (
                    IndexFreshness::Dirty,
                    "uncommitted changes; indexed content may differ from the working tree",
                )
            } else {
                (IndexFreshness::Fresh, "indexed at HEAD")
            }
        }
    }
}

impl FileStatus {
    pub fn is_parsed(&self) -> bool {
        matches!(self, FileStatus::Parsed | FileStatus::ParsedWithErrors)
    }
}

/// A symbol extracted from one file. `local_id`/`parent` are indices into the
/// file's symbol list (parents always precede children).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtractedSymbol {
    pub local_id: u32,
    pub parent: Option<u32>,
    pub name: String,
    /// Dotted path within the file, e.g. `UserService.create`.
    pub qualified_name: String,
    pub kind: SymbolKind,
    /// 1-based, inclusive.
    pub start_line: u32,
    pub end_line: u32,
    /// Declaration header with whitespace collapsed (bounded length).
    pub signature: Option<String>,
    /// BLAKE3 of the symbol's source text.
    pub content_hash: String,
    pub method: ExtractionMethod,
    pub confidence: f64,
    pub metadata: serde_json::Value,
}

/// One binding introduced by an import (`imported` is `default`, `*` or a name).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportBinding {
    pub imported: String,
    pub local: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtractedImport {
    /// Module specifier exactly as written (e.g. `./user`, `react`).
    pub specifier: String,
    pub kind: ImportKind,
    pub type_only: bool,
    pub bindings: Vec<ImportBinding>,
    pub line: u32,
    pub method: ExtractionMethod,
    pub confidence: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtractedExport {
    /// Exported name (`default`, `*`, or an identifier).
    pub name: String,
    /// Local binding, when different from `name`.
    pub local_name: Option<String>,
    pub kind: ExportKind,
    /// Source module for re-exports.
    pub source: Option<String>,
    pub line: u32,
    pub method: ExtractionMethod,
    pub confidence: f64,
}

/// A call site: `name(…)` or `receiver.name(…)`. Resolution to a symbol
/// happens at query time (same file, imported names, `self`/`this`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractedCall {
    /// Innermost enclosing function, method or class (`local_id`); `None` at
    /// module level.
    pub caller: Option<u32>,
    /// The called name (last segment), e.g. `findPage`.
    pub name: String,
    /// What it was called on, e.g. `this.repo`, `self`, `utils`; `None` for
    /// a plain call.
    pub receiver: Option<String>,
    pub line: u32,
}

/// An outgoing HTTP call found in client code (e.g. `fetch('/api/users')`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExtractedApiCall {
    /// Upper-case HTTP method.
    pub http_method: String,
    /// Normalized route pattern (see [`crate::api::normalize_route`]).
    pub pattern: String,
    /// Client expression, e.g. `fetch` or `axios.get`.
    pub client: String,
    pub line: u32,
    pub method: ExtractionMethod,
    pub confidence: f64,
}

/// Everything extracted from one file. Source text is never retained.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Extraction {
    pub symbols: Vec<ExtractedSymbol>,
    pub imports: Vec<ExtractedImport>,
    pub exports: Vec<ExtractedExport>,
    #[serde(default)]
    pub api_calls: Vec<ExtractedApiCall>,
    /// Number of syntax-error nodes recovered by the parser.
    pub error_count: u32,
    /// Call sites (syntactic; resolved to symbols at query time).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub calls: Vec<ExtractedCall>,
    /// Search terms: identifier parts and comment words, space-separated
    /// (see [`crate::search::search_tokens`]). Indexed in a contentless
    /// full-text index for ranking; never stored as text or returned.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub terms: String,
}

/// Metadata for an index snapshot of one repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotSummary {
    pub id: Uid,
    pub repository_id: RepositoryId,
    pub commit_sha: Option<String>,
    pub branch: Option<String>,
    /// The working tree had uncommitted changes when indexed; the snapshot
    /// reflects working-tree content, not the commit alone.
    pub dirty: bool,
    pub status: SnapshotStatus,
    pub file_count: u64,
    pub symbol_count: u64,
    pub parser_version: String,
    pub started_at: Timestamp,
    pub completed_at: Option<Timestamp>,
    pub error: Option<String>,
}

/// Parser coverage for one language within a snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanguageCoverage {
    pub language: Language,
    pub files: u64,
    pub parsed: u64,
    pub with_errors: u64,
    pub skipped: u64,
    pub symbols: u64,
}

/// A file version known from earlier runs, used for change detection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaselineFile {
    pub file_id: i64,
    pub path: String,
    pub content_hash: String,
    pub parser_version: String,
    pub size_bytes: u64,
    pub mtime_ns: Option<i64>,
    pub status: FileStatus,
}

/// Parameters of a snapshot being started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewSnapshot {
    pub id: Uid,
    pub job_id: Uid,
    pub repository_id: RepositoryId,
    pub commit_sha: Option<String>,
    pub branch: Option<String>,
    pub dirty: bool,
    pub parser_version: String,
    pub full_rebuild: bool,
    pub started_at: Timestamp,
}

/// A newly observed file version.
#[derive(Debug, Clone, PartialEq)]
pub struct IndexedFile {
    pub path: String,
    pub language: Language,
    pub content_hash: String,
    pub size_bytes: u64,
    pub mtime_ns: Option<i64>,
    pub status: FileStatus,
    pub parser_version: String,
    pub error: Option<String>,
    /// Present for parsed files.
    pub extraction: Option<Extraction>,
}

/// One file's membership in a snapshot.
// Entries are written in batches of 256, so the size gap between variants
// costs at most a few tens of KB per batch; boxing `New` would only add
// allocations.
#[expect(
    clippy::large_enum_variant,
    reason = "one variant is much larger; kept from the original allow"
)]
#[derive(Debug, Clone, PartialEq)]
pub enum SnapshotEntry {
    /// Unchanged since a baseline file version.
    Reused {
        file_id: i64,
        size_bytes: u64,
        mtime_ns: Option<i64>,
    },
    New(IndexedFile),
    /// An entry that need not be compared with the working tree before each
    /// query: `git status` will report any later change to it.
    Verified(Box<SnapshotEntry>),
}

/// Counters for an index job.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexCounters {
    /// Files included in the snapshot.
    pub seen: u64,
    pub parsed: u64,
    pub reused: u64,
    pub deleted: u64,
    /// Unsupported, large, binary or failed files (metadata only).
    pub skipped: u64,
    /// Secret-like files excluded entirely.
    pub excluded: u64,
}

/// A file as stored in a snapshot, with its extraction.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredFile {
    pub path: String,
    pub language: Language,
    pub status: FileStatus,
    pub content_hash: String,
    pub size_bytes: u64,
    pub error: Option<String>,
    pub extraction: Extraction,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_enums_round_trip() {
        for l in Language::ALL {
            assert_eq!(Language::parse(l.as_str()), Some(*l));
        }
        for k in SymbolKind::ALL {
            assert_eq!(SymbolKind::parse(k.as_str()), Some(*k));
        }
        for s in FileStatus::ALL {
            assert_eq!(FileStatus::parse(s.as_str()), Some(*s));
        }
        for s in SnapshotStatus::ALL {
            assert_eq!(SnapshotStatus::parse(s.as_str()), Some(*s));
        }
        assert_eq!(
            SymbolKind::ALL.len(),
            14,
            "spec §4 defines 14 initial symbol kinds"
        );
    }

    #[test]
    fn serde_matches_as_str() {
        let json = serde_json::to_string(&SymbolKind::ApiEndpoint).unwrap();
        assert_eq!(json, "\"api_endpoint\"");
        for l in Language::ALL {
            assert_eq!(
                serde_json::to_string(l).unwrap(),
                format!("\"{}\"", l.as_str())
            );
        }
    }
}
