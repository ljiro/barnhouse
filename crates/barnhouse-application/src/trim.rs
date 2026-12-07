//! Trimming results to a token budget (`max_tokens`). One rule for every
//! caller: whole items are dropped from the end, and cost is
//! `ceil(chars / 3.5)` (ADR 0024) of the result exactly as the caller will
//! render it. Warnings and freshness are part of every rendering, so they
//! are never dropped: a budget too small for them yields no items.

use barnhouse_context::estimate_text;
use serde::Serialize;

/// What a budget left of a result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Trimmed {
    /// Items in the result.
    pub shown: u64,
    /// Items there are; `null` when unknown (at least `shown`).
    pub total: Option<u64>,
}

/// A result, with what its budget left when one was given.
#[derive(Debug, Clone, Serialize)]
pub struct Budgeted<T> {
    #[serde(flatten)]
    pub result: T,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub budget: Option<Trimmed>,
}

impl<T> From<T> for Budgeted<T> {
    fn from(result: T) -> Self {
        Self {
            result,
            budget: None,
        }
    }
}

/// The most leading items, of `len`, whose rendering fits in `max_tokens`
/// (0 when even none fits). `render(k)` is the whole output with `k` items
/// and must not shrink as `k` grows.
pub fn fit_prefix(len: usize, max_tokens: u32, mut render: impl FnMut(usize) -> String) -> usize {
    let (mut fits, mut over) = (0, len + 1);
    while over - fits > 1 {
        let mid = fits + (over - fits) / 2;
        if estimate_text(&render(mid)) <= max_tokens {
            fits = mid;
        } else {
            over = mid;
        }
    }
    fits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_whole_items_and_always_the_fixed_text() {
        let items = ["x".repeat(70), "y".repeat(70), "z".repeat(70)];
        let render = |k: usize| format!("{}warning: stale\n", items[..k].concat());
        // 15 chars of warning = 5 tokens; each item adds 20.
        assert_eq!(fit_prefix(3, 45, render), 2);
        assert_eq!(fit_prefix(3, 44, render), 1);
        assert_eq!(fit_prefix(3, 1_000, render), 3);
        assert_eq!(fit_prefix(3, 1, render), 0, "warnings stay, items go");
        assert_eq!(fit_prefix(0, 1, render), 0);
    }
}
