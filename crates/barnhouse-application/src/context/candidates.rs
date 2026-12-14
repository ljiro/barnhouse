//! Code candidates (stages of `compile_with`): search, seeds, import
//! expansion, test links and similar commits; scoring; snippets and priors.

use std::collections::{BTreeMap, BTreeSet};

use barnhouse_context::Candidate;
use barnhouse_domain::RepositoryId;
use barnhouse_domain::context::{ContextItem, ItemKind, ScoreBreakdown};
use barnhouse_domain::knowledge::{
    BackendError, Capability, Direction, FileQuery, KnowledgeBackend, NodeRef, QueryScope,
    SymbolQuery, TextQuery, TraceRequest, file_ref,
};
use barnhouse_shared::Timestamp;

use super::history::{
    AGENT_ACCESS_HALF_LIFE_DAYS, CHANGE_FREQUENCY_HALF_LIFE_DAYS,
    CHANGE_FREQUENCY_MAX_COMMIT_FILES, fused_relevance, normalise_change_frequency,
};
use super::{
    AFFINITY_FLOOR, CENTRED_READ_LINES, CONTENT_FILES, CodeHit, Compile, EXPANSION_SOURCES,
    FILES_PER_TERM, HEAD_LINES, MAX_FILE_CANDIDATES, MAX_SYMBOL_CANDIDATES, Payload, SNIPPET_LINES,
    SYMBOLS_PER_TERM, TEST_FILE_WEIGHT, add_hit, code_location, freshness_value, head_of, history,
    item_cost, rank_score, snippet, symbol_parts, test_links,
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
    /// Whether the similar-commits list was fused in.
    fused: bool,
}

impl<S: crate::stores::ContextStores, G: barnhouse_domain::ports::GitInspector> Compile<'_, S, G> {
    /// Code candidates: symbol, file and content searches, seeds, one-hop
    /// import expansion, test links and similar past commits.
    pub(super) fn search_hits(&mut self) -> AppResult<Hits> {
        let n_terms = self.n_terms;
        let backends = self.backends.as_slice();
        let Self {
            request,
            cx,
            terms,
            repos,
            set,
            store,
            cancel,
            used_backends,
            ..
        } = self;
        let store = *store;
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
            if !terms.words.is_empty() {
                let content = |text: String, limit: u32| {
                    let tq = TextQuery {
                        text,
                        scope: scope(limit),
                    };
                    first_answer(backends, Capability::TextSearch, None, |b| {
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

        if request.include_code && cx.test_links {
            test_links::add_test_links(backends, n_terms, &mut hits, used_backends, cancel)?;
        }

        // Similar past commits: files they changed, as a second ranked list
        // (see `fused_relevance`). Runs after import expansion, which stays
        // seeded by search alone.
        let fused = request.include_code
            && cx.similar_commits
            && !terms.words.is_empty()
            && history::add_history_hits(
                store,
                set.repositories(),
                backends,
                &history::history_query(
                    &terms.words,
                    &request.repositories,
                    cx.similar_commits_gate,
                ),
                &mut hits,
                used_backends,
            )?;
        Ok(Hits {
            hits,
            content_scores,
            fused,
        })
    }

    /// Score code hits; keep the strongest within candidate limits.
    pub(super) fn score_code(&self, found: Hits) -> Vec<(f64, String, CodeHit)> {
        let Hits {
            hits,
            content_scores,
            fused,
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
        code
    }

    /// Snippets, priors, costs and candidate limits for scored code hits.
    pub(super) fn code_candidates(
        &self,
        code: Vec<(f64, String, CodeHit)>,
    ) -> AppResult<CodeCandidates> {
        let backends = self.backends.as_slice();
        let Self {
            request,
            cx,
            terms,
            ws,
            store,
            cancel,
            ..
        } = self;
        let store = *store;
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
        // Centred snippets read further into a long symbol to find the match.
        let read_lines = if cx.centred_snippets {
            CENTRED_READ_LINES
        } else {
            SNIPPET_LINES
        };
        // The change-frequency and agent-access priors (opt-in): scored over
        // the candidates that will be kept, one store query per repository.
        let change_weight = cx.ranking.change_frequency;
        let access_weight = cx.ranking.agent_access;
        let kept_paths: BTreeMap<RepositoryId, BTreeSet<String>> =
            if change_weight > 0.0 || access_weight > 0.0 {
                let (mut symbols, mut files) = (0usize, 0usize);
                let mut by_repo: BTreeMap<RepositoryId, BTreeSet<String>> = BTreeMap::new();
                for (_, _, h) in &code {
                    let over = match h.kind {
                        ItemKind::Symbol => {
                            symbols += 1;
                            symbols > MAX_SYMBOL_CANDIDATES
                        }
                        _ => {
                            files += 1;
                            files > MAX_FILE_CANDIDATES
                        }
                    };
                    if over && !h.mandatory {
                        continue;
                    }
                    if let Some(path) = &h.evidence.path {
                        by_repo
                            .entry(h.evidence.repository_id.clone())
                            .or_default()
                            .insert(path.clone());
                    }
                }
                by_repo
            } else {
                BTreeMap::new()
            };
        let mut change_scores: BTreeMap<(RepositoryId, String), f64> = BTreeMap::new();
        let mut access_scores: BTreeMap<(RepositoryId, String), f64> = BTreeMap::new();
        let now = Timestamp::now();
        for (repo, paths) in &kept_paths {
            let paths: Vec<String> = paths.iter().cloned().collect();
            if change_weight > 0.0 {
                let raw = store
                    .change_frequency(
                        repo,
                        &paths,
                        CHANGE_FREQUENCY_HALF_LIFE_DAYS,
                        CHANGE_FREQUENCY_MAX_COMMIT_FILES,
                    )
                    .map_err(|e| AppError::store_context("history read failed", e))?;
                for (path, score) in normalise_change_frequency(&raw) {
                    change_scores.insert((repo.clone(), path), score);
                }
            }
            if access_weight > 0.0 {
                let raw = store
                    .agent_access(
                        ws,
                        repo,
                        &paths,
                        now,
                        AGENT_ACCESS_HALF_LIFE_DAYS,
                        request.session_ref.as_deref(),
                    )
                    .map_err(|e| AppError::store_context("activity read failed", e))?;
                for (path, score) in normalise_change_frequency(&raw) {
                    access_scores.insert((repo.clone(), path), score);
                }
            }
        }
        for (relevance, key, mut h) in code {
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
            // The first line of the text read.
            let mut read_from = None;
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
                        .and_then(|s| s.snippet(&node, read_lines, cancel).ok().flatten())
                        .map(|(ev, text)| (b.descriptor().id == evidence.backend, ev, text))
                });
                if let Some((same_backend, ev, text)) = found {
                    read_from = ev.lines.map(|(start, _)| start);
                    evidence.freshness = ev.freshness;
                    if same_backend {
                        evidence.summary = ev.summary;
                    }
                    snippet = Some(text);
                }
            }
            // The window around the task's words, when it shows more of them
            // than the first lines do (`context.centred_snippets`).
            let mut centred_short = None;
            // The first lines, without a window: what is cut to shorten.
            let mut head_source = None;
            if cx.centred_snippets
                && let Some(text) = snippet.take()
            {
                // A text read from another line than the item's (a second
                // definition of the name) cannot be numbered: not centred.
                let range = evidence
                    .lines
                    .filter(|(start, _)| read_from == Some(*start));
                let window = |shown| snippet::centred(&text, range, &terms.words, shown);
                let lines: Vec<&str> = text.lines().take(SNIPPET_LINES as usize).collect();
                let first = lines.join("\n");
                centred_short = window(HEAD_LINES);
                snippet = Some(window(SNIPPET_LINES as usize).unwrap_or_else(|| first.clone()));
                head_source = Some(first);
            }
            if let Some(text) = &snippet {
                snippets.insert(key.clone(), text.clone());
            }
            let change_frequency = evidence
                .path
                .as_ref()
                .and_then(|p| change_scores.get(&(evidence.repository_id.clone(), p.clone())))
                .copied()
                .unwrap_or(0.0);
            if change_frequency > 0.0 {
                h.reasons.push("changed often in recent history".to_owned());
            }
            let agent_access = evidence
                .path
                .as_ref()
                .and_then(|p| access_scores.get(&(evidence.repository_id.clone(), p.clone())))
                .copied()
                .unwrap_or(0.0);
            if agent_access > 0.0 {
                h.reasons.push(
                    "opened by agents in earlier sessions (depends on the current time)".to_owned(),
                );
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
                change_frequency,
                agent_access,
                total: 0.0,
            };
            // A long symbol can be shown in part if it does not fit whole
            // (ADR 0027): its first lines, or the centred window.
            let short = head_source
                .as_deref()
                .or(snippet.as_deref())
                .and_then(|text| head_of(text, &evidence))
                .map(|head| centred_short.unwrap_or(head));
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
