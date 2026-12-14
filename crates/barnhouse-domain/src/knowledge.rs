//! Provider-neutral code-intelligence backends.
//!
//! Barnhouse consumes repository knowledge (search, symbols, dependencies,
//! impact, changes) through [`KnowledgeBackend`]s: the native index, optional
//! external engines such as codebase-memory-mcp, and future providers.
//!
//! Design rules:
//! - **Capabilities are data.** A backend declares what it supports in its
//!   [`BackendDescriptor`]; it never implements stubs for the rest. Every
//!   optional capability trait is reached through an accessor that defaults to
//!   `None`. [`descriptor_problems`] checks that the two agree.
//! - **Evidence carries provenance.** Every result is an [`EvidenceItem`] that
//!   names the backend and version, the source state, the evidence class and,
//!   only when the backend supplies one, a confidence.
//! - **No backend-specific types cross this boundary.** External identifiers
//!   travel as opaque strings.
//!
//! See `docs/architecture/COMPETITIVE_ASSESSMENT_CODEBASE_MEMORY.md` §5.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::PathBuf;

use barnhouse_shared::{CancelToken, Slug, SlugError, Timestamp, Uid};
use serde::{Deserialize, Serialize};

use crate::index::{Language, SymbolKind};
use crate::repository::RepositoryId;

/// Maximum characters in an [`EvidenceItem::summary`].
pub const MAX_SUMMARY_CHARS: usize = 500;
/// Maximum items a single page may hold.
pub const MAX_PAGE_SIZE: u32 = 200;
/// Maximum traversal depth any request may ask for.
pub const MAX_TRACE_DEPTH: u8 = 15;

string_enum! {
    /// A capability a backend may offer. Each variant has exactly one
    /// accessor on [`KnowledgeBackend`].
    Capability {
        SymbolSearch => "symbol_search",
        TextSearch => "text_search",
        FileSearch => "file_search",
        SymbolLookup => "symbol_lookup",
        Snippet => "snippet",
        DependencyTrace => "dependency_trace",
        ImpactAnalysis => "impact_analysis",
        ChangeDetection => "change_detection",
        IndexCoverage => "index_coverage",
        Indexing => "indexing",
    }
}

string_enum! {
    /// How strongly a fact is grounded.
    EvidenceClass {
        /// Read directly from source, configuration, Git or runtime traces.
        Observed => "observed",
        /// Produced by analysis of observed facts (e.g. type-resolved calls).
        Derived => "derived",
        /// A plausible but unproven relationship (heuristics, ambiguous matches).
        Inferred => "inferred",
        /// Declared by a contract (OpenAPI, protobuf, schemas).
        Contract => "contract",
    }
}

string_enum! {
    /// Freshness of evidence relative to the current working tree.
    EvidenceFreshness {
        Fresh => "fresh",
        Stale => "stale",
        /// Uncommitted changes exist; content may differ.
        Dirty => "dirty",
        Unknown => "unknown",
    }
}

string_enum! {
    /// Traversal direction.
    Direction {
        /// What the start node depends on / calls.
        Outgoing => "outgoing",
        /// What depends on / calls the start node.
        Incoming => "incoming",
        Both => "both",
    }
}

/// Stable backend identifier (slug rules), e.g. `native`, `codebase-memory`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BackendId(Slug);

impl BackendId {
    pub fn new(value: impl Into<String>) -> Result<Self, SlugError> {
        Slug::new(value).map(Self)
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl fmt::Display for BackendId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Languages a capability covers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "languages")]
pub enum LanguageSupport {
    All,
    Only(BTreeSet<Language>),
}

impl LanguageSupport {
    /// `None` means "language not relevant to this request".
    pub fn covers(&self, language: Option<Language>) -> bool {
        match (self, language) {
            (LanguageSupport::All, _) | (_, None) => true,
            (LanguageSupport::Only(set), Some(l)) => set.contains(&l),
        }
    }
}

/// Declared limits of a capability.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    pub max_page_size: Option<u32>,
    pub max_depth: Option<u8>,
}

/// What a backend says about one capability.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityInfo {
    pub languages: LanguageSupport,
    /// Whether results may span repositories.
    pub cross_repository: bool,
    pub limits: Limits,
    /// Caveats surfaced to users, e.g. "heuristic" or "requires a cross-repository run".
    pub notes: Vec<String>,
}

impl CapabilityInfo {
    pub fn all_languages() -> Self {
        Self {
            languages: LanguageSupport::All,
            cross_repository: false,
            limits: Limits::default(),
            notes: Vec::new(),
        }
    }

    pub fn languages(languages: impl IntoIterator<Item = Language>) -> Self {
        Self {
            languages: LanguageSupport::Only(languages.into_iter().collect()),
            ..Self::all_languages()
        }
    }
}

/// Identity and declared capabilities of a backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendDescriptor {
    pub id: BackendId,
    pub display_name: String,
    /// Version reported by the backend itself.
    pub version: String,
    pub capabilities: BTreeMap<Capability, CapabilityInfo>,
}

impl BackendDescriptor {
    pub fn capability(&self, capability: Capability) -> Option<&CapabilityInfo> {
        self.capabilities.get(&capability)
    }

    pub fn supports(&self, capability: Capability, language: Option<Language>) -> bool {
        self.capability(capability)
            .is_some_and(|c| c.languages.covers(language))
    }
}

/// Current usability of a backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state", content = "reason")]
pub enum BackendHealth {
    Available,
    /// Usable with caveats (e.g. stale index, partial coverage).
    Degraded(String),
    Unavailable(String),
}

impl BackendHealth {
    pub fn is_usable(&self) -> bool {
        !matches!(self, BackendHealth::Unavailable(_))
    }
}

/// A Barnhouse repository as seen by a backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepositoryRef {
    pub id: RepositoryId,
    /// Canonical absolute root.
    pub root: PathBuf,
}

/// How a Barnhouse repository is known to a backend (e.g. a CBM project name).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendBinding {
    pub backend: BackendId,
    pub repository_id: RepositoryId,
    /// Opaque backend identifier for the repository.
    pub external_ref: String,
    pub verified_at: Option<Timestamp>,
}

/// The source state a piece of evidence was derived from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum SourceState {
    /// A Barnhouse index snapshot.
    Snapshot {
        snapshot_id: Uid,
        commit_sha: Option<String>,
    },
    /// A Git commit, when the backend reports only that.
    Commit {
        sha: String,
    },
    /// A backend-defined index generation (opaque).
    Generation {
        value: String,
    },
    Unknown,
}

/// Freshness of a backend's index for one repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendFreshness {
    pub freshness: EvidenceFreshness,
    pub source_state: SourceState,
    pub detail: String,
}

/// A node reference in a backend's knowledge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum NodeRef {
    File {
        repository_id: RepositoryId,
        path: String,
    },
    Symbol {
        repository_id: RepositoryId,
        qualified_name: String,
        path: Option<String>,
    },
    /// A node only the backend can interpret (e.g. a CBM node id).
    External {
        backend: BackendId,
        native_ref: String,
    },
}

impl NodeRef {
    /// The short human form: `repo:path`, `repo:path#symbol` (`repo#symbol`
    /// without a path), or an external node's own reference.
    pub fn label(&self) -> String {
        match self {
            Self::File {
                repository_id,
                path,
            } => format!("{repository_id}:{path}"),
            Self::Symbol {
                repository_id,
                qualified_name,
                path,
            } => match path {
                Some(p) => format!("{repository_id}:{p}#{qualified_name}"),
                None => format!("{repository_id}#{qualified_name}"),
            },
            Self::External { native_ref, .. } => native_ref.clone(),
        }
    }
}

/// One normalized, provenance-carrying fact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EvidenceItem {
    pub backend: BackendId,
    pub backend_version: String,
    /// Stable reference for follow-up requests. Symbols and files use the
    /// backend-neutral forms from [`symbol_ref`] and [`file_ref`], so the same
    /// code element has the same reference whichever backend found it; other
    /// nodes may use backend-defined strings.
    pub native_ref: Option<String>,
    pub repository_id: RepositoryId,
    pub path: Option<String>,
    /// 1-based inclusive line range.
    pub lines: Option<(u32, u32)>,
    pub source_state: SourceState,
    pub evidence: EvidenceClass,
    /// Extraction method as named by the backend (e.g. `syntactic`, `lsp`, `heuristic`, `trace`).
    pub method: String,
    /// 0–1 when the backend supplies one; never invented.
    pub confidence: Option<f64>,
    pub freshness: EvidenceFreshness,
    /// Bounded human-readable description (no source bodies).
    pub summary: String,
}

impl EvidenceItem {
    /// Violations of the evidence contract; empty means valid.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(c) = self.confidence
            && !(0.0..=1.0).contains(&c)
        {
            out.push(format!("confidence {c} is outside 0..=1"));
        }
        if let Some((start, end)) = self.lines
            && (start == 0 || end < start)
        {
            out.push(format!("invalid line range {start}-{end}"));
        }
        if self.summary.chars().count() > MAX_SUMMARY_CHARS {
            out.push(format!("summary exceeds {MAX_SUMMARY_CHARS} characters"));
        }
        if self.method.trim().is_empty() {
            out.push("method must not be empty".into());
        }
        if self.lines.is_some() && self.path.is_none() {
            out.push("line range without a path".into());
        }
        out
    }
}

/// Backend-neutral symbol reference: `repo:path#Qualified.Name`, where the
/// qualified name is relative to the file (e.g. `UserService.list`).
pub fn symbol_ref(repository: &RepositoryId, path: &str, qualified_name: &str) -> String {
    format!("{repository}:{path}#{qualified_name}")
}

/// Backend-neutral file reference: `repo:path`.
pub fn file_ref(repository: &RepositoryId, path: &str) -> String {
    format!("{repository}:{path}")
}

/// Split a [`symbol_ref`] into `(repository, path, qualified_name)`.
pub fn parse_symbol_ref(reference: &str) -> Option<(&str, &str, &str)> {
    let (repo, rest) = reference.split_once(':')?;
    let (path, name) = rest.split_once('#')?;
    (!repo.is_empty() && !path.is_empty() && !name.is_empty()).then_some((repo, path, name))
}

/// A bounded page of results.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page<T> {
    pub items: Vec<T>,
    /// Opaque cursor for the next page, if any.
    pub next_cursor: Option<String>,
    /// Total matches when the backend knows it.
    pub total: Option<u64>,
}

impl<T> Page<T> {
    pub fn empty() -> Self {
        Self {
            items: Vec::new(),
            next_cursor: None,
            total: Some(0),
        }
    }
}

/// Common paging and scoping for queries.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryScope {
    /// Empty means all repositories bound to the backend.
    pub repositories: Vec<RepositoryId>,
    pub languages: Vec<Language>,
    pub path_prefix: Option<String>,
    pub limit: u32,
    pub cursor: Option<String>,
}

impl QueryScope {
    /// Problems with the scope; empty means valid.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.limit == 0 || self.limit > MAX_PAGE_SIZE {
            out.push(format!("limit must be between 1 and {MAX_PAGE_SIZE}"));
        }
        if let Some(p) = &self.path_prefix
            && (p.starts_with('/') || p.split('/').any(|s| s == ".."))
        {
            out.push("path_prefix must be repository-relative without `..`".into());
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SymbolQuery {
    pub text: String,
    pub kinds: Vec<SymbolKind>,
    pub scope: QueryScope,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextQuery {
    pub text: String,
    pub scope: QueryScope,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileQuery {
    pub text: String,
    pub scope: QueryScope,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceRequest {
    pub start: NodeRef,
    pub direction: Direction,
    pub depth: u8,
    /// Relationship names to follow; empty means all the backend supports.
    pub relationships: Vec<String>,
    pub limit: u32,
}

impl TraceRequest {
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.depth == 0 || self.depth > MAX_TRACE_DEPTH {
            out.push(format!("depth must be between 1 and {MAX_TRACE_DEPTH}"));
        }
        if self.limit == 0 || self.limit > MAX_PAGE_SIZE {
            out.push(format!("limit must be between 1 and {MAX_PAGE_SIZE}"));
        }
        out
    }
}

/// One hop found by a trace or impact analysis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TraceStep {
    pub from: NodeRef,
    pub to: NodeRef,
    /// Relationship as named by the backend (e.g. `IMPORTS`, `CALLS`).
    pub relationship: String,
    pub depth: u8,
    pub evidence: EvidenceItem,
    /// The weakest evidence class on the path from the start through this
    /// step. Filled in by Barnhouse, not by backends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_evidence: Option<EvidenceClass>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImpactRequest {
    pub targets: Vec<NodeRef>,
    pub depth: u8,
    pub limit: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeRequest {
    pub repository: RepositoryRef,
    /// Base revision; `None` means "uncommitted changes".
    pub since: Option<String>,
    pub limit: u32,
}

/// Indexing state reported by a backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendIndexState {
    pub repository_id: RepositoryId,
    pub freshness: BackendFreshness,
    pub detail: String,
}

/// Coverage gaps for paths (e.g. skipped or partially parsed files).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoverageGap {
    pub repository_id: RepositoryId,
    pub path: String,
    pub reason: String,
}

#[derive(Debug, thiserror::Error)]
pub enum BackendError {
    #[error("backend unavailable: {0}")]
    Unavailable(String),
    #[error("capability `{0}` is not supported by this backend")]
    Unsupported(Capability),
    #[error("repository `{0}` is not indexed by this backend")]
    NotIndexed(RepositoryId),
    #[error("invalid request: {0}")]
    InvalidRequest(String),
    #[error("backend timed out after {0}s")]
    Timeout(u64),
    #[error("cancelled")]
    Cancelled,
    /// The backend's responses no longer match the expected contract.
    #[error("backend contract mismatch: {0}")]
    Contract(String),
    #[error("backend error: {0}")]
    Backend(String),
}

pub type BackendResult<T> = Result<T, BackendError>;

pub trait SymbolSearch {
    fn search_symbols(
        &self,
        query: &SymbolQuery,
        cancel: &CancelToken,
    ) -> BackendResult<Page<EvidenceItem>>;
}

pub trait TextSearch {
    fn search_text(
        &self,
        query: &TextQuery,
        cancel: &CancelToken,
    ) -> BackendResult<Page<EvidenceItem>>;
}

pub trait FileSearch {
    fn search_files(
        &self,
        query: &FileQuery,
        cancel: &CancelToken,
    ) -> BackendResult<Page<EvidenceItem>>;
}

pub trait SymbolLookup {
    /// Exact lookup by qualified name, optionally within one repository.
    fn lookup_symbol(
        &self,
        qualified_name: &str,
        repository: Option<&RepositoryId>,
        cancel: &CancelToken,
    ) -> BackendResult<Vec<EvidenceItem>>;
}

pub trait SnippetSource {
    /// Bounded source text for a node, read at query time.
    fn snippet(
        &self,
        node: &NodeRef,
        max_lines: u32,
        cancel: &CancelToken,
    ) -> BackendResult<Option<(EvidenceItem, String)>>;
}

pub trait DependencyTrace {
    fn trace(&self, request: &TraceRequest, cancel: &CancelToken)
    -> BackendResult<Page<TraceStep>>;

    /// Hint: depth-1 traces from these file nodes follow. A backend may read
    /// what they need together instead of per call. Never changes results,
    /// and may do nothing.
    fn prepare_file_traces(&self, _files: &[NodeRef], _cancel: &CancelToken) {}
}

pub trait ImpactAnalysis {
    fn impact(
        &self,
        request: &ImpactRequest,
        cancel: &CancelToken,
    ) -> BackendResult<Page<TraceStep>>;
}

pub trait ChangeDetection {
    fn changes(
        &self,
        request: &ChangeRequest,
        cancel: &CancelToken,
    ) -> BackendResult<Page<EvidenceItem>>;
}

pub trait IndexCoverage {
    fn coverage_gaps(
        &self,
        repository: &RepositoryRef,
        paths: &[String],
        cancel: &CancelToken,
    ) -> BackendResult<Vec<CoverageGap>>;
}

pub trait BackendIndexing {
    /// Bring the backend's index for a repository up to date.
    fn ensure_indexed(
        &self,
        repository: &RepositoryRef,
        cancel: &CancelToken,
    ) -> BackendResult<BackendIndexState>;
}

/// A code-intelligence provider. Implement the core methods and only the
/// capability accessors the backend genuinely supports.
pub trait KnowledgeBackend {
    fn descriptor(&self) -> &BackendDescriptor;
    fn health(&self) -> BackendHealth;
    /// How `repository` is known to this backend, if at all.
    fn binding(&self, repository: &RepositoryRef) -> BackendResult<Option<BackendBinding>>;
    fn freshness(&self, repository: &RepositoryRef) -> BackendResult<BackendFreshness>;

    fn symbol_search(&self) -> Option<&dyn SymbolSearch> {
        None
    }
    fn text_search(&self) -> Option<&dyn TextSearch> {
        None
    }
    fn file_search(&self) -> Option<&dyn FileSearch> {
        None
    }
    fn symbol_lookup(&self) -> Option<&dyn SymbolLookup> {
        None
    }
    fn snippets(&self) -> Option<&dyn SnippetSource> {
        None
    }
    fn dependency_trace(&self) -> Option<&dyn DependencyTrace> {
        None
    }
    fn impact_analysis(&self) -> Option<&dyn ImpactAnalysis> {
        None
    }
    fn change_detection(&self) -> Option<&dyn ChangeDetection> {
        None
    }
    fn index_coverage(&self) -> Option<&dyn IndexCoverage> {
        None
    }
    fn indexing(&self) -> Option<&dyn BackendIndexing> {
        None
    }
}

/// Whether `backend` exposes an implementation for `capability`.
pub fn has_accessor(backend: &dyn KnowledgeBackend, capability: Capability) -> bool {
    match capability {
        Capability::SymbolSearch => backend.symbol_search().is_some(),
        Capability::TextSearch => backend.text_search().is_some(),
        Capability::FileSearch => backend.file_search().is_some(),
        Capability::SymbolLookup => backend.symbol_lookup().is_some(),
        Capability::Snippet => backend.snippets().is_some(),
        Capability::DependencyTrace => backend.dependency_trace().is_some(),
        Capability::ImpactAnalysis => backend.impact_analysis().is_some(),
        Capability::ChangeDetection => backend.change_detection().is_some(),
        Capability::IndexCoverage => backend.index_coverage().is_some(),
        Capability::Indexing => backend.indexing().is_some(),
    }
}

/// Contract check every backend implementation must pass in its tests:
/// advertised capabilities and implemented accessors must match exactly.
pub fn descriptor_problems(backend: &dyn KnowledgeBackend) -> Vec<String> {
    let descriptor = backend.descriptor();
    Capability::ALL
        .iter()
        .filter_map(|&cap| {
            let advertised = descriptor.capabilities.contains_key(&cap);
            match (advertised, has_accessor(backend, cap)) {
                (true, false) => Some(format!(
                    "`{}` advertises {cap} but does not implement it",
                    descriptor.id
                )),
                (false, true) => Some(format!(
                    "`{}` implements {cap} but does not advertise it",
                    descriptor.id
                )),
                _ => None,
            }
        })
        .collect()
}

/// Pick the first usable backend (in priority order) that supports
/// `capability` for `language`. Returns its index in `candidates`.
pub fn select_backend(
    candidates: &[(&BackendDescriptor, &BackendHealth)],
    capability: Capability,
    language: Option<Language>,
) -> Option<usize> {
    candidates
        .iter()
        .position(|(d, h)| h.is_usable() && d.supports(capability, language))
}

#[cfg(test)]
mod tests;
