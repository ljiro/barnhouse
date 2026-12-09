# ADR 0043: Count shown lines, and offer snippets centred on the task

- Status: accepted for the metric; centred snippets opt-in, measured: no change
- Date: 2026-12-09
- Phase: 35 (35b and the session benchmark)

## Context

Packets show at most the first 60 lines of a symbol, or the first 15 when
that does not fit (ADR 0027). A change further down is not shown.

The metric that should have seen this did not. `snippet_hit`
([ADR 0033](0033-honest-evaluation.md)) tested the changed lines against
the item's `evidence.lines`, which is the symbol's whole line range: the
compiler reads the excerpt but keeps the range of the search hit. A symbol
shown by 15 of 200 lines counted as covering all 200.

## Decisions

1. **`snippet_hit` counts shown lines**: from the item's first line, one
   per snippet line, skipping the ranges named by "not shown" markers.
   `shown_coverage` adds the share of changed lines shown.
2. **Earlier `snippet_hit` numbers are not corrected.** They are upper
   bounds on the absolute rate. Differences between builds may be wrong in
   either direction; none has been re-measured. This covers the snippet
   claims in ADRs 0024–0027 and 0033, the
   [honest-evaluation report](../performance/honest-eval-2026-12-04.md),
   the [Phase 29 report](../performance/phase29-retrieval-2026-12-08.md)
   and the snippet guard in ADR 0036's decision rule. The gain claimed for
   shortened symbols (ADR 0027, +0.019) is the most exposed: its 15-line
   form was credited with the whole symbol. Ranking metrics and token
   counts are unaffected.
3. **`[context] centred_snippets`, off.** A long symbol keeps its first 3
   lines and shows the window with the most distinct task words (substring
   match, first 200 lines of the symbol), only when it holds more of them
   than the first lines. Left-out ranges are named. With the setting off,
   packets are as before.
4. **`scripts/session-benchmark.py`** runs four related queries per task
   and reports session tokens, recall and the share of tokens repeating
   code already shown, to decide whether sending items once per session
   (35a) is worth building. Its follow-up queries are synthetic.

## Results

Pooled tuning and held-out (360 tasks, budgets 2,000 and 8,000):
[report](../performance/phase35-snippets-session-2026-12-09.md). Centred
snippets changed nothing significantly: `snippet_hit` +0.008 at both budgets
(p=0.46, 0.51), `shown_coverage` +0.006 and +0.008, tokens within noise,
ranking identical. The setting stays off and the frozen sets were not run.
The session benchmark puts the share of tokens repeating shown code at 0.19
(2,000) and 0.22 (8,000), on synthetic follow-up queries.

Agent task success is not measured by any of this.
