# ADR 0027: Shortened long symbols

> **Correction (2026-12-09, [ADR 0043](0043-centred-snippets-and-shown-lines.md)):** the snippet metric here
> counted a symbol's whole line range, not the lines shown. Its rates are
> upper bounds and its differences have not been re-measured.

- Status: accepted
- Date: 2026-12-03

## Context

Selection fills the budget in rank order and skips an item that does not
fit, so a highly ranked long symbol could be skipped while lower-ranked
small items took the space (the audit counted 4.2 such items per
2,000-token packet). Since ADR 0025 a skipped symbol still appears as a
signature line, but not with any of its body.

## Decision

A symbol whose snippet has more than 20 lines also offers a shortened form:
its first 15 lines and a line `… lines A–B not shown`. When the full form
does not fit, selection takes the shortened form if that fits, before
lower-ranked items fill the space. The cost of each form is estimated on
its rendered text (ADR 0024).

## Consequences

- TypeScript held-out at 2,000 tokens: 22 of 1,868 items (17 of 60 tasks)
  are shortened; at 8,000 none. Real packet size unchanged (mean 1,845
  tokens).
- Recall@10, MRR and P@5 are unchanged on five of six datasets; Python
  tuning MRR 0.559 → 0.568. The benefit (the start of a body instead of a
  signature for a highly ranked symbol) is not something the offline
  benchmarks measure.

## Re-measured (2026-12-04, parent commit, [ADR 0033](0033-honest-evaluation.md), [report](../performance/honest-eval-2026-12-04.md))

The benefit called unmeasurable above is measured by the new snippet metric:
snippets covering changed lines at 2,000 tokens +0.019 (7 tasks up, 0 down,
p = 0.018). Ranking metrics: no change.
