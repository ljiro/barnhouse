# 37b-2 — Ranked packet memories: other normalisations

Read first: ADR 0054 (the first attempt and why it failed),
[37b](37b-memory-bm25-retrieval.md).

## Goal

Retry the packet flag `memory_bm25` (one any-word full-text query, limit 50,
instead of one query per term) with relevance that does not give the best
hit 1.0 whatever its score. Variants (`[context] memory_bm25 = ...`):

| Value | Relevance of a memory | Dropped |
|---|---|---|
| `off` (default) | share of task terms it matches, one query per term (today) | – |
| `top` | BM25 / best BM25 of the query (ADR 0054; the control, expected to fail again) | – |
| `absolute` | `min(1, bm25 / REF)` (bm25 sign-flipped, higher is better) | `bm25 < FLOOR` |
| `share` | share of task terms the memory matches (as today), from the one any-word query | – |
| `combined` | `sqrt(share × min(1, bm25 / REF))` | `bm25 < FLOOR` |

The citation boost (0.75), the task/session scope boost and `memory_applies`
are unchanged. `REF` and `FLOOR` come from a small grid chosen on the tuning
sets only (FLOOR ∈ {0, 1, 2}, REF ∈ {4, 8}); the held-out sets then confirm.

## Decision rule (written before any measurement)

Same as ADR 0054: a variant goes to the frozen run only if, on pooled tuning +
held-out (360 tasks), `--seed-memories` K = 20 and 100, budgets 2,000 and
8,000:

1. recall@10 and MRR are not worse (p ≥ 0.05 or positive) in all four cells;
2. memory items per packet rise by no more than 10% in all four cells
   (against flag off);
3. added, because it was what failed visibly in ADR 0054: snippet hit is not
   worse (p ≥ 0.05 or positive) in all four cells.

Tokens are reported beside every result. Nothing is "better" for passing
this: memory usefulness is not measured (seeded memories are synthetic and
recall counts code files), so a variant that passes is only safe to ship
opt-in (off); with no measured benefit it is not made the default. The frozen
sets are run once, on the final build, for the passing variants only; a gain
on pooled tuning + held-out may vanish there. If no variant passes, only an
ADR recording the negative result is committed.

Comparison: `scripts/compare-evals.py` (paired intervals + permutation test;
"no change" unless p < 0.05 and the interval excludes 0).
