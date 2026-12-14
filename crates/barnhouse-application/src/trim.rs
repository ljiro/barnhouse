//! Trimming results to a token budget (`max_tokens`). One rule for every
//! caller: whole items are dropped from the end, and cost is
//! `ceil(chars / 3.5)` (ADR 0024) of the result exactly as the caller will
//! render it. Warnings and freshness are part of every rendering, so they
//! are never dropped: a budget too small for them yields no items.

use barnhouse_context::estimate_text;
use barnhouse_shared::CancelToken;
use barnhouse_workspace::WorkspaceLayout;
use serde::Serialize;

use crate::edit_context::{FileContext, MAX_MEMORIES};
use crate::error::AppResult;
use crate::knowledge::{EvidencePage, KnowledgeService, SearchRequest, TraceReport};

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

/// Stands in for the cursor of a cut page while its size is measured.
const CURSOR_SLOT: &str = "0000000000";

/// Trim a page of evidence. `first_page` says no cursor led here. For paged
/// results `cursor_after(n)` is the cursor following the first `n` items, so
/// the next page starts at the first item left out; with no items shown
/// there is none.
pub fn trim_page(
    page: EvidencePage,
    max_tokens: u32,
    first_page: bool,
    cursor_after: Option<&dyn Fn(u32) -> AppResult<Option<String>>>,
    render: impl Fn(&Budgeted<EvidencePage>) -> String,
) -> AppResult<Budgeted<EvidencePage>> {
    let len = page.items.len();
    let total = page
        .total
        .or_else(|| (first_page && page.next_cursor.is_none()).then_some(len as u64));
    let cut = |k: usize| {
        let mut out = page.clone();
        out.items.truncate(k);
        if k < len {
            out.next_cursor = (k > 0 && cursor_after.is_some()).then(|| CURSOR_SLOT.to_owned());
        }
        Budgeted {
            result: out,
            budget: Some(Trimmed {
                shown: k as u64,
                total,
            }),
        }
    };
    let k = fit_prefix(len, max_tokens, |k| render(&cut(k)));
    let mut out = cut(k);
    if k < len
        && k > 0
        && let Some(after) = cursor_after
    {
        out.result.next_cursor = after(u32::try_from(k).unwrap_or(u32::MAX))?;
    }
    Ok(out)
}

/// Trim the result of `knowledge.search(request)` to `max_tokens`. When the
/// cut leaves items out, the continuation cursor comes from searching again
/// with the shorter limit.
pub fn trim_search(
    knowledge: &impl KnowledgeService,
    layout: &WorkspaceLayout,
    request: &SearchRequest,
    page: EvidencePage,
    max_tokens: u32,
    cancel: &CancelToken,
    render: impl Fn(&Budgeted<EvidencePage>) -> String,
) -> AppResult<Budgeted<EvidencePage>> {
    let after = |n: u32| {
        let shorter = SearchRequest {
            limit: n,
            ..request.clone()
        };
        knowledge
            .search(layout, &shorter, cancel)
            .map(|p| p.next_cursor)
    };
    trim_page(
        page,
        max_tokens,
        request.cursor.is_none(),
        Some(&after),
        render,
    )
}

/// Trim a trace or impact report. Steps are in traversal order, so the
/// nearest are kept.
pub fn trim_trace(
    report: TraceReport,
    max_tokens: u32,
    render: impl Fn(&Budgeted<TraceReport>) -> String,
) -> Budgeted<TraceReport> {
    let total = report.total;
    let cut = |k: usize| {
        let mut out = report.clone();
        out.steps.truncate(k);
        Budgeted {
            result: out,
            budget: Some(Trimmed {
                shown: k as u64,
                total,
            }),
        }
    };
    cut(fit_prefix(report.steps.len(), max_tokens, |k| {
        render(&cut(k))
    }))
}

/// Trim a file's context: memories are kept before dependents. Changed
/// symbols and warnings are not items and stay.
pub fn trim_file_context(
    ctx: FileContext,
    max_tokens: u32,
    render: impl Fn(&Budgeted<FileContext>) -> String,
) -> Budgeted<FileContext> {
    let len = ctx.memories.len() + ctx.dependents.len();
    // The memory lookup stops at its cap without saying so.
    let capped = ctx.truncated || ctx.memories.len() >= MAX_MEMORIES as usize;
    let total = (!capped).then_some(len as u64);
    let cut = |k: usize| {
        let mut out = ctx.clone();
        out.dependents
            .truncate(k.saturating_sub(out.memories.len()));
        out.memories.truncate(k);
        Budgeted {
            result: out,
            budget: Some(Trimmed {
                shown: k as u64,
                total,
            }),
        }
    };
    cut(fit_prefix(len, max_tokens, |k| render(&cut(k))))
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
