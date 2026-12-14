//! Similar past commits (`context.similar_commits`, Phase 29a): the files
//! they changed as a second ranked list, fused with search.

use std::collections::{BTreeMap, BTreeSet};

use barnhouse_domain::RepositoryId;
use barnhouse_domain::context::ItemKind;
use barnhouse_domain::history::{HistoryGate, HistoryQuery};
use barnhouse_domain::knowledge::{
    EvidenceClass, EvidenceFreshness, EvidenceItem, KnowledgeBackend, RepositoryRef, SourceState,
    file_ref,
};
use barnhouse_domain::ports::HistoryStore;
use barnhouse_knowledge::NATIVE_BACKEND_ID;

use super::{AppError, CodeHit, add_hit, rank_score};
use crate::error::AppResult;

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
pub(super) const HISTORY_PROXIMITY: f64 = 0.5;
/// Longest commit subject quoted in a reason.
pub(super) const HISTORY_SUBJECT_CHARS: usize = 60;

// ---- change-frequency prior (`context.ranking.change_frequency`, Phase 37a) ----

/// Recency half-life of the change-frequency prior, in days. Age is counted
/// from the repository's newest commit.
pub(super) const CHANGE_FREQUENCY_HALF_LIFE_DAYS: f64 = 90.0;
/// Recency half-life of the agent-access prior, in days (Phase 37d); age is
/// counted from the time of the compile. The activity timeline keeps 14 days
/// by default, so older opens are mostly gone anyway.
pub(super) const AGENT_ACCESS_HALF_LIFE_DAYS: f64 = 14.0;
/// Commits touching more files than this (mass renames, formatting) are not
/// counted as changes of the files they touch.
pub(super) const CHANGE_FREQUENCY_MAX_COMMIT_FILES: u32 = 50;

/// Scale raw change sums of one repository's candidates to 0–1:
/// `ln(1 + s) / ln(1 + max)`. Files without commits (absent or zero) score
/// 0, the most-changed candidate 1; no history leaves everything 0.
pub(super) fn normalise_change_frequency(raw: &BTreeMap<String, f64>) -> BTreeMap<String, f64> {
    let max = raw.values().copied().fold(0.0_f64, f64::max);
    if max <= 0.0 {
        return BTreeMap::new();
    }
    let top = max.ln_1p();
    raw.iter()
        .filter(|(_, s)| **s > 0.0)
        .map(|(p, s)| (p.clone(), (s.ln_1p() / top).clamp(0.0, 1.0)))
        .collect()
}

/// Largest share of a repository's commits a term may match and still make
/// a task specific (`context.similar_commits_gate`).
const GATE_MAX_SHARE: f64 = 0.1;
/// Words of maintenance work, which say nothing about the files involved.
/// "fix", "add", "update" and the like are not search terms at all.
const MAINTENANCE_WORDS: &[&str] = &[
    "bump",
    "changelog",
    "chore",
    "cleanup",
    "dependencies",
    "dependency",
    "deps",
    "docs",
    "documentation",
    "format",
    "formatting",
    "lint",
    "linter",
    "merge",
    "minor",
    "misc",
    "readme",
    "refactor",
    "release",
    "rename",
    "typo",
    "typos",
    "upgrade",
    "version",
];

/// The gate for a task's terms: maintenance words cannot make it specific.
fn generic_query_gate(terms: &[String]) -> HistoryGate {
    HistoryGate {
        terms: terms
            .iter()
            .filter(|t| !MAINTENANCE_WORDS.contains(&t.as_str()))
            .cloned()
            .collect(),
        max_share: GATE_MAX_SHARE,
    }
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
pub(super) fn fused_relevance(search: f64, history: f64) -> f64 {
    (presence(search) + HISTORY_WEIGHT * presence(history)) / (1.0 + HISTORY_WEIGHT)
}

/// `changed with similar past commits: "<subject>"`: the subject is
/// repository text, so it is put on one line, cut to
/// [`HISTORY_SUBJECT_CHARS`] characters and quoted, with `\` and `"`
/// escaped.
pub(super) fn history_reason(subject: &str) -> String {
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

/// The history search for a task's terms.
pub(super) fn history_query(
    terms: &[String],
    repositories: &[RepositoryId],
    gated: bool,
) -> HistoryQuery {
    HistoryQuery {
        terms: terms.to_vec(),
        repositories: repositories.to_vec(),
        commits: HISTORY_COMMITS,
        half_life_days: Some(HISTORY_HALF_LIFE_DAYS),
        gate: gated.then(|| generic_query_gate(terms)),
    }
}

/// Add the files of the best-matching past commits to `hits`, marked with
/// their history rank score. Returns whether history found anything (only
/// then is relevance fused).
pub(super) fn add_history_hits(
    store: &impl HistoryStore,
    repo_refs: &[RepositoryRef],
    backends: &[&dyn KnowledgeBackend],
    query: &HistoryQuery,
    hits: &mut BTreeMap<String, CodeHit>,
    used_backends: &mut BTreeSet<String>,
) -> AppResult<bool> {
    let mut fused = false;
    let found = store
        .search_history(query)
        .map_err(|e| AppError::store_context("history search failed", e))?;
    // Evidence comes from the native index the history is gated to.
    let native = backends
        .iter()
        .copied()
        .find(|b| b.descriptor().id.as_str() == NATIVE_BACKEND_ID);
    let mut repo_state: BTreeMap<RepositoryId, (EvidenceFreshness, SourceState)> = BTreeMap::new();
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
                repo_refs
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
            hits,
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
    Ok(fused)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(entries: &[(&str, f64)]) -> BTreeMap<String, f64> {
        entries.iter().map(|(p, s)| ((*p).to_owned(), *s)).collect()
    }

    #[test]
    fn no_history_scores_nothing() {
        assert!(normalise_change_frequency(&BTreeMap::new()).is_empty());
        assert!(normalise_change_frequency(&raw(&[("a", 0.0)])).is_empty());
    }

    #[test]
    fn the_most_changed_file_scores_one_and_others_less() {
        let n = normalise_change_frequency(&raw(&[("a", 4.0), ("b", 1.0), ("c", 0.0)]));
        assert!((n["a"] - 1.0).abs() < 1e-12);
        assert!(n["b"] > 0.0 && n["b"] < n["a"]);
        assert!(!n.contains_key("c"));
    }
}
