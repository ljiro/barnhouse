//! Retrieval-quality metrics over ranked keys (e.g. `repo:path`).

use std::collections::HashSet;

/// Fraction of the top `k` results that are relevant (divides by `k`).
pub fn precision_at(ranked: &[String], relevant: &HashSet<String>, k: usize) -> f64 {
    if k == 0 {
        return 0.0;
    }
    let hits = ranked
        .iter()
        .take(k)
        .filter(|r| relevant.contains(*r))
        .count();
    hits as f64 / k as f64
}

/// Fraction of relevant items found in the top `k`.
pub fn recall_at(ranked: &[String], relevant: &HashSet<String>, k: usize) -> f64 {
    if relevant.is_empty() {
        return 0.0;
    }
    let found: HashSet<&String> = ranked
        .iter()
        .take(k)
        .filter(|r| relevant.contains(*r))
        .collect();
    found.len() as f64 / relevant.len() as f64
}

/// Reciprocal rank of the first relevant result (0 if none).
pub fn reciprocal_rank(ranked: &[String], relevant: &HashSet<String>) -> f64 {
    ranked
        .iter()
        .position(|r| relevant.contains(r))
        .map_or(0.0, |i| 1.0 / (i as f64 + 1.0))
}

/// Share of entries that repeat an earlier entry.
pub fn duplicate_rate(entries: &[String]) -> f64 {
    if entries.is_empty() {
        return 0.0;
    }
    let mut seen = HashSet::new();
    let dups = entries.iter().filter(|e| !seen.insert(*e)).count();
    dups as f64 / entries.len() as f64
}

/// Remove repeats, keeping first occurrences (rank order).
pub fn dedupe(entries: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    entries
        .iter()
        .filter(|e| seen.insert((*e).clone()))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| (*x).to_owned()).collect()
    }

    fn set(v: &[&str]) -> HashSet<String> {
        v.iter().map(|x| (*x).to_owned()).collect()
    }

    #[test]
    fn metrics_on_known_rankings() {
        let ranked = s(&["a", "x", "b", "y", "z", "c"]);
        let rel = set(&["a", "b", "c", "d"]);
        assert!((precision_at(&ranked, &rel, 5) - 0.4).abs() < 1e-9);
        assert!((recall_at(&ranked, &rel, 10) - 0.75).abs() < 1e-9);
        assert!((reciprocal_rank(&ranked, &rel) - 1.0).abs() < 1e-9);
        assert!((reciprocal_rank(&s(&["x", "y", "b"]), &rel) - 1.0 / 3.0).abs() < 1e-9);
        assert_eq!(reciprocal_rank(&s(&["x"]), &rel), 0.0);
        assert_eq!(recall_at(&ranked, &HashSet::new(), 10), 0.0);
        assert!((duplicate_rate(&s(&["a", "a", "b", "a"])) - 0.5).abs() < 1e-9);
        assert_eq!(dedupe(&s(&["a", "a", "b", "a"])), s(&["a", "b"]));
    }
}
