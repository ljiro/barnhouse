//! Code candidates (stages of `compile_with`): search, seeds, import
//! expansion; scoring; snippets.

use std::collections::{BTreeMap, BTreeSet};

use barnhouse_context::Candidate;
use barnhouse_domain::RepositoryId;
use barnhouse_domain::context::{ContextItem, ItemKind, ScoreBreakdown};
use barnhouse_domain::knowledge::{
    BackendError, Capability, Direction, FileQuery, KnowledgeBackend, NodeRef, QueryScope,
    SymbolQuery, TextQuery, TraceRequest, file_ref,
};
use barnhouse_shared::CancelToken;

use super::{
    AFFINITY_FLOOR, CONTENT_FILES, CodeHit, Compile, EXPANSION_SOURCES, FILES_PER_TERM,
    MAX_FILE_CANDIDATES, MAX_SYMBOL_CANDIDATES, Payload, SNIPPET_LINES, SYMBOLS_PER_TERM,
    TEST_FILE_WEIGHT, add_hit, code_location, freshness_value, head_of, item_cost, rank_score,
    symbol_parts,
};
use crate::backends::{Attempt, any_answer, attempt, candidates as usable_backends, first_answer};
use crate::error::{AppError, AppResult};
use crate::knowledge::resolve_node;
use crate::paths::is_test_path;

/// The scored code candidates and what was read for them.
pub(super) struct CodeCandidates {
    pub(super) candidates: Vec<Candidate<Payload>>,
    /// Full snippets by item key.
    pub(super) snippets: BTreeMap<String, String>,
    /// Shortened snippets by item key.
    pub(super) short_snippets: BTreeMap<String, String>,
    /// Exclusions decided before selection (candidate limits).
    pub(super) excluded_early: Vec<barnhouse_domain::context::Exclusion>,
}

/// Raw code hits before scoring.
pub(super) struct Hits {
    hits: BTreeMap<String, CodeHit>,
    /// Sum of content-search rank scores per repository (affinity).
    content_scores: BTreeMap<RepositoryId, f64>,
}

/// The one line a failing content search adds to the packet's warnings.
pub(super) const CONTENT_SEARCH_FAILED: &str =
    "content search failed; this packet has no content matches — retry, or run `barnhouse doctor`";

/// Content search over the task's words, then once per word for coverage.
///
/// Not having an answer is fine (no backend supports text search, or the
/// query has no searchable words): the packet simply has no content hits.
/// Cancellation propagates. Any other error adds [`CONTENT_SEARCH_FAILED`]
/// once and the remaining content searches are skipped.
#[expect(
    clippy::too_many_arguments,
    reason = "takes more arguments than clippy allows; kept from the original allow"
)]
fn content_stage(
    backends: &[&dyn KnowledgeBackend],
    words: &[String],
    scope: &dyn Fn(u32) -> QueryScope,
    cancel: &CancelToken,
    hits: &mut BTreeMap<String, CodeHit>,
    content_scores: &mut BTreeMap<RepositoryId, f64>,
    used_backends: &mut BTreeSet<String>,
    warnings: &mut Vec<String>,
) -> AppResult<()> {
    if words.is_empty() {
        return Ok(());
    }
    let mut failed = false;
    let mut content = |text: String, limit: u32| -> AppResult<Option<_>> {
        if failed {
            return Ok(None);
        }
        let tq = TextQuery {
            text,
            scope: scope(limit),
        };
        let cancelled = std::cell::Cell::new(false);
        let answer = any_answer(backends, Capability::TextSearch, None, |b| {
            let found = b
                .text_search()
                .ok_or(BackendError::Unsupported(Capability::TextSearch))
                .and_then(|t| t.search_text(&tq, cancel));
            match found {
                Err(BackendError::Cancelled) => {
                    cancelled.set(true);
                    Err(AppError::Backend("cancelled".into()))
                }
                // A word the task tokenizer keeps but the index drops.
                Err(BackendError::InvalidRequest(why)) => {
                    tracing::debug!(%why, "content search has no searchable words");
                    Ok(Attempt::Pass(AppError::Backend(why)))
                }
                other => attempt(other),
            }
        });
        match answer {
            Ok(Ok(found)) => Ok(Some(found)),
            // Every backend passed, or none supports text search.
            Ok(Err(_)) => Ok(None),
            Err(_) if cancelled.get() || cancel.is_cancelled() => {
                Err(AppError::Backend("cancelled".into()))
            }
            Err(e) => {
                tracing::warn!(error = %e, "content search failed; continuing without content hits");
                failed = true;
                warnings.push(CONTENT_SEARCH_FAILED.to_owned());
                Ok(None)
            }
        }
    };
    let Some((backend, page)) = content(words.join(" "), CONTENT_FILES)? else {
        return Ok(());
    };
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
            hits,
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
    for term in words {
        if let Some((_, page)) = content(term.clone(), CONTENT_FILES)? {
            for ev in page.items {
                let Some(path) = ev.path.as_deref() else {
                    continue;
                };
                if let Some(h) = hits.get_mut(&format!("file:{}:{path}", ev.repository_id)) {
                    h.terms.insert(term.clone());
                }
            }
        }
    }
    Ok(())
}

impl<S: crate::stores::ContextStores, G: barnhouse_domain::ports::GitInspector> Compile<'_, S, G> {
    /// Code candidates: symbol, file and content searches, seeds, one-hop
    /// import expansion.
    pub(super) fn search_hits(&mut self) -> AppResult<Hits> {
        let n_terms = self.n_terms;
        let backends = self.backends.as_slice();
        let Self {
            request,
            terms,
            repos,
            set,
            cancel,
            used_backends,
            warnings,
            ..
        } = self;
        let cancel = *cancel;
        let scope = |limit: u32| QueryScope {
            repositories: repos.iter().cloned().collect(),
            limit,
            ..QueryScope::default()
        };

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
                    first_answer(backends, Capability::FileSearch, None, |b| {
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
            content_stage(
                backends,
                &terms.words,
                &scope,
                cancel,
                &mut hits,
                &mut content_scores,
                used_backends,
                warnings,
            )?;

            // Seeds: explicit starting points, always included.
            if !request.seeds.is_empty() {
                for seed in &request.seeds {
                    let not_found =
                        || AppError::NotFound(format!("seed `{seed}` is not in the current index"));
                    let (_, (node, ev)) = first_answer(backends, Capability::Snippet, None, |b| {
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
                // The first few files are traced next; backends may read what
                // those traces need together.
                let mut first = BTreeSet::new();
                let starts: Vec<NodeRef> = sources
                    .iter()
                    .filter(|(_, _, repo, path)| {
                        first.len() < EXPANSION_SOURCES && first.insert((repo, path))
                    })
                    .map(|(_, _, repo, path)| NodeRef::File {
                        repository_id: repo.clone(),
                        path: path.clone(),
                    })
                    .collect();
                for backend in backends {
                    if let Some(trace) = backend.dependency_trace() {
                        trace.prepare_file_traces(&starts, cancel);
                    }
                }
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
                            any_answer(backends, Capability::DependencyTrace, None, |b| {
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

        Ok(Hits {
            hits,
            content_scores,
        })
    }

    /// Score code hits; keep the strongest within candidate limits.
    pub(super) fn score_code(&self, found: Hits) -> Vec<(f64, String, CodeHit)> {
        let Hits {
            hits,
            content_scores,
        } = found;
        let n_terms = self.n_terms;
        let Self { terms, repos, .. } = self;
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
        code
    }

    /// Snippets, priors, costs and candidate limits for scored code hits.
    pub(super) fn code_candidates(
        &self,
        code: Vec<(f64, String, CodeHit)>,
    ) -> AppResult<CodeCandidates> {
        let backends = self.backends.as_slice();
        let Self {
            request, cancel, ..
        } = self;
        let cancel = *cancel;
        let mut candidates: Vec<Candidate<Payload>> = Vec::new();
        let mut snippets: BTreeMap<String, String> = BTreeMap::new();
        let mut short_snippets: BTreeMap<String, String> = BTreeMap::new();
        let mut excluded_early = Vec::new();
        let (mut n_symbols, mut n_files) = (0usize, 0usize);
        let snippet_backends = if request.include_code {
            usable_backends(backends, Capability::Snippet, None)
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
            // A long symbol can be shown in part if it does not fit whole
            // (ADR 0027): its first lines.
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
                delivered: 0,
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
        Ok(CodeCandidates {
            candidates,
            snippets,
            short_snippets,
            excluded_early,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use barnhouse_domain::knowledge::{
        BackendBinding, BackendDescriptor, BackendFreshness, BackendHealth, BackendId,
        BackendResult, CapabilityInfo, EvidenceClass, EvidenceFreshness, EvidenceItem, Page,
        RepositoryRef, SourceState, TextSearch,
    };

    use super::*;

    /// What the fake's `search_text` does.
    enum Mode {
        Ok,
        /// A storage-like failure on every call.
        Fail,
        Cancelled,
        /// `InvalidRequest` for this exact query text, `Ok` otherwise.
        Invalid(&'static str),
        /// A storage-like failure for this exact query text, `Ok` otherwise.
        FailOn(&'static str),
    }

    struct Fake {
        descriptor: BackendDescriptor,
        mode: Mode,
        /// Every query text `search_text` was asked, in order.
        calls: std::cell::RefCell<Vec<String>>,
    }

    impl Fake {
        fn new(mode: Mode, text_search: bool) -> Self {
            let mut capabilities = BTreeMap::new();
            capabilities.insert(Capability::SymbolSearch, CapabilityInfo::all_languages());
            if text_search {
                capabilities.insert(Capability::TextSearch, CapabilityInfo::all_languages());
            }
            Self {
                descriptor: BackendDescriptor {
                    id: BackendId::new("fake").unwrap(),
                    display_name: "Fake".into(),
                    version: "1".into(),
                    capabilities,
                },
                mode,
                calls: Default::default(),
            }
        }
    }

    fn evidence(path: &str) -> EvidenceItem {
        EvidenceItem {
            backend: BackendId::new("fake").unwrap(),
            backend_version: "1".into(),
            native_ref: None,
            repository_id: RepositoryId::new("backend").unwrap(),
            path: Some(path.into()),
            lines: None,
            source_state: SourceState::Unknown,
            evidence: EvidenceClass::Observed,
            method: "fts".into(),
            confidence: None,
            freshness: EvidenceFreshness::Fresh,
            summary: String::new(),
        }
    }

    impl TextSearch for Fake {
        fn search_text(&self, q: &TextQuery, _: &CancelToken) -> BackendResult<Page<EvidenceItem>> {
            self.calls.borrow_mut().push(q.text.clone());
            match &self.mode {
                Mode::FailOn(t) if q.text == *t => {
                    Err(BackendError::Backend("database is locked".into()))
                }
                Mode::Fail => Err(BackendError::Backend("database is locked".into())),
                Mode::Cancelled => Err(BackendError::Cancelled),
                Mode::Invalid(t) if q.text == *t => Err(BackendError::InvalidRequest(
                    "the query has no searchable words".into(),
                )),
                _ => Ok(Page {
                    items: vec![evidence("src/content.ts")],
                    next_cursor: None,
                    total: None,
                }),
            }
        }
    }

    impl KnowledgeBackend for Fake {
        fn descriptor(&self) -> &BackendDescriptor {
            &self.descriptor
        }
        fn health(&self) -> BackendHealth {
            BackendHealth::Available
        }
        fn binding(&self, _: &RepositoryRef) -> BackendResult<Option<BackendBinding>> {
            Ok(None)
        }
        fn freshness(&self, _: &RepositoryRef) -> BackendResult<BackendFreshness> {
            Err(BackendError::Unsupported(Capability::SymbolSearch))
        }
        fn text_search(&self) -> Option<&dyn TextSearch> {
            Some(self)
        }
    }

    struct Run {
        result: AppResult<()>,
        hits: BTreeMap<String, CodeHit>,
        warnings: Vec<String>,
        used: BTreeSet<String>,
    }

    /// Runs the content stage over `fake` with one symbol hit already there.
    fn run(fake: &Fake, cancel: &CancelToken) -> Run {
        run_words(fake, cancel, &["alpha", "beta"])
    }

    fn run_words(fake: &Fake, cancel: &CancelToken, words: &[&str]) -> Run {
        let backends: [&dyn KnowledgeBackend; 1] = [fake];
        let mut hits = BTreeMap::new();
        add_hit(
            &mut hits,
            "symbol:backend#a".into(),
            evidence("src/a.ts"),
            ItemKind::Symbol,
            1.0,
            1.0,
            Some("alpha"),
            "symbol search: alpha".into(),
            false,
        );
        let mut scores = BTreeMap::new();
        let mut used = BTreeSet::new();
        let mut warnings = Vec::new();
        let words: Vec<String> = words.iter().map(|w| (*w).to_owned()).collect();
        let result = content_stage(
            &backends,
            &words,
            &|limit| QueryScope {
                limit,
                ..QueryScope::default()
            },
            cancel,
            &mut hits,
            &mut scores,
            &mut used,
            &mut warnings,
        );
        Run {
            result,
            hits,
            warnings,
            used,
        }
    }

    #[test]
    fn a_failing_content_search_warns_once_and_keeps_other_hits() {
        let r = run(&Fake::new(Mode::Fail, true), &CancelToken::new());
        r.result.unwrap();
        assert_eq!(r.warnings, vec![CONTENT_SEARCH_FAILED.to_owned()]);
        assert_eq!(
            r.hits.keys().collect::<Vec<_>>(),
            vec!["symbol:backend#a"],
            "the earlier hit is intact and no content hit appears"
        );
        assert!(r.used.is_empty());
    }

    #[test]
    fn a_failing_main_query_warns_once_and_skips_the_coverage_calls() {
        let fake = Fake::new(Mode::Fail, true);
        let r = run_words(&fake, &CancelToken::new(), &["alpha", "beta", "gamma"]);
        r.result.unwrap();
        assert_eq!(r.warnings, vec![CONTENT_SEARCH_FAILED.to_owned()]);
        assert_eq!(*fake.calls.borrow(), vec!["alpha beta gamma"]);
    }

    #[test]
    fn a_later_coverage_failure_warns_once_skips_the_rest_and_keeps_main_hits() {
        let fake = Fake::new(Mode::FailOn("beta"), true);
        let r = run_words(&fake, &CancelToken::new(), &["alpha", "beta", "gamma"]);
        r.result.unwrap();
        assert_eq!(r.warnings, vec![CONTENT_SEARCH_FAILED.to_owned()]);
        // "gamma" is never asked after "beta" failed.
        assert_eq!(
            *fake.calls.borrow(),
            vec!["alpha beta gamma", "alpha", "beta"]
        );
        // The main content hit stays, with the coverage found before the failure.
        let content = &r.hits["file:backend:src/content.ts"];
        assert_eq!(
            content.terms.iter().collect::<Vec<_>>(),
            vec![&"alpha".to_owned()]
        );
        assert!(r.hits.contains_key("symbol:backend#a"));
        assert!(r.used.contains("fake"));
    }

    #[test]
    fn cancellation_propagates_without_a_warning() {
        // By error kind, with the token still clear.
        let r = run(&Fake::new(Mode::Cancelled, true), &CancelToken::new());
        assert!(matches!(&r.result, Err(AppError::Backend(m)) if m == "cancelled"));
        assert!(r.warnings.is_empty());
        // By token, whatever the backend says.
        let token = CancelToken::new();
        token.cancel();
        let r = run(&Fake::new(Mode::Fail, true), &token);
        assert!(matches!(&r.result, Err(AppError::Backend(m)) if m == "cancelled"));
        assert!(r.warnings.is_empty());
    }

    #[test]
    fn no_text_search_backend_is_not_a_failure() {
        let r = run(&Fake::new(Mode::Fail, false), &CancelToken::new());
        r.result.unwrap();
        assert!(r.warnings.is_empty());
        assert_eq!(r.hits.len(), 1);
    }

    #[test]
    fn a_term_without_searchable_words_is_not_a_failure() {
        let r = run(&Fake::new(Mode::Invalid("beta"), true), &CancelToken::new());
        r.result.unwrap();
        assert!(r.warnings.is_empty(), "{:?}", r.warnings);
        let content = &r.hits["file:backend:src/content.ts"];
        assert!(content.terms.contains("alpha") && !content.terms.contains("beta"));
        assert_eq!(r.hits.len(), 2);
    }

    #[test]
    fn a_working_content_search_adds_hits_and_no_warning() {
        let r = run(&Fake::new(Mode::Ok, true), &CancelToken::new());
        r.result.unwrap();
        assert!(r.warnings.is_empty());
        let content = &r.hits["file:backend:src/content.ts"];
        assert_eq!(content.terms.len(), 2);
    }
}
