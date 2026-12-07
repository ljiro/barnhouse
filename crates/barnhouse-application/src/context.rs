//! Context Intelligence: compile bounded, explainable, source-backed
//! context packets for a task. Deterministic for a given index state,
//! memory state and request; offline; no model calls.
//!
//! Pipeline: terms → candidate repositories → symbol and file search per
//! term (via knowledge backends) → seeds → one-hop import expansion →
//! applicable approved memories → freshness → weighted ranking → de-dup →
//! token estimation → budget (mandatory items kept) → provenance → persist.

use std::collections::{BTreeMap, BTreeSet};

use barnhouse_config::{self as config, Config};
use barnhouse_context::{
    Candidate, Location, estimate_text, extract_terms, render_item, render_markdown, select,
};
use barnhouse_domain::context::{
    ContextFeedback, ContextItem, ContextPacket, ContextRequest, FeedbackRating, ItemKind,
    MemoryEvidence, ScoreBreakdown, ScoreWeights, TOKEN_ESTIMATION_METHOD,
};
use barnhouse_domain::history::HistoryQuery;
use barnhouse_domain::knowledge::{
    BackendError, BackendHealth, Capability, Direction, EvidenceClass, EvidenceFreshness,
    EvidenceItem, FileQuery, KnowledgeBackend, NodeRef, QueryScope, SourceState, SymbolQuery,
    TextQuery, TraceRequest, file_ref, parse_symbol_ref,
};
use barnhouse_domain::memory::{
    Actor, MemoryQuery, MemoryRecord, MemoryScope, MemoryStatus, MemoryType, MemoryVerification,
};
use barnhouse_domain::ports::{
    ContextStore, GitInspector, HistoryStore, MemoryStore, OpenMode, StoreError, StoreProvider,
};
use barnhouse_domain::{Event, EventType, RepositoryId, WorkspaceId};
use barnhouse_knowledge::NATIVE_BACKEND_ID;
use barnhouse_shared::{CancelToken, Timestamp, Uid};
use barnhouse_workspace::WorkspaceLayout;
use serde::Serialize;

use crate::backends::{
    Attempt, Backends, any_answer, attempt, candidates as usable_backends, first_answer,
};
use crate::error::{AppError, AppResult};
use crate::knowledge::{repo_id, resolve_node};

/// Smallest budget that leaves room for a useful packet.
pub const MIN_TOKEN_BUDGET: u32 = 200;
const SYMBOLS_PER_TERM: u32 = 8;
const FILES_PER_TERM: u32 = 5;
/// Files taken from the content (BM25) search of the whole task.
const CONTENT_FILES: u32 = 30;
/// Relevance multiplier for test files when the task is not about tests.
const TEST_FILE_WEIGHT: f64 = 0.6;
/// Floor of the repository-affinity multiplier (a repository the task's
/// terms barely point to keeps at least this share of its relevance).
const AFFINITY_FLOOR: f64 = 0.5;
const MEMORIES_PER_TERM: u32 = 10;
/// Candidates whose snippets are read (by provisional score).
const MAX_SYMBOL_CANDIDATES: usize = 40;
const MAX_FILE_CANDIDATES: usize = 30;
/// Code hits expanded through imports.
const EXPANSION_SOURCES: usize = 5;
const SNIPPET_LINES: u32 = 60;
/// Exclusions listed in a packet (all are counted).
const MAX_LISTED_EXCLUSIONS: usize = 50;

// ---- similar past commits (`context.similar_commits`, Phase 29a) ----
//
// Files changed by past commits whose messages match the task are a second
// ranked list, fused with the search list. An offline experiment on 360
// benchmark tasks found reciprocal rank fusion with equal weights,
// `1/(60 + rank_search) + 1/(60 + rank_history)`, over the 10 best commits
// per repository (half-life 365 days) raised recall@10 by +0.087 and MRR by
// +0.091. With k = 60 a rank moves an RRF score little (rank 1 vs 10: ×1.15)
// while being in both lists doubles it, so a file both lists find outranks
// every file only one finds. [`fused_relevance`] keeps that property.
// The weights below are starting points for tuning with the evaluation
// harness.

/// Best-matching commits read per repository (the experiment's K).
const HISTORY_COMMITS: u32 = 10;
/// Recency half-life of commit scores, in days.
const HISTORY_HALF_LIFE_DAYS: f64 = 365.0;
/// Distinct files taken from the history list (as [`CONTENT_FILES`]).
const HISTORY_FILES: usize = 30;
/// Weight of the history list relative to the search list (1 = equal, as in
/// the experiment's RRF).
const HISTORY_WEIGHT: f64 = 1.0;
/// Share of a list's contribution earned by being in the list at all; the
/// rest comes from the rank. At 0.5 (with equal weights) a file found by
/// both lists scores at least 0.5 and one found by a single list at most
/// 0.5, as RRF's presence term dominates its rank term.
const AGREEMENT_FLOOR: f64 = 0.5;
/// Dependency proximity of a file found only through history (as an
/// import neighbor: related, not a direct match).
const HISTORY_PROXIMITY: f64 = 0.5;
/// Longest commit subject quoted in a reason.
const HISTORY_SUBJECT_CHARS: usize = 60;

#[derive(Debug, Clone)]
enum Payload {
    Code(Box<EvidenceItem>),
    Memory(Box<MemoryEvidence>),
}

/// Explanation of a stored packet.
#[derive(Debug, Clone, Serialize)]
pub struct PacketExplanation {
    pub packet: ContextPacket,
    pub feedback: Vec<ContextFeedback>,
}

/// An expansion and what it added relative to its parent.
#[derive(Debug, Clone, Serialize)]
pub struct ExpandedPacket {
    pub packet: ContextPacket,
    pub added: Vec<String>,
}

pub trait ContextService {
    /// Compile and persist a packet. The returned packet includes snippets.
    fn compile(
        &self,
        layout: &WorkspaceLayout,
        request: ContextRequest,
        cancel: &CancelToken,
    ) -> AppResult<ContextPacket>;
    /// The same packet without storing it (no explain, expand or feedback
    /// afterwards); for scripts and evaluation.
    fn compile_unstored(
        &self,
        layout: &WorkspaceLayout,
        request: ContextRequest,
        cancel: &CancelToken,
    ) -> AppResult<ContextPacket>;
    /// Scores, reasons, exclusions and feedback of a stored packet.
    fn explain(&self, layout: &WorkspaceLayout, reference: &str) -> AppResult<PacketExplanation>;
    /// Recompile a stored packet's request with more budget (default: double).
    fn expand(
        &self,
        layout: &WorkspaceLayout,
        reference: &str,
        extra_tokens: Option<u32>,
        cancel: &CancelToken,
    ) -> AppResult<ExpandedPacket>;
    fn feedback(
        &self,
        layout: &WorkspaceLayout,
        reference: &str,
        item_key: &str,
        rating: FeedbackRating,
        note: Option<String>,
        actor: &Actor,
    ) -> AppResult<ContextFeedback>;
}

#[derive(Debug, Clone)]
pub struct LocalContextService<P, G> {
    stores: P,
    git: G,
}

impl<P: StoreProvider<Store: crate::stores::ContextStores> + Clone, G: GitInspector + Clone>
    LocalContextService<P, G>
{
    pub fn new(stores: P, git: G) -> Self {
        Self { stores, git }
    }
}

fn weights(cfg: &Config) -> ScoreWeights {
    let w = cfg.context.clone().unwrap_or_default().ranking;
    ScoreWeights {
        relevance: w.relevance,
        dependency_proximity: w.dependency_proximity,
        freshness: w.freshness,
        memory_relevance: w.memory_relevance,
        source_confidence: w.source_confidence,
    }
}

fn freshness_value(f: EvidenceFreshness) -> f64 {
    match f {
        EvidenceFreshness::Fresh => 1.0,
        EvidenceFreshness::Dirty => 0.6,
        EvidenceFreshness::Unknown => 0.5,
        EvidenceFreshness::Stale => 0.3,
    }
}

fn verification_value(v: MemoryVerification) -> f64 {
    match v {
        MemoryVerification::Verified => 1.0,
        MemoryVerification::Unverified => 0.6,
        MemoryVerification::Stale => 0.2,
    }
}

/// Test sources: a `test`/`tests`/`__tests__`/`spec`/`e2e`/`testdata`
/// directory, or a `.test.` / `.spec.` / Go `_test.go` file name.
pub(crate) fn is_test_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.split('/').any(|s| {
        matches!(
            s,
            "test" | "tests" | "__tests__" | "spec" | "specs" | "e2e" | "test-d" | "testdata"
        )
    }) || lower.ends_with("_test.go")
        || lower.contains(".test.")
        || lower.contains(".spec.")
        || lower.contains(".test-d.")
}

/// Rank-position score for the n-th result of a query (0-based).
fn rank_score(rank: usize) -> f64 {
    (1.0 - 0.08 * rank as f64).max(0.3)
}

/// A list's contribution to a fused score: 0 when absent, otherwise
/// [`AGREEMENT_FLOOR`] plus the rest scaled by the list's score (0–1).
fn presence(score: f64) -> f64 {
    if score > 0.0 {
        AGREEMENT_FLOOR + (1.0 - AGREEMENT_FLOOR) * score.min(1.0)
    } else {
        0.0
    }
}

/// Relevance from the search list's relevance (`0.6 × best rank + 0.4 ×
/// coverage`, 0 if search did not find the item) and the history list's
/// rank score (0 if history did not find it), weighted by
/// [`HISTORY_WEIGHT`]: `(p(search) + w·p(history)) / (1 + w)` with
/// [`presence`] `p`. It is the analogue of equal-weight RRF: each list adds
/// a presence term and a rank term, and presence dominates, so with the
/// default constants a file both lists find (≥ 0.5) outranks any file only
/// one finds (≤ 0.5). Only used when history found something; otherwise
/// relevance is unchanged.
fn fused_relevance(search: f64, history: f64) -> f64 {
    (presence(search) + HISTORY_WEIGHT * presence(history)) / (1.0 + HISTORY_WEIGHT)
}

/// `changed with similar past commits: "<subject>"`: the subject is
/// repository text, so it is put on one line, cut to
/// [`HISTORY_SUBJECT_CHARS`] characters and quoted, with `\` and `"`
/// escaped.
fn history_reason(subject: &str) -> String {
    let flat = crate::edit_context::one_line(subject);
    let subject = flat.trim();
    let cut = if subject.chars().count() > HISTORY_SUBJECT_CHARS {
        let head: String = subject.chars().take(HISTORY_SUBJECT_CHARS - 1).collect();
        format!("{}…", head.trim_end())
    } else {
        subject.to_owned()
    };
    let escaped = cut.replace('\\', "\\\\").replace('"', "\\\"");
    format!("changed with similar past commits: \"{escaped}\"")
}

fn store_error(context: &str, e: StoreError) -> AppError {
    match e {
        StoreError::NotFound { path } => AppError::NotFound(format!("{context}: {path} not found")),
        other => AppError::store(context, other),
    }
}

/// `repo:path#qualified` from a native ref, split into parts.
fn symbol_parts(native_ref: &str) -> Option<(&str, &str)> {
    parse_symbol_ref(native_ref).map(|(_, path, name)| (path, name))
}

fn code_location(e: &EvidenceItem) -> Option<Location> {
    Some(Location {
        repository: e.repository_id.to_string(),
        path: e.path.clone()?,
        lines: e.lines,
    })
}

/// Collected code candidate before scoring.
struct CodeHit {
    evidence: EvidenceItem,
    kind: ItemKind,
    best_rank: f64,
    proximity: f64,
    terms: BTreeSet<String>,
    reasons: Vec<String>,
    mandatory: bool,
    /// Rank score in the similar-past-commits list; 0 when not in it.
    history: f64,
}

#[allow(clippy::too_many_arguments)]
fn add_hit(
    hits: &mut BTreeMap<String, CodeHit>,
    key: String,
    evidence: EvidenceItem,
    kind: ItemKind,
    rank: f64,
    proximity: f64,
    term: Option<&str>,
    reason: String,
    mandatory: bool,
) {
    let entry = hits.entry(key).or_insert_with(|| CodeHit {
        evidence,
        kind,
        best_rank: 0.0,
        proximity: 0.0,
        terms: BTreeSet::new(),
        reasons: Vec::new(),
        mandatory: false,
        history: 0.0,
    });
    entry.best_rank = entry.best_rank.max(rank);
    entry.proximity = entry.proximity.max(proximity);
    if let Some(t) = term {
        entry.terms.insert(t.to_owned());
    }
    if !entry.reasons.contains(&reason) {
        entry.reasons.push(reason);
    }
    entry.mandatory |= mandatory;
}

fn memory_applies(
    m: &MemoryRecord,
    repos: &BTreeSet<RepositoryId>,
    request: &ContextRequest,
    files: &BTreeSet<(String, String)>,
) -> bool {
    match &m.scope {
        MemoryScope::Workspace => true,
        MemoryScope::Repository { repository_id } => repos.contains(repository_id),
        // A package memory needs code from its package among the candidates;
        // without code there is nothing to match, so the repository decides.
        MemoryScope::Package { repository_id, .. } => {
            repos.contains(repository_id)
                && (!request.include_code
                    || files.iter().any(|(r, p)| {
                        r == repository_id.as_str() && m.scope.covers(repository_id, p)
                    }))
        }
        MemoryScope::Task { task } => request.task_ref.as_deref() == Some(task.as_str()),
        MemoryScope::Session { session } => {
            request.session_ref.as_deref() == Some(session.as_str())
        }
    }
}

impl<P: StoreProvider<Store: crate::stores::ContextStores> + Clone, G: GitInspector + Clone>
    LocalContextService<P, G>
{
    fn resolve_packet(store: &P::Store, reference: &str) -> AppResult<ContextPacket> {
        let ids = store
            .find_packet_ids(reference)
            .map_err(|e| store_error("packet lookup failed", e))?;
        match ids.as_slice() {
            [] => Err(AppError::NotFound(format!(
                "no context packet matches `{reference}` (use a full id or its last 6+ characters)"
            ))),
            [id] => store
                .get_packet(id)
                .map_err(|e| store_error("packet lookup failed", e))?
                .ok_or_else(|| AppError::NotFound(format!("context packet {id} not found"))),
            _ => Err(AppError::InvalidInput(format!(
                "`{reference}` matches several packets"
            ))),
        }
    }

    #[allow(clippy::too_many_lines)]
    pub(crate) fn compile_with(
        &self,
        layout: &WorkspaceLayout,
        request: ContextRequest,
        parent: Option<Uid>,
        persist: bool,
        backend_order: Option<&[String]>,
        cancel: &CancelToken,
    ) -> AppResult<ContextPacket> {
        let problems = request.problems();
        if !problems.is_empty() {
            return Err(AppError::InvalidInput(format!(
                "invalid context request: {}",
                problems.join("; ")
            )));
        }
        let cfg = config::load(&layout.config_path())?;
        let ws = WorkspaceId::new(cfg.workspace.id.clone())
            .map_err(|e| AppError::Internal(e.to_string()))?;
        let cx = cfg.context.clone().unwrap_or_default();
        let budget = request.token_budget.unwrap_or(cx.default_token_budget);
        if budget < MIN_TOKEN_BUDGET || budget > cx.max_token_budget {
            return Err(AppError::InvalidInput(format!(
                "token budget must be between {MIN_TOKEN_BUDGET} and context.max_token_budget ({})",
                cx.max_token_budget
            )));
        }
        for r in &request.repositories {
            if !cfg.repositories.iter().any(|e| e.id == r.as_str()) {
                return Err(AppError::InvalidInput(format!(
                    "repository `{r}` is not registered"
                )));
            }
        }
        let repos: BTreeSet<RepositoryId> = if request.repositories.is_empty() {
            cfg.repositories
                .iter()
                .map(|e| repo_id(&e.id))
                .collect::<AppResult<_>>()?
        } else {
            request.repositories.iter().cloned().collect()
        };

        let verified = if cfg.indexing.auto_refresh {
            let scope: Vec<String> = repos.iter().map(|r| r.to_string()).collect();
            crate::knowledge::sync_before_query(&self.stores, &self.git, layout, &scope)
        } else {
            Vec::new()
        };
        let store = self
            .stores
            .open(&layout.database_path(&cfg), OpenMode::ExistingOnly)
            .map_err(|e| {
                AppError::store("cannot open workspace database (run `barnhouse doctor`)", e)
            })?;
        let set =
            Backends::assemble(&store, &self.git, &cfg, layout, backend_order)?.verified(verified);
        let backends = set.list();
        let terms = extract_terms(&request.task);
        let n_terms = terms.words.len().max(1) as f64;
        let mut warnings = Vec::new();
        let mut used_backends = BTreeSet::new();
        if terms.words.is_empty() && request.seeds.is_empty() {
            warnings.push(
                "the task has no searchable terms; add identifiers, file names or seeds".to_owned(),
            );
        }
        let scope = |limit: u32| QueryScope {
            repositories: repos.iter().cloned().collect(),
            limit,
            ..QueryScope::default()
        };

        // ---- code candidates ----
        let mut hits: BTreeMap<String, CodeHit> = BTreeMap::new();
        // Sum of content-search rank scores per repository (affinity).
        let mut content_scores: BTreeMap<RepositoryId, f64> = BTreeMap::new();

        if request.include_code {
            for term in &terms.words {
                if cancel.is_cancelled() {
                    return Err(AppError::Backend("cancelled".into()));
                }
                let q = SymbolQuery {
                    text: term.clone(),
                    kinds: Vec::new(),
                    scope: scope(SYMBOLS_PER_TERM),
                };
                let routed = set.search_symbols(&q, None, cancel)?;
                used_backends.extend(routed.backends);
                for (rank, ev) in routed.value.items.into_iter().enumerate() {
                    let Some(native_ref) = ev.native_ref.clone() else {
                        continue;
                    };
                    let exact = symbol_parts(&native_ref).is_some_and(|(_, q)| {
                        let last = q.rsplit('.').next().unwrap_or(q);
                        terms.identifiers.iter().any(|i| i == q || i == last)
                    });
                    let score = if exact { 1.0 } else { rank_score(rank) };
                    add_hit(
                        &mut hits,
                        format!("symbol:{native_ref}"),
                        ev,
                        ItemKind::Symbol,
                        score,
                        1.0,
                        Some(term),
                        format!("symbol search: {term}"),
                        false,
                    );
                }
                let fq = FileQuery {
                    text: term.clone(),
                    scope: scope(FILES_PER_TERM),
                };
                let (file_backend, page) =
                    first_answer(&backends, Capability::FileSearch, None, |b| {
                        attempt(
                            b.file_search()
                                .ok_or(BackendError::Unsupported(Capability::FileSearch))
                                .and_then(|f| f.search_files(&fq, cancel)),
                        )
                    })?;
                used_backends.insert(file_backend.descriptor().id.to_string());
                for (rank, ev) in page.items.into_iter().enumerate() {
                    let Some(path) = ev.path.clone() else {
                        continue;
                    };
                    let key = format!("file:{}:{path}", ev.repository_id);
                    add_hit(
                        &mut hits,
                        key,
                        ev,
                        ItemKind::File,
                        0.8 * rank_score(rank),
                        1.0,
                        Some(term),
                        format!("path matches: {term}"),
                        false,
                    );
                }
            }

            // Content: files whose identifiers, comments, symbol names and
            // paths match the task as a whole (BM25: rare terms count more).
            if !terms.words.is_empty() {
                let content = |text: String, limit: u32| {
                    let tq = TextQuery {
                        text,
                        scope: scope(limit),
                    };
                    first_answer(&backends, Capability::TextSearch, None, |b| {
                        attempt(
                            b.text_search()
                                .ok_or(BackendError::Unsupported(Capability::TextSearch))
                                .and_then(|t| t.search_text(&tq, cancel)),
                        )
                    })
                    .ok()
                };
                if let Some((backend, page)) = content(terms.words.join(" "), CONTENT_FILES) {
                    used_backends.insert(backend.descriptor().id.to_string());
                    for (rank, ev) in page.items.into_iter().enumerate() {
                        let Some(path) = ev.path.clone() else {
                            continue;
                        };
                        let key = format!("file:{}:{path}", ev.repository_id);
                        let score = rank_score(rank);
                        *content_scores
                            .entry(ev.repository_id.clone())
                            .or_insert(0.0) += score;
                        add_hit(
                            &mut hits,
                            key,
                            ev,
                            ItemKind::File,
                            0.9 * score,
                            1.0,
                            None,
                            "content matches the task".to_owned(),
                            false,
                        );
                    }
                    // Which task terms each of those files contains (coverage).
                    for term in &terms.words {
                        if let Some((_, page)) = content(term.clone(), CONTENT_FILES) {
                            for ev in page.items {
                                let Some(path) = ev.path.as_deref() else {
                                    continue;
                                };
                                if let Some(h) =
                                    hits.get_mut(&format!("file:{}:{path}", ev.repository_id))
                                {
                                    h.terms.insert(term.clone());
                                }
                            }
                        }
                    }
                }
            }

            // Seeds: explicit starting points, always included.
            if !request.seeds.is_empty() {
                for seed in &request.seeds {
                    let not_found =
                        || AppError::NotFound(format!("seed `{seed}` is not in the current index"));
                    let (_, (node, ev)) =
                        first_answer(&backends, Capability::Snippet, None, |b| {
                            let node = match resolve_node(b, seed, cancel) {
                                Ok(n) => n,
                                Err(AppError::NotFound(_)) => {
                                    return Ok(Attempt::Pass(not_found()));
                                }
                                Err(e) => return Err(e),
                            };
                            let found = b
                                .snippets()
                                .ok_or(BackendError::Unsupported(Capability::Snippet))
                                .and_then(|sn| sn.snippet(&node, SNIPPET_LINES, cancel));
                            match attempt(found)? {
                                Attempt::Done(Some((ev, _))) => Ok(Attempt::Done((node, ev))),
                                Attempt::Done(None) => Ok(Attempt::Pass(not_found())),
                                Attempt::Pass(e) => Ok(Attempt::Pass(e)),
                            }
                        })?;
                    let (key, kind) = match &node {
                        NodeRef::Symbol { .. } => (
                            format!("symbol:{}", ev.native_ref.clone().unwrap_or_default()),
                            ItemKind::Symbol,
                        ),
                        _ => (
                            format!(
                                "file:{}:{}",
                                ev.repository_id,
                                ev.path.clone().unwrap_or_default()
                            ),
                            ItemKind::File,
                        ),
                    };
                    add_hit(
                        &mut hits,
                        key,
                        ev,
                        kind,
                        1.0,
                        1.0,
                        None,
                        format!("seed: {seed}"),
                        true,
                    );
                }
            }

            // One-hop import expansion from the strongest code hits.
            if request.include_dependencies {
                let mut sources: Vec<(String, f64, RepositoryId, String)> = hits
                    .iter()
                    .filter_map(|(k, h)| {
                        let path = h.evidence.path.clone()?;
                        let coverage = h.terms.len() as f64 / n_terms;
                        Some((
                            k.clone(),
                            0.6 * h.best_rank
                                + 0.4 * coverage
                                + if h.mandatory { 1.0 } else { 0.0 },
                            h.evidence.repository_id.clone(),
                            path,
                        ))
                    })
                    .collect();
                sources.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
                let mut seen_files = BTreeSet::new();
                for (_, score, repo, path) in sources {
                    if seen_files.len() >= EXPANSION_SOURCES {
                        break;
                    }
                    if !seen_files.insert((repo.clone(), path.clone())) {
                        continue;
                    }
                    for direction in [Direction::Outgoing, Direction::Incoming] {
                        let req = TraceRequest {
                            start: NodeRef::File {
                                repository_id: repo.clone(),
                                path: path.clone(),
                            },
                            direction,
                            depth: 1,
                            relationships: Vec::new(),
                            limit: 20,
                        };
                        // Sources no backend can trace (not indexed, or not a
                        // supported start) add nothing.
                        let Ok((trace, page)) =
                            any_answer(&backends, Capability::DependencyTrace, None, |b| {
                                attempt(
                                    b.dependency_trace()
                                        .ok_or(BackendError::Unsupported(
                                            Capability::DependencyTrace,
                                        ))
                                        .and_then(|t| t.trace(&req, cancel)),
                                )
                            })?
                        else {
                            continue;
                        };
                        used_backends.insert(trace.descriptor().id.to_string());
                        for step in page.items {
                            let (neighbor, reason) = match (&step.from, &step.to, direction) {
                                (_, NodeRef::File { path: to, .. }, Direction::Outgoing) => {
                                    (to.clone(), format!("imported by {repo}:{path}"))
                                }
                                (NodeRef::File { path: from, .. }, _, Direction::Incoming) => {
                                    (from.clone(), format!("imports {repo}:{path}"))
                                }
                                _ => continue,
                            };
                            let mut ev = step.evidence.clone();
                            ev.path = Some(neighbor.clone());
                            ev.lines = None;
                            ev.native_ref = Some(file_ref(&repo, &neighbor));
                            ev.summary = format!("file related to {repo}:{path}");
                            // Symbols already found in the neighbor file inherit the reason.
                            for h in hits.values_mut() {
                                if h.kind == ItemKind::Symbol
                                    && h.evidence.repository_id == repo
                                    && h.evidence.path.as_deref() == Some(neighbor.as_str())
                                    && !h.reasons.contains(&reason)
                                {
                                    h.reasons.push(reason.clone());
                                }
                            }
                            let key = format!("file:{repo}:{neighbor}");
                            add_hit(
                                &mut hits,
                                key,
                                ev,
                                ItemKind::File,
                                0.5 * score.min(1.0),
                                0.5,
                                None,
                                reason,
                                false,
                            );
                        }
                    }
                }
            }
        }

        // Similar past commits: files they changed, as a second ranked list
        // (see `fused_relevance`). Runs after import expansion, which stays
        // seeded by search alone.
        let mut fused = false;
        if request.include_code && cx.similar_commits && !terms.words.is_empty() {
            let found = store
                .search_history(&HistoryQuery {
                    terms: terms.words.clone(),
                    repositories: request.repositories.clone(),
                    commits: HISTORY_COMMITS,
                    half_life_days: Some(HISTORY_HALF_LIFE_DAYS),
                })
                .map_err(|e| store_error("history search failed", e))?;
            // Evidence comes from the native index the history is gated to.
            let native = backends
                .iter()
                .copied()
                .find(|b| b.descriptor().id.as_str() == NATIVE_BACKEND_ID);
            let mut repo_state: BTreeMap<RepositoryId, (EvidenceFreshness, SourceState)> =
                BTreeMap::new();
            let mut seen: BTreeSet<(RepositoryId, String)> = BTreeSet::new();
            // Hits are ordered by score, so a file's first hit is its best
            // commit and the order of first hits is the history ranking.
            for hit in found {
                if seen.len() >= HISTORY_FILES {
                    break;
                }
                if !seen.insert((hit.repository_id.clone(), hit.path.clone())) {
                    continue;
                }
                let Some(native) = native else { break };
                let rank = rank_score(seen.len() - 1);
                let repo = hit.repository_id;
                let (freshness, source_state) = repo_state
                    .entry(repo.clone())
                    .or_insert_with(|| {
                        set.repositories()
                            .iter()
                            .find(|r| r.id == repo)
                            .and_then(|r| native.freshness(r).ok())
                            .map_or((EvidenceFreshness::Unknown, SourceState::Unknown), |f| {
                                (f.freshness, f.source_state)
                            })
                    })
                    .clone();
                let short_sha: String = hit.commit_sha.chars().take(12).collect();
                let ev = EvidenceItem {
                    backend: native.descriptor().id.clone(),
                    backend_version: native.descriptor().version.clone(),
                    native_ref: Some(file_ref(&repo, &hit.path)),
                    repository_id: repo.clone(),
                    path: Some(hit.path.clone()),
                    lines: None,
                    source_state,
                    evidence: EvidenceClass::Observed,
                    method: "history".to_owned(),
                    confidence: None,
                    freshness,
                    summary: format!("file changed by commit {short_sha}"),
                };
                let reason = history_reason(&hit.subject);
                // Symbols already found in the file inherit the reason.
                for h in hits.values_mut() {
                    if h.kind == ItemKind::Symbol
                        && h.evidence.repository_id == repo
                        && h.evidence.path.as_deref() == Some(hit.path.as_str())
                        && !h.reasons.contains(&reason)
                    {
                        h.reasons.push(reason.clone());
                    }
                }
                let key = format!("file:{repo}:{}", hit.path);
                // No search rank and no task terms: history does not show
                // that the file contains them.
                add_hit(
                    &mut hits,
                    key.clone(),
                    ev,
                    ItemKind::File,
                    0.0,
                    HISTORY_PROXIMITY,
                    None,
                    reason,
                    false,
                );
                if let Some(h) = hits.get_mut(&key) {
                    h.history = h.history.max(rank);
                }
                used_backends.insert(native.descriptor().id.to_string());
                fused = true;
            }
        }

        // Score code hits; keep the strongest within candidate limits.
        let best_repo = content_scores.values().copied().fold(0.0_f64, f64::max);
        let about_tests = terms
            .words
            .iter()
            .any(|w| matches!(w.as_str(), "test" | "tests" | "spec" | "specs" | "testing"));
        let mut code: Vec<(f64, String, CodeHit)> = hits
            .into_iter()
            .map(|(k, mut h)| {
                let coverage = h.terms.len() as f64 / n_terms;
                let mut relevance = if h.mandatory {
                    1.0
                } else {
                    (0.6 * h.best_rank + 0.4 * coverage).min(1.0)
                };
                if fused && !h.mandatory {
                    relevance = fused_relevance(relevance, h.history);
                }
                if !h.mandatory {
                    // Concentrate on repositories the task's terms point to.
                    if repos.len() > 1 && best_repo > 0.0 {
                        let share = content_scores
                            .get(&h.evidence.repository_id)
                            .copied()
                            .unwrap_or(0.0)
                            / best_repo;
                        let factor = AFFINITY_FLOOR + (1.0 - AFFINITY_FLOOR) * share;
                        if factor < 0.95 {
                            h.reasons.push(format!(
                                "repository matches fewer task terms (×{factor:.2})"
                            ));
                        }
                        relevance *= factor;
                    }
                    if !about_tests && h.evidence.path.as_deref().is_some_and(is_test_path) {
                        h.reasons.push(format!("test file (×{TEST_FILE_WEIGHT})"));
                        relevance *= TEST_FILE_WEIGHT;
                    }
                }
                (relevance, k, h)
            })
            .collect();
        code.sort_by(|a, b| {
            b.2.mandatory
                .cmp(&a.2.mandatory)
                .then(b.0.total_cmp(&a.0))
                .then(a.1.cmp(&b.1))
        });
        let mut candidates: Vec<Candidate<Payload>> = Vec::new();
        let mut snippets: BTreeMap<String, String> = BTreeMap::new();
        let mut short_snippets: BTreeMap<String, String> = BTreeMap::new();
        let mut excluded_early = Vec::new();
        let (mut n_symbols, mut n_files) = (0usize, 0usize);
        let snippet_backends = if request.include_code {
            usable_backends(&backends, Capability::Snippet, None)
        } else {
            Vec::new()
        };
        for (relevance, key, h) in code {
            let over = match h.kind {
                ItemKind::Symbol => {
                    n_symbols += 1;
                    n_symbols > MAX_SYMBOL_CANDIDATES
                }
                _ => {
                    n_files += 1;
                    n_files > MAX_FILE_CANDIDATES
                }
            };
            if over && !h.mandatory {
                excluded_early.push(barnhouse_domain::context::Exclusion {
                    key,
                    kind: h.kind,
                    reason: "below the candidate limit".into(),
                    estimated_tokens: 0,
                    score: relevance,
                });
                continue;
            }
            let mut evidence = h.evidence;
            let mut snippet = None;
            if h.kind == ItemKind::Symbol
                && let Some(native_ref) = evidence.native_ref.clone()
                && let Some((path, qualified)) = symbol_parts(&native_ref)
            {
                let node = NodeRef::Symbol {
                    repository_id: evidence.repository_id.clone(),
                    qualified_name: qualified.to_owned(),
                    path: Some(path.to_owned()),
                };
                // The backend that found the symbol reads it first; others
                // may still have it.
                let mut order: Vec<&dyn KnowledgeBackend> = snippet_backends.clone();
                order.sort_by_key(|b| b.descriptor().id != evidence.backend);
                let found = order.iter().find_map(|b| {
                    b.snippets()
                        .and_then(|s| s.snippet(&node, SNIPPET_LINES, cancel).ok().flatten())
                        .map(|(ev, text)| (b.descriptor().id == evidence.backend, ev, text))
                });
                if let Some((same_backend, ev, text)) = found {
                    evidence.freshness = ev.freshness;
                    if same_backend {
                        evidence.summary = ev.summary;
                    }
                    snippet = Some(text);
                }
            }
            if let Some(text) = &snippet {
                snippets.insert(key.clone(), text.clone());
            }
            let cost = item_cost(ContextItem {
                key: key.clone(),
                kind: h.kind,
                rank: 0,
                score: ScoreBreakdown::default(),
                mandatory: h.mandatory,
                reasons: h.reasons.clone(),
                matched_terms: Vec::new(),
                estimated_tokens: 0,
                evidence: Some(evidence.clone()),
                memory: None,
                snippet: snippet.clone(),
                outline: false,
            });
            let features = ScoreBreakdown {
                relevance,
                dependency_proximity: h.proximity,
                freshness: freshness_value(evidence.freshness),
                memory_relevance: 0.0,
                source_confidence: evidence.confidence.unwrap_or(0.5),
                total: 0.0,
            };
            // A long symbol can be shown by its first lines if it does not
            // fit whole (ADR 0027).
            let short = snippet.as_deref().and_then(|text| head_of(text, &evidence));
            let short_tokens = short.as_ref().map(|text| {
                item_cost(ContextItem {
                    key: key.clone(),
                    kind: h.kind,
                    rank: 0,
                    score: ScoreBreakdown::default(),
                    mandatory: h.mandatory,
                    reasons: h.reasons.clone(),
                    matched_terms: Vec::new(),
                    estimated_tokens: 0,
                    evidence: Some(evidence.clone()),
                    memory: None,
                    snippet: Some(text.clone()),
                    outline: false,
                })
            });
            if let Some(text) = short {
                short_snippets.insert(key.clone(), text);
            }
            candidates.push(Candidate {
                short_tokens,
                shortened: false,
                key,
                kind: h.kind,
                features,
                mandatory: h.mandatory,
                reasons: h.reasons,
                matched_terms: h.terms.into_iter().collect(),
                location: code_location(&evidence),
                estimated_tokens: cost,
                payload: Payload::Code(Box::new(evidence)),
            });
        }

        // ---- memory candidates ----
        let candidate_files: BTreeSet<(String, String)> = candidates
            .iter()
            .filter_map(|c| {
                c.location
                    .as_ref()
                    .map(|l| (l.repository.clone(), l.path.clone()))
            })
            .collect();
        if request.include_memories {
            let mut matched: BTreeMap<Uid, (MemoryRecord, BTreeSet<String>)> = BTreeMap::new();
            let mut collect = |records: Vec<MemoryRecord>, term: Option<&str>| {
                for m in records {
                    if !memory_applies(&m, &repos, &request, &candidate_files) {
                        continue;
                    }
                    let entry = matched
                        .entry(m.lineage_id)
                        .or_insert_with(|| (m.clone(), BTreeSet::new()));
                    if let Some(t) = term {
                        entry.1.insert(t.to_owned());
                    }
                }
            };
            for term in &terms.words {
                let records = store
                    .search_memories(
                        &ws,
                        &MemoryQuery {
                            text: Some(term.clone()),
                            statuses: vec![MemoryStatus::Approved],
                            limit: MEMORIES_PER_TERM,
                            ..MemoryQuery::default()
                        },
                    )
                    .map_err(|e| store_error("memory search failed", e))?;
                collect(records, Some(term));
            }
            for (kind, wanted) in [
                ("task", request.task_ref.is_some()),
                ("session", request.session_ref.is_some()),
            ] {
                if wanted {
                    let records = store
                        .search_memories(
                            &ws,
                            &MemoryQuery {
                                statuses: vec![MemoryStatus::Approved],
                                scope_kinds: vec![kind.to_owned()],
                                limit: 50,
                                ..MemoryQuery::default()
                            },
                        )
                        .map_err(|e| store_error("memory search failed", e))?;
                    collect(records, None);
                }
            }
            for (_, (m, matched_terms)) in matched {
                let mut relevance = matched_terms.len() as f64 / n_terms;
                let mut reasons: Vec<String> = matched_terms
                    .iter()
                    .map(|t| format!("memory matches: {t}"))
                    .collect();
                let cites = m.sources.iter().find(|s| {
                    s.repository_id
                        .as_ref()
                        .zip(s.path.as_ref())
                        .is_some_and(|(r, p)| candidate_files.contains(&(r.to_string(), p.clone())))
                });
                let mut proximity = 0.5;
                if let Some(s) = cites {
                    relevance = relevance.max(0.75);
                    proximity = 1.0;
                    reasons.push(format!(
                        "cites {}:{}",
                        s.repository_id
                            .as_ref()
                            .map(RepositoryId::as_str)
                            .unwrap_or_default(),
                        s.path.as_deref().unwrap_or_default()
                    ));
                }
                let scoped = matches!(
                    m.scope,
                    MemoryScope::Task { .. } | MemoryScope::Session { .. }
                );
                if scoped {
                    relevance = relevance.max(0.75);
                    reasons.push(format!("scoped to this {}", m.scope.kind_str()));
                }
                let binding = matches!(
                    m.memory_type,
                    MemoryType::TechnicalConstraint
                        | MemoryType::ArchitectureDecision
                        | MemoryType::ApiContract
                );
                let mandatory =
                    binding && relevance >= 0.25 && m.verification != MemoryVerification::Stale;
                if m.verification == MemoryVerification::Stale {
                    warnings.push(format!(
                        "memory `{}` is stale: its cited sources changed (run `barnhouse memory verify`)",
                        m.title
                    ));
                }
                let evidence = MemoryEvidence {
                    id: m.id,
                    lineage_id: m.lineage_id,
                    version: m.version,
                    memory_type: m.memory_type,
                    category: m.category,
                    scope: m.scope.clone(),
                    title: m.title.clone(),
                    // Empty content renders as an index line.
                    content: if cx.memory_index && !mandatory {
                        String::new()
                    } else {
                        m.content.clone()
                    },
                    verification: m.verification,
                    confidence: m.confidence,
                    sources: m.sources.clone(),
                };
                let cost = item_cost(ContextItem {
                    key: format!("memory:{}", m.lineage_id),
                    kind: ItemKind::Memory,
                    rank: 0,
                    score: ScoreBreakdown::default(),
                    mandatory,
                    reasons: reasons.clone(),
                    matched_terms: Vec::new(),
                    estimated_tokens: 0,
                    evidence: None,
                    memory: Some(evidence.clone()),
                    snippet: None,
                    outline: false,
                });
                candidates.push(Candidate {
                    short_tokens: None,
                    shortened: false,
                    key: format!("memory:{}", m.lineage_id),
                    kind: ItemKind::Memory,
                    features: ScoreBreakdown {
                        relevance: relevance.min(1.0),
                        dependency_proximity: proximity,
                        freshness: verification_value(m.verification),
                        memory_relevance: relevance.min(1.0),
                        source_confidence: m.confidence.unwrap_or(0.5),
                        total: 0.0,
                    },
                    mandatory,
                    reasons,
                    matched_terms: matched_terms.into_iter().collect(),
                    location: None,
                    estimated_tokens: cost,
                    payload: Payload::Memory(Box::new(evidence)),
                });
            }
        }

        // ---- selection ----
        let w = weights(&cfg);
        // The packet's own lines (title, repositories, section headings,
        // footer) come out of the same budget.
        let frame = estimate_text(&request.task) + FRAME_TOKENS;
        let full_budget = budget.saturating_sub(frame);
        // Code that does not fit in full is shown as one signature line
        // (ADR 0025). Up to a fifth of the budget is held back for those
        // lines, but only as much as the cut items need; room they leave
        // stays with full items.
        let outlines: BTreeMap<String, (u32, Candidate<Payload>)> = candidates
            .iter()
            .filter(|c| c.kind != ItemKind::Memory)
            .map(|c| {
                let line = context_item(c.clone(), None, true);
                (c.key.clone(), (item_cost(line), c.clone()))
            })
            .collect();
        let first = select(candidates.clone(), &w, full_budget);
        let cut: u32 = first
            .excluded
            .iter()
            .filter(|e| e.reason == "budget")
            .filter_map(|e| outlines.get(&e.key).map(|(cost, _)| *cost))
            .sum();
        let reserve = cut.min(budget / OUTLINE_SHARE);
        let mut selection = if reserve == 0 {
            first
        } else {
            select(candidates, &w, full_budget - reserve)
        };
        let mut room = full_budget.saturating_sub(selection.estimated_tokens);
        let mut outlined: Vec<Candidate<Payload>> = Vec::new();
        selection.excluded.retain(|e| {
            let Some((cost, c)) = outlines.get(&e.key) else {
                return true;
            };
            if e.reason != "budget" || *cost > room {
                return true;
            }
            room -= cost;
            let mut c = c.clone();
            c.features = c.features.weighted(&w);
            c.estimated_tokens = *cost;
            outlined.push(c);
            false
        });
        if selection.mandatory_over_budget {
            warnings.push(format!(
                "mandatory items (seeds, matching constraints and decisions) exceed the {budget}-token budget and were all included"
            ));
        }
        for b in &backends {
            if let BackendHealth::Degraded(reason) = b.health() {
                warnings.push(reason);
            }
        }
        let stale_repos: BTreeSet<String> = selection
            .included
            .iter()
            .filter_map(|c| match &c.payload {
                Payload::Code(e)
                    if matches!(
                        e.freshness,
                        EvidenceFreshness::Stale | EvidenceFreshness::Dirty
                    ) =>
                {
                    Some(format!("`{}` ({})", e.repository_id, e.freshness))
                }
                _ => None,
            })
            .collect();
        if !stale_repos.is_empty() {
            warnings.push(format!(
                "evidence from {} may not match the working tree; re-run `barnhouse index`",
                stale_repos.into_iter().collect::<Vec<_>>().join(", ")
            ));
        }

        let mut items: Vec<ContextItem> = selection
            .included
            .into_iter()
            .map(|c| {
                let snippet = if c.shortened {
                    short_snippets.get(&c.key).cloned()
                } else {
                    snippets.get(&c.key).cloned()
                };
                context_item(c, snippet, false)
            })
            .chain(outlined.into_iter().map(|c| context_item(c, None, true)))
            .collect();
        items.sort_by(|a, b| {
            b.mandatory
                .cmp(&a.mandatory)
                .then(b.score.total.total_cmp(&a.score.total))
                .then(a.key.cmp(&b.key))
        });
        for (i, item) in items.iter_mut().enumerate() {
            item.rank = u32::try_from(i + 1).unwrap_or(u32::MAX);
        }
        let mut excluded = selection.excluded;
        excluded.extend(excluded_early);
        excluded.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.key.cmp(&b.key)));
        let excluded_total = u32::try_from(excluded.len()).unwrap_or(u32::MAX);
        excluded.truncate(MAX_LISTED_EXCLUSIONS);

        let mut packet = ContextPacket {
            id: Uid::new(),
            parent_id: parent,
            workspace_id: ws.clone(),
            created_at: Timestamp::now(),
            terms: terms.words,
            repositories: repos.into_iter().collect(),
            backends: used_backends.into_iter().collect(),
            weights: w,
            items,
            excluded,
            excluded_total,
            estimated_tokens: selection.estimated_tokens,
            token_budget: budget,
            token_estimation: TOKEN_ESTIMATION_METHOD.to_owned(),
            warnings,
            request,
        };
        fit_rendered(&mut packet);
        let event = Event::new(
            ws,
            EventType::ContextCompiled,
            serde_json::json!({
                "packet_id": packet.id,
                "parent_id": packet.parent_id,
                "items": packet.items.len(),
                "estimated_tokens": packet.estimated_tokens,
                "token_budget": packet.token_budget,
                "task_ref": packet.request.task_ref,
                "session_ref": packet.request.session_ref,
            }),
        );
        if persist {
            store
                .insert_packet(&packet.without_snippets(), &event)
                .map_err(|e| store_error("cannot store context packet", e))?;
        }
        Ok(packet)
    }
}

impl<P: StoreProvider<Store: crate::stores::ContextStores> + Clone, G: GitInspector + Clone>
    LocalContextService<P, G>
{
    /// Compile without persisting (used by evaluation). `backend_order`
    /// overrides `knowledge.backends`.
    pub(crate) fn compile_transient(
        &self,
        layout: &WorkspaceLayout,
        request: ContextRequest,
        backend_order: Option<&[String]>,
        cancel: &CancelToken,
    ) -> AppResult<ContextPacket> {
        self.compile_with(layout, request, None, false, backend_order, cancel)
    }
}

impl<P: StoreProvider<Store: crate::stores::ContextStores> + Clone, G: GitInspector + Clone>
    ContextService for LocalContextService<P, G>
{
    fn compile(
        &self,
        layout: &WorkspaceLayout,
        request: ContextRequest,
        cancel: &CancelToken,
    ) -> AppResult<ContextPacket> {
        self.compile_with(layout, request, None, true, None, cancel)
    }

    fn compile_unstored(
        &self,
        layout: &WorkspaceLayout,
        request: ContextRequest,
        cancel: &CancelToken,
    ) -> AppResult<ContextPacket> {
        self.compile_transient(layout, request, None, cancel)
    }

    fn explain(&self, layout: &WorkspaceLayout, reference: &str) -> AppResult<PacketExplanation> {
        let cfg = config::load(&layout.config_path())?;
        let store = self
            .stores
            .open(&layout.database_path(&cfg), OpenMode::ReadOnly)
            .map_err(|e| AppError::store("cannot open workspace database", e))?;
        let packet = Self::resolve_packet(&store, reference)?;
        let feedback = store
            .list_feedback(&packet.id)
            .map_err(|e| store_error("feedback lookup failed", e))?;
        Ok(PacketExplanation { packet, feedback })
    }

    fn expand(
        &self,
        layout: &WorkspaceLayout,
        reference: &str,
        extra_tokens: Option<u32>,
        cancel: &CancelToken,
    ) -> AppResult<ExpandedPacket> {
        let cfg = config::load(&layout.config_path())?;
        let max = cfg.context.clone().unwrap_or_default().max_token_budget;
        let parent = {
            let store = self
                .stores
                .open(&layout.database_path(&cfg), OpenMode::ReadOnly)
                .map_err(|e| AppError::store("cannot open workspace database", e))?;
            Self::resolve_packet(&store, reference)?
        };
        if parent.token_budget >= max {
            return Err(AppError::InvalidInput(format!(
                "packet already uses the maximum budget ({max} tokens); raise context.max_token_budget to expand"
            )));
        }
        let extra = extra_tokens.unwrap_or(parent.token_budget);
        let mut request = parent.request.clone();
        request.token_budget = Some(parent.token_budget.saturating_add(extra).min(max));
        let packet = self.compile_with(layout, request, Some(parent.id), true, None, cancel)?;
        let before: BTreeSet<&str> = parent.items.iter().map(|i| i.key.as_str()).collect();
        let added = packet
            .items
            .iter()
            .filter(|i| !before.contains(i.key.as_str()))
            .map(|i| i.key.clone())
            .collect();
        Ok(ExpandedPacket { packet, added })
    }

    fn feedback(
        &self,
        layout: &WorkspaceLayout,
        reference: &str,
        item_key: &str,
        rating: FeedbackRating,
        note: Option<String>,
        actor: &Actor,
    ) -> AppResult<ContextFeedback> {
        if let Some(n) = &note
            && (n.chars().count() > 1_000 || !barnhouse_shared::secrets::find_secrets(n).is_empty())
        {
            return Err(AppError::InvalidInput(
                "note must be at most 1000 characters and contain no credentials".into(),
            ));
        }
        let key = item_key.trim();
        if key.is_empty() || key.chars().count() > 500 {
            return Err(AppError::InvalidInput(
                "item key must be 1–500 characters".into(),
            ));
        }
        let cfg = config::load(&layout.config_path())?;
        let store = self
            .stores
            .open(&layout.database_path(&cfg), OpenMode::ExistingOnly)
            .map_err(|e| AppError::store("cannot open workspace database", e))?;
        let packet = Self::resolve_packet(&store, reference)?;
        let known = packet.items.iter().any(|i| i.key == key)
            || packet.excluded.iter().any(|e| e.key == key);
        if rating != FeedbackRating::Missing && !known {
            return Err(AppError::InvalidInput(format!(
                "`{key}` is not an item of packet {}; use rating `missing` for things that should have been included",
                packet.id
            )));
        }
        let fb = ContextFeedback {
            packet_id: packet.id,
            item_key: key.to_owned(),
            rating,
            note,
            actor: actor.clone(),
            created_at: Timestamp::now(),
        };
        let event = Event::new(
            packet.workspace_id.clone(),
            EventType::ContextFeedbackRecorded,
            serde_json::json!({ "packet_id": packet.id, "rating": rating, "actor": actor.to_string() }),
        );
        store
            .add_feedback(&fb, &event)
            .map_err(|e| store_error("cannot record feedback", e))?;
        Ok(fb)
    }
}

/// Packet lines outside items, besides the title: the repositories line,
/// up to three section headings, the "Not included" section (three keys
/// and a pointer) and the footer.
const FRAME_TOKENS: u32 = 110;

/// Lines of a long symbol shown when it does not fit whole.
const HEAD_LINES: usize = 15;

/// The first [`HEAD_LINES`] of a snippet and a line saying what is left
/// out, when the snippet is long enough for that to save anything.
fn head_of(snippet: &str, evidence: &EvidenceItem) -> Option<String> {
    let lines: Vec<&str> = snippet.trim_end().lines().collect();
    if lines.len() <= HEAD_LINES + 5 {
        return None;
    }
    let from = evidence
        .lines
        .map(|(start, _)| start + u32::try_from(HEAD_LINES).unwrap_or(0));
    let to = evidence.lines.map(|(_, end)| end);
    let rest = match (from, to) {
        (Some(a), Some(b)) => format!("… lines {a}–{b} not shown"),
        _ => format!("… {} more lines not shown", lines.len() - HEAD_LINES),
    };
    Some(format!("{}\n{rest}", lines[..HEAD_LINES].join("\n")))
}

/// Share of the budget (1/n) that signature lines may take.
const OUTLINE_SHARE: u32 = 5;

/// A selected candidate as a packet item (rank set by the caller).
fn context_item(c: Candidate<Payload>, snippet: Option<String>, outline: bool) -> ContextItem {
    let (evidence, memory) = match c.payload {
        Payload::Code(e) => (Some(*e), None),
        Payload::Memory(m) => (None, Some(*m)),
    };
    ContextItem {
        key: c.key,
        kind: c.kind,
        rank: 0,
        score: c.features,
        mandatory: c.mandatory,
        reasons: c.reasons,
        matched_terms: c.matched_terms,
        estimated_tokens: c.estimated_tokens,
        evidence,
        memory,
        snippet,
        outline,
    }
}

/// Estimated tokens of an item as rendered (rank and score at their
/// widest, so the estimate does not grow once they are known).
fn item_cost(mut item: ContextItem) -> u32 {
    item.rank = 99;
    item.score.total = 1.0;
    estimate_text(&render_item(&item))
}

/// Make the rendered packet fit its budget: while the estimate of the whole
/// Markdown exceeds it, move the lowest-ranked item that is not mandatory to
/// the exclusions. Sets `estimated_tokens` to the estimate of the text.
fn fit_rendered(packet: &mut ContextPacket) {
    loop {
        // The footer shows the count: measure with the widest one.
        packet.estimated_tokens = packet.token_budget;
        let used = estimate_text(&render_markdown(packet));
        let over = used > packet.token_budget;
        let victim = over
            .then(|| packet.items.iter().rposition(|i| !i.mandatory))
            .flatten();
        let Some(at) = victim else {
            // The footer now shows a number no wider than the budget's:
            // measure again until the count describes its own text.
            packet.estimated_tokens = used;
            for _ in 0..3 {
                let again = estimate_text(&render_markdown(packet));
                if again == packet.estimated_tokens {
                    break;
                }
                packet.estimated_tokens = again;
            }
            return;
        };
        let item = packet.items.remove(at);
        packet.excluded.insert(
            0,
            barnhouse_domain::context::Exclusion {
                key: item.key,
                kind: item.kind,
                reason: "budget".into(),
                estimated_tokens: item.estimated_tokens,
                score: item.score.total,
            },
        );
        packet
            .excluded
            .sort_by(|a, b| b.score.total_cmp(&a.score).then(a.key.cmp(&b.key)));
        packet.excluded.truncate(MAX_LISTED_EXCLUSIONS);
        packet.excluded_total = packet.excluded_total.saturating_add(1);
        for (i, item) in packet.items.iter_mut().enumerate() {
            item.rank = u32::try_from(i + 1).unwrap_or(u32::MAX);
        }
    }
}

#[cfg(test)]
#[path = "context_tests.rs"]
mod tests;
