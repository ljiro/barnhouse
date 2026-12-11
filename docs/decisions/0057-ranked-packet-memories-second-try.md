# ADR 0057: Ranked packet memories, second try: rejected again

- Status: negative result; nothing merged, packets unchanged
- Date: 2026-12-11
- Phase: 37 (37b-2); follows ADR 0054

## Decision

Packet memories keep one full-text query per task word, relevance = share of
words matched. No `memory_bm25` flag is shipped. The decision rule was
written first ([37b-2](../tasks/phase-37/37b-2-memory-bm25-variants.md)): the
rule of ADR 0054 (recall@10 and MRR not worse, memory items per packet up by
no more than 10%, at K = 20 and 100, budgets 2,000 and 8,000) plus snippet
hit not worse.

## What was tried

One any-word query (limit 50) in place of the per-term queries, with
relevance: `top` (BM25 / best hit, the ADR 0054 control), `absolute`
(`min(1, bm25 / REF)`, hits under a floor dropped), `share` (share of task
words matched, as today) and `combined` (`sqrt(share × absolute)`). Absolute
grid on the tuning sets: floor {0, 1, 2} × REF {4, 8}. Tuning sets only
(180 tasks, three languages), `--seed-memories` K, flag off against each
variant, same binary, `--config-append`. Holdout and frozen sets were not run:
no variant reached them.

## Results (tuning, 180 tasks; mean per packet)

recall@10, MRR and precision@5 were unchanged (differences of 0.000 or
−0.007 / p ≥ 0.09) in every cell for every variant. Memory items (off → variant)
and tokens:

| K | Budget | Variant | Memory items | Code items | Snippet hit | Tokens |
|---|---|---|---|---|---|---|
| 20 | 2,000 | top | 1.41 → 10.57 | 26.4 → 21.0 | −0.044 (worse) | −1 (n.s.) |
| 20 | 2,000 | share | 1.41 → 1.38 | no change | 0 | 0 |
| 20 | 8,000 | top | 19.3 → 19.7 | 0 | 0 | 0 |
| 20 | 8,000 | share | 19.3 → 19.3 | 0 | 0 | 0 |
| 100 | 2,000 | top | 1.40 → 16.9 | 26.4 → 16.7 | −0.083 (worse) | 0 |
| 100 | 2,000 | share | 1.40 → 1.58 (+13%, n.s.) | 0 | 0 | +2 |
| 100 | 8,000 | top | 19.3 → 49.8 | 51.2 → 49.8 | 0 | **+1,346** |
| 100 | 8,000 | share | 19.3 → 46.5 (+141%) | 51.2 → 50.6 | 0 | **+1,346** |

- `top` reproduces ADR 0054 (memory items +15 at 2,000, K = 100).
- `share` fails the rule at K = 100 (+13% at 2,000, +141% at 8,000). The
  cause is the pool, not the relevance: one query returns up to 50 memories,
  the per-term queries about 19 (10 per word, overlapping). Relevance is the
  same as today, so there is nothing for the one query to gain.
- `absolute` and `combined` are degenerate on this data. In the seeded
  workspaces (memories made of the task's own words) nearly every memory
  holds most task words, so FTS5's idf is clamped to about 0 and almost
  every BM25 score is ≈ 0 (median < 0.0001; maximum 4.3). With floor 0 the
  relevance is ≈ 0 and memory items still rise +26.6 at 8,000, K = 100. With
  floor ≥ 1 memory items fall to 0.006 (−99%) and tokens by 36 at 2,000:
  the rule's size bound is met only by switching memories off, so it is not
  counted as a pass.

## Why, and what this does not show

- Absolute BM25 depends on the number of memories and on how many contain
  each word, so no fixed floor or scale transfers between workspaces. A
  relative score (ADR 0054) inflates; an absolute one cannot be tuned here.
- The seeded corpus cannot show a BM25 benefit: its memories are uniform in
  vocabulary, which is exactly where BM25 has nothing to weigh. A
  workspace with real, varied memories might behave differently; there is no
  such data and recall counts code files only, so memory usefulness stays
  unmeasured.
- Holdout and frozen sets were not run; the verdict rests on tuning alone,
  where every variant already failed or was degenerate.

## Consequences

- Packets and configuration are unchanged; the experiment code is not
  committed.
- A retry would need a corpus of real memories with varied vocabulary and a
  fixed pool size, so that only the relevance differs.
