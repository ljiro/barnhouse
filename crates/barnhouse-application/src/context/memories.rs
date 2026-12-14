//! Memory candidates (a stage of `compile_with`).

use std::collections::{BTreeMap, BTreeSet};

use barnhouse_context::Candidate;
use barnhouse_domain::RepositoryId;
use barnhouse_domain::context::{ContextItem, ItemKind, MemoryEvidence, ScoreBreakdown};
use barnhouse_domain::memory::{
    MemoryQuery, MemoryRecord, MemoryScope, MemoryStatus, MemoryType, MemoryVerification,
};
use barnhouse_shared::{Timestamp, Uid};

use super::{Compile, MEMORIES_PER_TERM, Payload, item_cost, memory_applies, verification_value};
use crate::error::{AppError, AppResult};

impl<S: crate::stores::ContextStores, G: barnhouse_domain::ports::GitInspector> Compile<'_, S, G> {
    /// Applicable approved memories as candidates, appended to `candidates`.
    /// Returns how often each memory was delivered to agents (by key), which
    /// breaks ties again when items are ranked.
    pub(super) fn memory_candidates(
        &mut self,
        candidates: &mut Vec<Candidate<Payload>>,
    ) -> AppResult<BTreeMap<String, u64>> {
        let n_terms = self.n_terms;
        let Self {
            request,
            cx,
            terms,
            repos,
            ws,
            store,
            warnings,
            ..
        } = self;
        let store = *store;
        let candidate_files: BTreeSet<(String, String)> = candidates
            .iter()
            .filter_map(|c| {
                c.location
                    .as_ref()
                    .map(|l| (l.repository.clone(), l.path.clone()))
            })
            .collect();
        // The compact index breaks score ties by how often a memory was given
        // to agents, so the ones that reach them stay first. All kept
        // deliveries, no window: no clock in the order, the same on every
        // compile until a delivery is recorded (retention prunes).
        let delivered: BTreeMap<String, u64> = if request.include_memories && cx.memory_index {
            store
                .memory_usage(
                    ws,
                    Timestamp::parse("1970-01-01T00:00:00Z").unwrap_or_else(|_| Timestamp::now()),
                )
                .map_err(|e| AppError::store_context("cannot read memory usage", e))?
                .into_iter()
                .map(|u| (format!("memory:{}", u.lineage_id), u.delivered))
                .collect()
        } else {
            BTreeMap::new()
        };
        let delivered_of = |key: &str| delivered.get(key).copied().unwrap_or(0);
        if request.include_memories {
            let mut matched: BTreeMap<Uid, (MemoryRecord, BTreeSet<String>)> = BTreeMap::new();
            let mut collect = |records: Vec<MemoryRecord>, term: Option<&str>| {
                for m in records {
                    if !memory_applies(&m, repos, request, &candidate_files) {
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
                        ws,
                        &MemoryQuery {
                            text: Some(term.clone()),
                            statuses: vec![MemoryStatus::Approved],
                            limit: MEMORIES_PER_TERM,
                            ..MemoryQuery::default()
                        },
                    )
                    .map_err(|e| AppError::store_context("memory search failed", e))?;
                collect(records, Some(term));
            }
            for (kind, wanted) in [
                ("task", request.task_ref.is_some()),
                ("session", request.session_ref.is_some()),
            ] {
                if wanted {
                    let records = store
                        .search_memories(
                            ws,
                            &MemoryQuery {
                                statuses: vec![MemoryStatus::Approved],
                                scope_kinds: vec![kind.to_owned()],
                                limit: 50,
                                ..MemoryQuery::default()
                            },
                        )
                        .map_err(|e| AppError::store_context("memory search failed", e))?;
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
                    delivered: delivered_of(&format!("memory:{}", m.lineage_id)),
                    key: format!("memory:{}", m.lineage_id),
                    kind: ItemKind::Memory,
                    features: ScoreBreakdown {
                        relevance: relevance.min(1.0),
                        dependency_proximity: proximity,
                        freshness: verification_value(m.verification),
                        memory_relevance: relevance.min(1.0),
                        source_confidence: m.confidence.unwrap_or(0.5),
                        change_frequency: 0.0,
                        agent_access: 0.0,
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
        Ok(delivered)
    }
}
