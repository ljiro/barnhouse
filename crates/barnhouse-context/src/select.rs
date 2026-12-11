//! Candidate merging, de-duplication and budget-bounded selection.

use std::collections::BTreeMap;

use barnhouse_domain::context::{Exclusion, ItemKind, ScoreBreakdown, ScoreWeights};

/// Where a code candidate points (for de-duplication).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub repository: String,
    pub path: String,
    pub lines: Option<(u32, u32)>,
}

/// A scored candidate. `T` carries the payload (evidence, memory, ...).
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate<T> {
    pub key: String,
    pub kind: ItemKind,
    pub features: ScoreBreakdown,
    pub mandatory: bool,
    pub reasons: Vec<String>,
    pub matched_terms: Vec<String>,
    pub location: Option<Location>,
    pub estimated_tokens: u32,
    /// Cost of a shortened form (a long symbol's first lines), offered when
    /// the full one does not fit.
    pub short_tokens: Option<u32>,
    /// Selected in its shortened form.
    pub shortened: bool,
    /// Times agents were given this item recently. Only breaks ties between
    /// otherwise equal candidates (most delivered first); never a score.
    pub delivered: u64,
    pub payload: T,
}

impl<T> Candidate<T> {
    /// Merge another sighting of the same key: keep the strongest features,
    /// union reasons and matched terms.
    pub fn merge(&mut self, other: Candidate<T>) {
        let f = &mut self.features;
        let o = other.features;
        f.relevance = f.relevance.max(o.relevance);
        f.dependency_proximity = f.dependency_proximity.max(o.dependency_proximity);
        f.freshness = f.freshness.max(o.freshness);
        f.memory_relevance = f.memory_relevance.max(o.memory_relevance);
        f.source_confidence = f.source_confidence.max(o.source_confidence);
        f.change_frequency = f.change_frequency.max(o.change_frequency);
        f.agent_access = f.agent_access.max(o.agent_access);
        self.mandatory |= other.mandatory;
        self.delivered = self.delivered.max(other.delivered);
        for r in other.reasons {
            if !self.reasons.contains(&r) {
                self.reasons.push(r);
            }
        }
        for t in other.matched_terms {
            if !self.matched_terms.contains(&t) {
                self.matched_terms.push(t);
            }
        }
    }
}

/// Result of [`select`].
#[derive(Debug, Clone, PartialEq)]
pub struct Selection<T> {
    /// Included, in rank order, with weighted scores.
    pub included: Vec<Candidate<T>>,
    /// All exclusions, highest score first.
    pub excluded: Vec<Exclusion>,
    pub estimated_tokens: u32,
    /// Mandatory items alone exceeded the budget.
    pub mandatory_over_budget: bool,
}

/// A kept item scoring below this share of the top item's score ends the
/// packet (`context.early_stop`, ADR 0044). Chosen by the Phase 35c sweep: a
/// step rule against the previous item never fired at 0.6, and 0.8 lost
/// recall; 0.7 cut tokens without losing any.
pub const EARLY_STOP_TOP_RATIO: f64 = 0.7;
/// Items always kept before the early stop can apply.
pub const EARLY_STOP_MIN_ITEMS: usize = 5;

/// How many items of a ranked list to keep when ending at a score floor.
///
/// `items` are `(mandatory, score)` in rank order (mandatory first, then by
/// descending score). Mandatory items and the first
/// [`EARLY_STOP_MIN_ITEMS`] items are always kept; after that the list ends
/// before the first non-mandatory item scoring below
/// [`EARLY_STOP_TOP_RATIO`] of the highest non-mandatory score. Pure and
/// deterministic.
pub fn early_stop_len(items: &[(bool, f64)]) -> usize {
    let Some(&(_, top)) = items.iter().find(|(mandatory, _)| !mandatory) else {
        return items.len();
    };
    let start = EARLY_STOP_MIN_ITEMS.max(1);
    for (i, &(mandatory, score)) in items.iter().enumerate().skip(start) {
        if !mandatory && score < EARLY_STOP_TOP_RATIO * top {
            return i;
        }
    }
    items.len()
}

fn contains(outer: (u32, u32), inner: (u32, u32)) -> bool {
    outer.0 <= inner.0 && inner.1 <= outer.1 && outer != inner
}

/// Merge candidates by key, rank by weighted score (mandatory first, ties by
/// key for determinism), drop duplicates, and fill the budget.
///
/// De-duplication: a file candidate is covered when a symbol from the same
/// file is included; a symbol nested inside an included symbol of the same
/// file is covered by it. Mandatory candidates are always included, even
/// over budget (reported via `mandatory_over_budget`).
pub fn select<T>(
    candidates: Vec<Candidate<T>>,
    weights: &ScoreWeights,
    budget: u32,
) -> Selection<T> {
    run(candidates, weights, budget, false)
}

/// [`select`] with files and symbols decided in one ranked pass
/// (`context.one_pass_selection`, the default). A file's best symbol first takes the
/// file's evidence, with the two relevances combined as independent signals
/// (`1 - (1 - a)(1 - b)`) rather than the larger one, so it ranks at or
/// above its file; a file is then covered if one of its symbols is already
/// included, and otherwise competes at its own rank.
pub fn select_one_pass<T>(
    candidates: Vec<Candidate<T>>,
    weights: &ScoreWeights,
    budget: u32,
) -> Selection<T> {
    run(candidates, weights, budget, true)
}

/// Give each non-mandatory file's evidence to its best symbol.
fn combine_files_into_symbols<T>(
    merged: &mut BTreeMap<String, Candidate<T>>,
    weights: &ScoreWeights,
) {
    let mut best: BTreeMap<(String, String), (f64, String)> = BTreeMap::new();
    for (key, c) in merged.iter() {
        let Some(l) = c.location.as_ref().filter(|_| c.kind == ItemKind::Symbol) else {
            continue;
        };
        let total = c.features.weighted(weights).total;
        let entry = best
            .entry((l.repository.clone(), l.path.clone()))
            .or_insert((total, key.clone()));
        // Keys are visited in order: ties keep the first.
        if total > entry.0 {
            *entry = (total, key.clone());
        }
    }
    let files: Vec<(String, ScoreBreakdown, Vec<String>)> = merged
        .values()
        .filter(|c| c.kind == ItemKind::File && !c.mandatory)
        .filter_map(|c| {
            let l = c.location.as_ref()?;
            let (_, symbol) = best.get(&(l.repository.clone(), l.path.clone()))?;
            Some((symbol.clone(), c.features, c.reasons.clone()))
        })
        .collect();
    for (symbol, o, reasons) in files {
        let Some(cover) = merged.get_mut(&symbol) else {
            continue;
        };
        let f = &mut cover.features;
        f.relevance = 1.0 - (1.0 - f.relevance) * (1.0 - o.relevance);
        take_strongest(f, &o);
        for r in reasons {
            if !cover.reasons.contains(&r) {
                cover.reasons.push(r);
            }
        }
    }
}

/// Raise every feature to at least the other sighting's.
fn take_strongest(f: &mut ScoreBreakdown, o: &ScoreBreakdown) {
    f.relevance = f.relevance.max(o.relevance);
    f.dependency_proximity = f.dependency_proximity.max(o.dependency_proximity);
    f.freshness = f.freshness.max(o.freshness);
    f.memory_relevance = f.memory_relevance.max(o.memory_relevance);
    f.source_confidence = f.source_confidence.max(o.source_confidence);
    f.change_frequency = f.change_frequency.max(o.change_frequency);
    f.agent_access = f.agent_access.max(o.agent_access);
}

fn run<T>(
    candidates: Vec<Candidate<T>>,
    weights: &ScoreWeights,
    budget: u32,
    one_pass: bool,
) -> Selection<T> {
    let mut merged: BTreeMap<String, Candidate<T>> = BTreeMap::new();
    for c in candidates {
        match merged.get_mut(&c.key) {
            Some(existing) => existing.merge(c),
            None => {
                merged.insert(c.key.clone(), c);
            }
        }
    }
    if one_pass {
        combine_files_into_symbols(&mut merged, weights);
    }
    let mut ranked: Vec<Candidate<T>> = merged
        .into_values()
        .map(|mut c| {
            c.features = c.features.weighted(weights);
            c
        })
        .collect();
    ranked.sort_by(|a, b| {
        b.mandatory
            .cmp(&a.mandatory)
            .then(b.features.total.total_cmp(&a.features.total))
            // Symbols before files at equal score: they are more specific.
            .then((a.kind == ItemKind::File).cmp(&(b.kind == ItemKind::File)))
            .then(b.delivered.cmp(&a.delivered))
            .then(a.key.cmp(&b.key))
    });

    let mut included: Vec<Candidate<T>> = Vec::new();
    let mut excluded = Vec::new();
    let mut used = 0u32;
    let mut mandatory_over_budget = false;
    let mut deferred_files: Vec<Candidate<T>> = Vec::new();

    for c in ranked {
        // Files are decided after symbols so symbol coverage is known.
        if c.kind == ItemKind::File && !c.mandatory {
            if !one_pass {
                deferred_files.push(c);
                continue;
            }
            if let Some(at) = symbol_of_file(&included, &c) {
                excluded.push(exclusion(
                    &c,
                    format!("duplicate: covered by {}", included[at].key),
                ));
                continue;
            }
        }
        if let Some(cover) = covering_symbol(&included, &c) {
            excluded.push(exclusion(&c, format!("duplicate: covered by {cover}")));
            continue;
        }
        if c.mandatory || used.saturating_add(c.estimated_tokens) <= budget {
            used = used.saturating_add(c.estimated_tokens);
            if used > budget {
                mandatory_over_budget = true;
            }
            included.push(c);
        } else if let Some(short) = c.short_tokens.filter(|s| used.saturating_add(*s) <= budget) {
            // Its first lines, rather than skipping it for lower-ranked items.
            let mut c = c;
            used = used.saturating_add(short);
            c.estimated_tokens = short;
            c.shortened = true;
            included.push(c);
        } else {
            excluded.push(exclusion(&c, "budget".to_owned()));
        }
    }
    if one_pass {
        // A file taken because its best symbol did not fit may be followed
        // by a smaller symbol of it, which then stands for the file.
        let mut at = 0;
        while at < included.len() {
            let c = &included[at];
            if c.kind == ItemKind::File && !c.mandatory && symbol_of_file(&included, c).is_some() {
                let file = included.remove(at);
                used = used.saturating_sub(file.estimated_tokens);
                deferred_files.push(file);
            } else {
                at += 1;
            }
        }
    }
    for c in deferred_files {
        let covered = symbol_of_file(&included, &c);
        if let Some(at) = covered {
            excluded.push(exclusion(
                &c,
                format!("duplicate: covered by {}", included[at].key),
            ));
            // The symbol now stands for its file: it keeps the file's
            // stronger evidence, so covering never ranks the file lower.
            let cover = &mut included[at];
            let f = &mut cover.features;
            let o = &c.features;
            take_strongest(f, o);
            cover.features = cover.features.weighted(weights);
            for r in &c.reasons {
                if !cover.reasons.contains(r) {
                    cover.reasons.push(r.clone());
                }
            }
        } else if used.saturating_add(c.estimated_tokens) <= budget {
            used = used.saturating_add(c.estimated_tokens);
            included.push(c);
        } else {
            excluded.push(exclusion(&c, "budget".to_owned()));
        }
    }
    included.sort_by(|a, b| {
        b.mandatory
            .cmp(&a.mandatory)
            .then(b.features.total.total_cmp(&a.features.total))
            .then(b.delivered.cmp(&a.delivered))
            .then(a.key.cmp(&b.key))
    });
    excluded.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.key.cmp(&b.key)));
    Selection {
        included,
        excluded,
        estimated_tokens: used,
        mandatory_over_budget,
    }
}

/// The first included symbol of a candidate's file.
fn symbol_of_file<T>(included: &[Candidate<T>], c: &Candidate<T>) -> Option<usize> {
    let loc = c.location.as_ref()?;
    included.iter().position(|i| {
        i.kind == ItemKind::Symbol
            && i.location
                .as_ref()
                .is_some_and(|l| l.repository == loc.repository && l.path == loc.path)
    })
}

fn covering_symbol<'a, T>(included: &'a [Candidate<T>], c: &Candidate<T>) -> Option<&'a str> {
    let loc = c.location.as_ref()?;
    let lines = loc.lines?;
    included
        .iter()
        .find(|i| {
            i.kind == ItemKind::Symbol
                && i.location.as_ref().is_some_and(|l| {
                    l.repository == loc.repository
                        && l.path == loc.path
                        // Either range containing the other is duplicated text.
                        && l.lines.is_some_and(|other| {
                            contains(other, lines) || contains(lines, other) || other == lines
                        })
                })
        })
        .map(|i| i.key.as_str())
}

fn exclusion<T>(c: &Candidate<T>, reason: String) -> Exclusion {
    Exclusion {
        key: c.key.clone(),
        kind: c.kind,
        reason,
        estimated_tokens: c.estimated_tokens,
        score: c.features.total,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: ScoreWeights = ScoreWeights {
        relevance: 0.30,
        dependency_proximity: 0.25,
        freshness: 0.20,
        memory_relevance: 0.15,
        source_confidence: 0.10,
        change_frequency: 0.0,
        agent_access: 0.0,
    };

    fn cand(
        key: &str,
        kind: ItemKind,
        relevance: f64,
        tokens: u32,
        loc: Option<(&str, Option<(u32, u32)>)>,
    ) -> Candidate<()> {
        Candidate {
            key: key.into(),
            kind,
            features: ScoreBreakdown {
                relevance,
                dependency_proximity: 1.0,
                freshness: 1.0,
                ..ScoreBreakdown::default()
            },
            mandatory: false,
            reasons: vec![format!("hit {key}")],
            matched_terms: vec![],
            location: loc.map(|(path, lines)| Location {
                repository: "r".into(),
                path: path.into(),
                lines,
            }),
            estimated_tokens: tokens,
            short_tokens: None,
            shortened: false,
            delivered: 0,
            payload: (),
        }
    }

    fn keys(s: &Selection<()>) -> Vec<&str> {
        s.included.iter().map(|c| c.key.as_str()).collect()
    }

    #[test]
    fn ranks_and_fills_budget_deterministically() {
        let cs = vec![
            cand(
                "symbol:b",
                ItemKind::Symbol,
                0.5,
                40,
                Some(("b.ts", Some((1, 5)))),
            ),
            cand(
                "symbol:a",
                ItemKind::Symbol,
                0.9,
                40,
                Some(("a.ts", Some((1, 5)))),
            ),
            cand(
                "symbol:c",
                ItemKind::Symbol,
                0.7,
                40,
                Some(("c.ts", Some((1, 5)))),
            ),
        ];
        let s = select(cs.clone(), &W, 85);
        assert_eq!(keys(&s), vec!["symbol:a", "symbol:c"]);
        assert_eq!(s.estimated_tokens, 80);
        assert_eq!(s.excluded.len(), 1);
        assert_eq!(s.excluded[0].reason, "budget");
        assert_eq!(select(cs, &W, 85), s, "deterministic");
    }

    #[test]
    fn merges_repeated_candidates() {
        let mut a1 = cand("symbol:a", ItemKind::Symbol, 0.4, 10, None);
        a1.matched_terms = vec!["user".into()];
        let mut a2 = cand("symbol:a", ItemKind::Symbol, 0.8, 10, None);
        a2.matched_terms = vec!["service".into()];
        a2.reasons = vec!["second".into()];
        let s = select(vec![a1, a2], &W, 100);
        assert_eq!(s.included.len(), 1);
        let c = &s.included[0];
        assert_eq!(c.features.relevance, 0.8);
        assert_eq!(c.matched_terms, vec!["user", "service"]);
        assert_eq!(c.reasons.len(), 2);
    }

    #[test]
    fn deduplicates_files_and_nested_symbols() {
        let cs = vec![
            cand(
                "symbol:Class",
                ItemKind::Symbol,
                0.9,
                50,
                Some(("a.ts", Some((1, 30)))),
            ),
            cand(
                "symbol:Class.method",
                ItemKind::Symbol,
                0.8,
                20,
                Some(("a.ts", Some((5, 10)))),
            ),
            cand("file:a.ts", ItemKind::File, 0.95, 10, Some(("a.ts", None))),
            cand("file:b.ts", ItemKind::File, 0.6, 10, Some(("b.ts", None))),
        ];
        let s = select(cs, &W, 1000);
        assert_eq!(keys(&s), vec!["symbol:Class", "file:b.ts"]);
        let reasons: Vec<&str> = s.excluded.iter().map(|e| e.reason.as_str()).collect();
        assert!(
            reasons
                .iter()
                .all(|r| r.starts_with("duplicate: covered by symbol:Class")),
            "{reasons:?}"
        );
    }

    /// A file covered by one of its symbols must not fall in the ranking: the
    /// symbol takes the file's stronger evidence and reasons.
    #[test]
    fn a_covering_symbol_ranks_where_its_file_did() {
        let mut file = cand("file:a.ts", ItemKind::File, 0.9, 10, Some(("a.ts", None)));
        file.reasons = vec!["imported by b.ts".into()];
        let cs = vec![
            file,
            cand(
                "symbol:other",
                ItemKind::Symbol,
                0.7,
                10,
                Some(("c.ts", Some((1, 3)))),
            ),
            cand(
                "symbol:a#f",
                ItemKind::Symbol,
                0.5,
                10,
                Some(("a.ts", Some((1, 3)))),
            ),
        ];
        let s = select(cs, &W, 1000);
        assert_eq!(keys(&s), vec!["symbol:a#f", "symbol:other"]);
        assert!(
            s.included[0]
                .reasons
                .contains(&"imported by b.ts".to_owned())
        );
        assert_eq!(s.excluded[0].reason, "duplicate: covered by symbol:a#f");
    }

    #[test]
    fn one_pass_combines_a_file_with_its_best_symbol() {
        let candidates = || {
            vec![
                cand("file:a", ItemKind::File, 0.5, 10, Some(("a", None))),
                cand(
                    "symbol:a#f",
                    ItemKind::Symbol,
                    0.5,
                    10,
                    Some(("a", Some((1, 5)))),
                ),
                cand(
                    "symbol:b#g",
                    ItemKind::Symbol,
                    0.6,
                    10,
                    Some(("b", Some((1, 5)))),
                ),
                cand("file:c", ItemKind::File, 0.7, 10, Some(("c", None))),
            ]
        };
        // Combined: 1 - 0.5 × 0.5 = 0.75, above both others.
        let s = select_one_pass(candidates(), &W, 20);
        assert_eq!(keys(&s), ["symbol:a#f", "file:c"]);
        assert!(
            s.excluded
                .iter()
                .any(|e| e.key == "file:a" && e.reason == "duplicate: covered by symbol:a#f")
        );
        // Two passes fill with symbols before any file.
        let s = select(candidates(), &W, 20);
        assert_eq!(keys(&s), ["symbol:b#g", "symbol:a#f"]);
    }

    #[test]
    fn one_pass_never_keeps_a_file_beside_its_symbol() {
        let s = select_one_pass(
            vec![
                cand(
                    "symbol:a#big",
                    ItemKind::Symbol,
                    0.9,
                    100,
                    Some(("a", Some((1, 90)))),
                ),
                cand("file:a", ItemKind::File, 0.7, 10, Some(("a", None))),
                cand(
                    "symbol:a#small",
                    ItemKind::Symbol,
                    0.2,
                    5,
                    Some(("a", Some((91, 95)))),
                ),
            ],
            &W,
            20,
        );
        assert_eq!(keys(&s), ["symbol:a#small"]);
        assert_eq!(s.estimated_tokens, 5);
        // It keeps the file's stronger evidence.
        assert_eq!(s.included[0].features.relevance, 0.7);
    }

    #[test]
    fn enclosing_symbols_of_included_ones_are_duplicates() {
        let cs = vec![
            cand(
                "symbol:Class.method",
                ItemKind::Symbol,
                0.9,
                20,
                Some(("a.ts", Some((5, 10)))),
            ),
            cand(
                "symbol:Class",
                ItemKind::Symbol,
                0.5,
                50,
                Some(("a.ts", Some((1, 30)))),
            ),
        ];
        let s = select(cs, &W, 1000);
        assert_eq!(keys(&s), vec!["symbol:Class.method"]);
        assert_eq!(
            s.excluded[0].reason,
            "duplicate: covered by symbol:Class.method"
        );
    }

    #[test]
    fn a_long_symbol_that_does_not_fit_is_shortened_before_lower_ones_fill_in() {
        let mut long = cand(
            "symbol:long",
            ItemKind::Symbol,
            0.9,
            300,
            Some(("a.ts", Some((1, 60)))),
        );
        long.short_tokens = Some(60);
        let cs = vec![
            long,
            cand(
                "symbol:small",
                ItemKind::Symbol,
                0.5,
                40,
                Some(("b.ts", Some((1, 3)))),
            ),
        ];
        let s = select(cs, &W, 120);
        assert_eq!(keys(&s), vec!["symbol:long", "symbol:small"]);
        assert!(s.included[0].shortened && !s.included[1].shortened);
        assert_eq!(s.estimated_tokens, 100);
    }

    #[test]
    fn mandatory_items_survive_the_budget() {
        let mut must = cand("memory:constraint", ItemKind::Memory, 0.1, 80, None);
        must.mandatory = true;
        let cs = vec![must, cand("symbol:x", ItemKind::Symbol, 1.0, 30, None)];
        let s = select(cs, &W, 50);
        assert_eq!(keys(&s), vec!["memory:constraint"]);
        assert!(s.mandatory_over_budget);
        assert_eq!(s.excluded[0].key, "symbol:x");
    }

    #[test]
    fn early_stop_ends_below_a_share_of_the_top_score_after_the_minimum() {
        let scores = |v: &[f64]| v.iter().map(|s| (false, *s)).collect::<Vec<_>>();
        // Everything stays above 70% of the top score: never stops.
        let high = scores(&[0.9, 0.85, 0.8, 0.75, 0.72, 0.7, 0.66, 0.64]);
        assert_eq!(early_stop_len(&high), high.len());
        // The first item below 0.7 * 0.9 = 0.63 ends the list before it,
        // even when the decline is gradual.
        let low = scores(&[0.9, 0.85, 0.8, 0.78, 0.7, 0.64, 0.62, 0.61]);
        assert_eq!(early_stop_len(&low), 6);
        // The first five items stay however low they score.
        let early = scores(&[0.9, 0.2, 0.19, 0.18, 0.17, 0.16]);
        assert_eq!(early_stop_len(&early), 5);
        let short = scores(&[0.9, 0.2, 0.19]);
        assert_eq!(early_stop_len(&short), 3);
        assert_eq!(early_stop_len(&[]), 0);
        // Deterministic.
        assert_eq!(early_stop_len(&low), early_stop_len(&low));
    }

    #[test]
    fn early_stop_keeps_mandatory_items() {
        let mut v: Vec<(bool, f64)> = (0..4).map(|_| (true, 0.1)).collect();
        v.extend([(false, 0.9), (false, 0.8), (false, 0.2), (false, 0.1)]);
        assert_eq!(early_stop_len(&v), 6);
        let all: Vec<(bool, f64)> = (0..8)
            .map(|i| (true, if i < 6 { 0.9 } else { 0.1 }))
            .collect();
        assert_eq!(early_stop_len(&all), 8);
    }
}
