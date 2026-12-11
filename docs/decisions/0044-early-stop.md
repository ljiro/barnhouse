# ADR 0044: End a packet below a share of the top score

- Status: implemented; opt-in when written, **on by default since [ADR 0059](0059-early-stop-default.md)**; measured offline (tokens down, recall unchanged)
- Date: 2026-12-09
- Phase: 35 (35c)

## Context

A packet fills its budget with the highest-ranked items that fit
([ADR 0032](0032-covering-symbols-keep-their-files-rank.md), [ADR 0036](0036-one-pass-selection-and-retrieval-experiments.md)).
At 8,000 tokens the candidate caps bind before the budget, so the tail often
holds items far weaker than the head. Those cost tokens in every call.

## Decision

`[context] early_stop` (bool, default **off** when written; **on** since ADR 0059). With it on, after selection
and outlining, the final item list (mandatory first, then by descending
weighted score) is cut as follows:

- the first 5 items (`EARLY_STOP_MIN_ITEMS`) are always kept;
- mandatory items are always kept;
- from the sixth item on, the list ends before the first non-mandatory item
  whose score is below 0.7 (`EARLY_STOP_TOP_RATIO`) of the highest
  non-mandatory score. That item and all after it become exclusions with
  reason `early stop: score below the early-stop floor`, and the packet's
  token estimate drops by their cost.

The constants are not settings. `early_stop_len` in `barnhouse-context::select`
is a pure function of the scores, so the result is deterministic; the cut only
removes a tail, so output above the footer for the kept items is unchanged
between compiles (prompt caching). Costs are still estimated on rendered
items, and `fit_rendered` runs afterwards. With the setting off, no code of
the rule runs and packets are byte-identical to before.

### History: the first rule never fired

The first version ended the list before an item scoring below 0.6 of the
*previous* item. Scores are compressed: the smallest item-to-item ratio after
the fifth item was 0.755 in a sample of 480 packets, so 0.6 never fired. The
pooled eval was identical to off on every metric with zero early-stop
exclusions. A step rule at 0.9 or 0.8 fires but cuts little; the rule
relative to the top item was better (see below) and replaced it in Phase 35c.

## Results

Phase 35c, [report](../performance/phase35c-early-stop-2026-12-09.md):
`eval-at-parent.py` and `compare-evals.py` on 360 pooled tuning+held-out
tasks at 2,000 and 8,000 tokens.

- 0.6 step rule: no change on any metric (never fires).
- Step rules 0.9 and 0.8: recall unchanged; tokens -1.3% / -0.5% (2,000) and
  -3.6% / -2.6% (8,000).
- Top-relative floor 0.6 and 0.7: recall@10, precision@5 and
  `shown_coverage` identical; tokens -1.1% / -1.9% (2,000), -3.5% / -5.5%
  (8,000), all significant (p < 0.001). Reciprocal rank moved by at most
  0.001 (p >= 0.25).
- Floor 0.8 loses recall (-0.007, not significant) and `shown_coverage`
  (-0.015 at 8,000, p < 0.001) while cutting 41% of tokens at 8,000; 0.9 loses
  recall@10 by 0.07. 0.7 sits next to this edge.
- Frozen sets (178 tasks), run once for 0.7: recall@10, precision@5,
  `shown_coverage` identical; tokens -1.5% (2,000) and -5.4% (8,000).

0.7 was chosen as the loosest floor that showed no loss. The setting stays
**off**: the offline metrics measure ranked recall and shown lines, not whether
an agent succeeds with a shorter packet, and the margin to the 0.8 floor,
which does lose coverage, is small. The measured scratch build compared against the first
item, the committed rule against the highest non-mandatory score; they differ
only when mandatory items (memories) precede the list, which the eval
workspaces are not expected to have (not verified per task). The committed build was
checked on the frozen Go set only and matched.
