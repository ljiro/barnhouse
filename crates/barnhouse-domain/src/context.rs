//! Context packets: bounded, explainable, source-backed evidence compiled
//! for a task. Compilation is deterministic for a given index state and
//! request, works offline and never calls a model.

use barnhouse_shared::{Timestamp, Uid};
use serde::{Deserialize, Serialize};

use crate::knowledge::EvidenceItem;
use crate::memory::{
    Actor, MemoryCategory, MemoryScope, MemorySource, MemoryType, MemoryVerification,
};
use crate::repository::RepositoryId;
use crate::workspace::WorkspaceId;

/// How token counts are estimated. Disclosed in every packet; counts are
/// estimates, not tokenizer-exact.
pub const TOKEN_ESTIMATION_METHOD: &str = "approx: ceil(utf8_chars / 3.5) of the rendered Markdown";
pub const MAX_TASK_CHARS: usize = 4_000;
pub const MAX_SEEDS: usize = 20;

string_enum! {
    ItemKind {
        Symbol => "symbol",
        File => "file",
        Memory => "memory",
    }
}

string_enum! {
    FeedbackRating {
        /// The item helped with the task.
        Useful => "useful",
        /// The item was not relevant.
        Irrelevant => "irrelevant",
        /// Something needed was missing (the key names it, e.g. `file:repo:path`).
        Missing => "missing",
    }
}

/// Ranking weights used for a packet (copied from configuration).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScoreWeights {
    pub relevance: f64,
    pub dependency_proximity: f64,
    pub freshness: f64,
    pub memory_relevance: f64,
    pub source_confidence: f64,
    /// Weight of the change-frequency prior (opt-in; 0 leaves it out of
    /// the stored packet).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub change_frequency: f64,
    /// Weight of the agent-access prior (opt-in; 0 leaves it out of the
    /// stored packet).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub agent_access: f64,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// Feature values (0–1) and the weighted total for one item.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct ScoreBreakdown {
    pub relevance: f64,
    pub dependency_proximity: f64,
    pub freshness: f64,
    pub memory_relevance: f64,
    pub source_confidence: f64,
    /// How often and how recently the file changed in the repository's
    /// history, among the candidates (0 unless the prior is on).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub change_frequency: f64,
    /// How recently agents opened the file on their own initiative in
    /// earlier sessions, among the candidates (0 unless the prior is on;
    /// depends on the current time).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub agent_access: f64,
    pub total: f64,
}

impl ScoreBreakdown {
    pub fn weighted(mut self, w: &ScoreWeights) -> Self {
        self.total = w.relevance * self.relevance
            + w.dependency_proximity * self.dependency_proximity
            + w.freshness * self.freshness
            + w.memory_relevance * self.memory_relevance
            + w.source_confidence * self.source_confidence
            + w.change_frequency * self.change_frequency
            + w.agent_access * self.agent_access;
        self
    }
}

/// What a context request asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextRequest {
    /// Natural-language task description.
    pub task: String,
    /// External task identifier (opaque).
    pub task_ref: Option<String>,
    /// Agent session identifier (opaque).
    pub session_ref: Option<String>,
    /// Recorded only; does not change ranking yet.
    pub agent_role: Option<String>,
    /// Restrict to these repositories; empty means all indexed repositories.
    pub repositories: Vec<RepositoryId>,
    /// `None` uses `context.default_token_budget`.
    pub token_budget: Option<u32>,
    pub include_code: bool,
    pub include_memories: bool,
    /// Follow import relationships one hop from the strongest code hits.
    pub include_dependencies: bool,
    /// Known starting points (`repo:path`, `repo:path#Symbol`, `repo#Symbol`).
    pub seeds: Vec<String>,
}

impl ContextRequest {
    pub fn new(task: impl Into<String>) -> Self {
        Self {
            task: task.into(),
            task_ref: None,
            session_ref: None,
            agent_role: None,
            repositories: Vec::new(),
            token_budget: None,
            include_code: true,
            include_memories: true,
            include_dependencies: true,
            seeds: Vec::new(),
        }
    }

    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let task = self.task.trim();
        if task.is_empty() {
            out.push("task must not be blank".into());
        } else if task.chars().count() > MAX_TASK_CHARS {
            out.push(format!("task exceeds {MAX_TASK_CHARS} characters"));
        }
        if self.seeds.len() > MAX_SEEDS {
            out.push(format!("at most {MAX_SEEDS} seeds"));
        }
        if !self.include_code && !self.include_memories {
            out.push("include code, memories, or both".into());
        }
        for (field, value) in [
            ("task_ref", &self.task_ref),
            ("session_ref", &self.session_ref),
            ("agent_role", &self.agent_role),
        ] {
            if value
                .as_ref()
                .is_some_and(|v| v.trim().is_empty() || v.chars().count() > 200)
            {
                out.push(format!("{field} must be 1–200 characters"));
            }
        }
        if !barnhouse_shared::secrets::find_secrets(task).is_empty() {
            out.push("task text looks like it contains credentials".into());
        }
        out
    }
}

/// Memory content included in a packet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MemoryEvidence {
    pub id: Uid,
    pub lineage_id: Uid,
    pub version: u32,
    pub memory_type: MemoryType,
    pub category: MemoryCategory,
    pub scope: MemoryScope,
    pub title: String,
    pub content: String,
    pub verification: MemoryVerification,
    pub confidence: Option<f64>,
    pub sources: Vec<MemorySource>,
}

/// One included piece of context.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextItem {
    /// Stable key: `symbol:repo:path#Name`, `file:repo:path`, `memory:<lineage>`.
    pub key: String,
    pub kind: ItemKind,
    /// 1-based position after ranking.
    pub rank: u32,
    pub score: ScoreBreakdown,
    /// Included regardless of score (seeds, matching constraints and decisions).
    pub mandatory: bool,
    /// Why it was selected, e.g. `symbol search: user`, `imported by …`.
    pub reasons: Vec<String>,
    pub matched_terms: Vec<String>,
    pub estimated_tokens: u32,
    /// Code evidence with provenance (symbols and files).
    pub evidence: Option<EvidenceItem>,
    pub memory: Option<MemoryEvidence>,
    /// Source excerpt, read live when compiled. Never persisted.
    pub snippet: Option<String>,
    /// Shown as one line (location and signature) because it did not fit
    /// in full (ADR 0025).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outline: bool,
}

/// A candidate that was not included.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Exclusion {
    pub key: String,
    pub kind: ItemKind,
    /// `budget`, `duplicate: covered by …`, or another explanation.
    pub reason: String,
    pub estimated_tokens: u32,
    pub score: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextPacket {
    pub id: Uid,
    /// The packet this one expanded, if any.
    pub parent_id: Option<Uid>,
    pub workspace_id: WorkspaceId,
    pub created_at: Timestamp,
    pub request: ContextRequest,
    /// Search terms extracted from the task.
    pub terms: Vec<String>,
    /// Repositories considered.
    pub repositories: Vec<RepositoryId>,
    /// Backends that produced evidence.
    pub backends: Vec<String>,
    pub weights: ScoreWeights,
    pub items: Vec<ContextItem>,
    /// Highest-scoring exclusions (bounded); `excluded_total` counts all.
    pub excluded: Vec<Exclusion>,
    pub excluded_total: u32,
    pub estimated_tokens: u32,
    pub token_budget: u32,
    pub token_estimation: String,
    pub warnings: Vec<String>,
}

impl ContextPacket {
    /// A copy without snippets (what is persisted: no source duplication).
    pub fn without_snippets(&self) -> Self {
        let mut p = self.clone();
        for item in &mut p.items {
            item.snippet = None;
        }
        p
    }
}

/// A stored packet, summarized for listings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PacketSummary {
    pub id: Uid,
    pub parent_id: Option<Uid>,
    pub created_at: Timestamp,
    pub task: String,
    pub task_ref: Option<String>,
    pub item_count: u32,
    pub estimated_tokens: u32,
    pub token_budget: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ContextFeedback {
    pub packet_id: Uid,
    pub item_key: String,
    pub rating: FeedbackRating,
    pub note: Option<String>,
    pub actor: Actor,
    pub created_at: Timestamp,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_validation() {
        assert!(
            ContextRequest::new("Add pagination to the users API")
                .problems()
                .is_empty()
        );
        assert!(!ContextRequest::new("  ").problems().is_empty());
        let mut r = ContextRequest::new("x".repeat(MAX_TASK_CHARS + 1));
        r.include_code = false;
        r.include_memories = false;
        assert_eq!(r.problems().len(), 2);
        let r = ContextRequest::new(["use password=", "Sup3rS3cretValue"].concat());
        assert!(r.problems().iter().any(|p| p.contains("credentials")));
    }

    #[test]
    fn weighted_score() {
        let w = ScoreWeights {
            relevance: 0.5,
            dependency_proximity: 0.5,
            freshness: 0.0,
            memory_relevance: 0.0,
            source_confidence: 0.0,
            change_frequency: 0.0,
            agent_access: 0.0,
        };
        let s = ScoreBreakdown {
            relevance: 1.0,
            dependency_proximity: 0.5,
            ..ScoreBreakdown::default()
        }
        .weighted(&w);
        assert!((s.total - 0.75).abs() < 1e-9);
    }
}

/// How one approved memory was used since an instant: how often it was
/// given to agent sessions and how it was rated. Counts only (ADR 0038).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryUsage {
    pub lineage_id: Uid,
    /// Delivery records: one per session and memory (a re-delivery after
    /// the memory changed replaces the record, and a client compaction
    /// forgets it), so this undercounts.
    pub delivered: u64,
    /// Distinct sessions that were given the memory.
    pub sessions: u64,
    pub useful: u64,
    pub irrelevant: u64,
    pub last_delivered_at: Option<Timestamp>,
}
