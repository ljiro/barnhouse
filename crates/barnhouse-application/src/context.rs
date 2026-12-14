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
    Candidate, Location, estimate_text, extract_terms, render_item, render_markdown,
};
use barnhouse_domain::context::{
    ContextFeedback, ContextItem, ContextPacket, ContextRequest, FeedbackRating, ItemKind,
    MemoryEvidence, ScoreWeights,
};
use barnhouse_domain::knowledge::{
    EvidenceFreshness, EvidenceItem, KnowledgeBackend, parse_symbol_ref,
};
use barnhouse_domain::memory::{Actor, MemoryRecord, MemoryScope, MemoryVerification};
use barnhouse_domain::ports::{ContextStore, GitInspector, OpenMode, StoreProvider};
use barnhouse_domain::{Event, EventType, RepositoryId, WorkspaceId};
use barnhouse_shared::{CancelToken, Timestamp, Uid};
use barnhouse_workspace::WorkspaceLayout;
use serde::Serialize;

use crate::backends::Backends;
use crate::error::{AppError, AppResult};
use crate::knowledge::repo_id;
use crate::paths::is_test_path;

mod assemble;
mod candidates;
mod history;
mod memories;
mod snippet;
mod test_links;
#[cfg(test)]
use history::{HISTORY_PROXIMITY, HISTORY_SUBJECT_CHARS, history_reason};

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
/// Lines of a long symbol searched for its centred window (the most a
/// backend returns).
const CENTRED_READ_LINES: u32 = 200;
/// Exclusions listed in a packet (all are counted).
const MAX_LISTED_EXCLUSIONS: usize = 50;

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
        change_frequency: w.change_frequency,
        agent_access: w.agent_access,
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

/// Rank-position score for the n-th result of a query (0-based).
fn rank_score(rank: usize) -> f64 {
    (1.0 - 0.08 * rank as f64).max(0.3)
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

/// The state shared by the stages of one compilation (`compile_with`):
/// search and scoring (`candidates.rs`), memories (`memories.rs`), selection
/// and the packet (`assemble.rs`).
struct Compile<'a, S, G> {
    cx: config::ContextConfig,
    ws: WorkspaceId,
    request: ContextRequest,
    parent: Option<Uid>,
    persist: bool,
    budget: u32,
    repos: BTreeSet<RepositoryId>,
    store: &'a S,
    set: &'a Backends<'a, S, G>,
    backends: Vec<&'a dyn KnowledgeBackend>,
    terms: barnhouse_context::Terms,
    n_terms: f64,
    warnings: Vec<String>,
    used_backends: BTreeSet<String>,
    w: ScoreWeights,
    cancel: &'a CancelToken,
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
            .map_err(|e| AppError::store_context("packet lookup failed", e))?;
        match ids.as_slice() {
            [] => Err(AppError::NotFound(format!(
                "no context packet matches `{reference}` (use a full id or its last 6+ characters)"
            ))),
            [id] => store
                .get_packet(id)
                .map_err(|e| AppError::store_context("packet lookup failed", e))?
                .ok_or_else(|| AppError::NotFound(format!("context packet {id} not found"))),
            _ => Err(AppError::InvalidInput(format!(
                "`{reference}` matches several packets"
            ))),
        }
    }

    pub(crate) fn compile_with(
        &self,
        layout: &WorkspaceLayout,
        mut request: ContextRequest,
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
                return Err(AppError::InvalidInput(
                    barnhouse_shared::hints::unknown_repository(
                        r.as_str(),
                        "is not registered",
                        cfg.repositories.iter().map(|e| e.id.as_str()),
                    ),
                ));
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

        // The sync, its refresh and the freshness labels look at the working
        // tree one after the other: they may share one `git status`.
        let git = self.git.sharing_status();
        let verified = if cfg.indexing.auto_refresh {
            let scope: Vec<String> = repos.iter().map(|r| r.to_string()).collect();
            crate::knowledge::sync_before_query(&self.stores, &git, layout, &scope)
        } else {
            Vec::new()
        };
        let store = self
            .stores
            .open(&layout.database_path(&cfg), OpenMode::ExistingOnly)
            .map_err(|e| {
                AppError::store_context(
                    "cannot open workspace database (run `barnhouse doctor`)",
                    e,
                )
            })?;
        if let Some(r) = request.task_ref.take() {
            request.task_ref = Some(crate::agent::resolve_task_ref(&store, r)?);
        }
        let set = Backends::assemble(&store, &git, &cfg, layout, backend_order)?.verified(verified);
        let backends = set.list();
        let terms = extract_terms(&request.task);
        let n_terms = terms.words.len().max(1) as f64;
        let mut warnings = Vec::new();
        if terms.words.is_empty() && request.seeds.is_empty() {
            warnings.push(
                "the task has no searchable terms; add identifiers, file names or seeds".to_owned(),
            );
        }
        let mut compile = Compile {
            cx,
            ws,
            request,
            parent,
            persist,
            budget,
            repos,
            store: &store,
            set: &set,
            backends,
            terms,
            n_terms,
            warnings,
            used_backends: BTreeSet::new(),
            w: weights(&cfg),
            cancel,
        };
        let found = compile.search_hits()?;
        let code = compile.score_code(found);
        let mut code = compile.code_candidates(code)?;
        let delivered = compile.memory_candidates(&mut code.candidates)?;
        compile.assemble(code, delivered)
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
            .map_err(|e| AppError::store_context("cannot open workspace database", e))?;
        let packet = Self::resolve_packet(&store, reference)?;
        let feedback = store
            .list_feedback(&packet.id)
            .map_err(|e| AppError::store_context("feedback lookup failed", e))?;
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
                .map_err(|e| AppError::store_context("cannot open workspace database", e))?;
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
            .map_err(|e| AppError::store_context("cannot open workspace database", e))?;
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
            .map_err(|e| AppError::store_context("cannot record feedback", e))?;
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
