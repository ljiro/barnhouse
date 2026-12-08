# ADR 0032: A covering symbol keeps its file's rank

- Status: accepted
- Date: 2026-12-04
- Since 2026-12-08 the default is one-pass selection (ADR 0036); this applies
  with `one_pass_selection = false`.

## Context

Phase 25c was to scale the candidate limits (40 symbols, 30 files) with the
budget, because after ADR 0025 recall@10 at 8,000 tokens fell below 2,000's
(TypeScript held-out 0.660 vs 0.689). Tracing the cases where 2,000 won
showed a different cause: a file candidate ranked high (e.g. 0.69 for
`hono:src/jsx/dom/render.ts`) was excluded as "covered" by a symbol of the
same file that ranked low (0.657), so the file fell from rank 16 to 27 and
out of the top ten files. At 2,000 that symbol did not fit, nothing covered
the file, and it kept its place.

## Decision

1. When a file candidate is covered by an included symbol of the same
   file, the symbol takes the file's stronger evidence: each score feature
   becomes the maximum of the two (as when one candidate is seen twice),
   the total is recomputed with the configured weights, and the file's
   reasons are added. The file stays excluded as a duplicate. Covering can
   no longer rank a file lower.
2. The candidate limits stay fixed. Doubling them from 4,000 tokens was
   measured and changed no recall or MRR value on any dataset (search
   supplies fewer candidates than the limits allow), so it was not adopted.

## Consequences

`scripts/benchmark.sh ts py go`, before → after (grep recall@10 in brackets):

| Dataset | Budget | Recall@10 | MRR | P@5 |
|---|---|---|---|---|
| TypeScript held-out | 2,000 | 0.689 → 0.733 | 0.401 → 0.559 | 0.163 → 0.180 |
| TypeScript held-out | 8,000 | 0.660 → 0.750 | 0.401 → 0.581 | 0.163 → 0.190 |
| TypeScript tuning | 2,000 | 0.707 → 0.753 | 0.383 → 0.600 | 0.150 → 0.197 |
| TypeScript tuning | 8,000 | 0.703 → 0.749 | 0.385 → 0.617 | 0.150 → 0.203 |
| Python held-out | 2,000 | 0.767 → 0.767 | 0.436 → 0.542 | 0.173 → 0.173 |
| Python held-out | 8,000 | 0.733 → 0.758 | 0.431 → 0.557 | 0.170 → 0.177 |
| Python tuning | 2,000 / 8,000 | 0.779 → 0.779 | 0.568 → 0.608 / 0.562 → 0.606 | 0.200 / 0.197 (same) |
| Go held-out | 2,000 / 8,000 | 0.892 → 0.908 | 0.658 → 0.722 / 0.659 → 0.722 | 0.190 → 0.193 |
| Go tuning | 2,000 / 8,000 | 0.903 → 0.911 | 0.538 → 0.757 / 0.537 → 0.758 | 0.187 → 0.200 |

(grep recall@10: TypeScript 0.632/0.633, Python 0.696/0.619, Go
0.803/0.833.) No value fell; 8,000 now scores at least as well as 2,000.
Rendered packets hold the same items; only their order changes. Raw
results: `docs/performance/results/2026-12-04-phase25c-*.json`.

## Re-measured (2026-12-04, parent commit, [ADR 0033](0033-honest-evaluation.md), [report](../performance/honest-eval-2026-12-04.md))

Holds: at 2,000 tokens recall@10 +0.016, MRR +0.133 [+0.104, +0.163], P@5
+0.009; at 8,000 recall@10 +0.030, MRR +0.141, P@5 +0.012; all p < 0.01
(360 tasks pooled). The 25d graph boost, measured only at the pinned
commit, showed no measurable effect either way.
