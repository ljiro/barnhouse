# Phase 35c measurements: early stop (2026-12-09)

Builds: `main` at `72a2746` (off) and a scratch build with the rule's
parameters read from environment variables (all variants one binary), then the
committed rule (ADR 0044) checked against the 0.7 variant on the frozen Go set
(identical on every metric). Tuning and held-out sets of all six repositories
pooled: 360 paired tasks, budgets 2,000 and 8,000, fresh index per task at its
parent commit (`eval-at-parent.py`, `--config-append` with
`[context] early_stop = true`), compared with `compare-evals.py` (paired
intervals, permutation test; "no change" unless p < 0.05 and the interval
excludes 0). Agent task success is not measured. Results JSON names `main`'s
HEAD commit for the scratch builds.

## Score distribution (480 packets: TypeScript and Go tuning sets, both budgets)

Ranked scores are compressed. For items after the fifth:

| Budget | Min step ratio | 1st / 5th / 50th percentile of step ratio | Median ratio to top item | Packets with a step < 0.8 / 0.9 / 0.6 |
|---|---|---|---|---|
| 2,000 (240 packets, 35 items) | 0.768 | 0.931 / 0.975 / 0.996 | 0.81 | 44 / 58 / 0 |
| 8,000 (240 packets, 54 items) | 0.755 | 0.795 / 0.976 / 0.997 | 0.77 | 140 / 188 / 0 |

The original 0.6 step rule cannot fire. The lowest item-to-top ratio was 0.50.

## Pooled results, tuning + held-out (360 tasks)

Rule "step" ends before an item below the ratio of the previous item; rule
"top" ends before an item below the ratio of the top item (items 1-5 always
kept). Means; tokens are estimated tokens per packet.

Budget 2,000:

| Variant | recall@10 | MRR | precision@5 | shown_coverage | tokens | tokens vs off |
|---|---|---|---|---|---|---|
| off | 0.789 | 0.629 | 0.181 | 0.188 | 1934 | |
| step 0.6 (ADR 0044 as first built) | 0.789 | 0.629 | 0.181 | 0.188 | 1934 | 0 (never fires) |
| step 0.9 | 0.789 | 0.629 | 0.181 | 0.188 | 1908 | -1.3% |
| step 0.8 | 0.789 | 0.629 | 0.181 | 0.188 | 1913 | -1.1% |
| top 0.6 | 0.789 | 0.629 | 0.181 | 0.188 | 1912 | -1.1% |
| **top 0.7** | 0.789 | 0.629 | 0.181 | 0.188 | 1897 | -1.9% |
| top 0.8 | 0.782 | 0.625 | 0.181 | 0.179 | 1650 | -14.7% |
| top 0.9 | 0.713 | 0.617 | 0.178 | 0.142 | 945 | -51% |

Budget 8,000:

| Variant | recall@10 | MRR | precision@5 | shown_coverage | tokens | tokens vs off |
|---|---|---|---|---|---|---|
| off | 0.787 | 0.630 | 0.181 | 0.228 | 3943 | |
| step 0.6 | 0.787 | 0.630 | 0.181 | 0.228 | 3943 | 0 (never fires) |
| step 0.9 | 0.787 | 0.630 | 0.181 | 0.228 | 3802 | -3.6% |
| step 0.8 | 0.787 | 0.630 | 0.181 | 0.228 | 3839 | -2.6% |
| top 0.6 | 0.787 | 0.630 | 0.181 | 0.228 | 3807 | -3.5% |
| **top 0.7** | 0.787 | 0.630 | 0.181 | 0.228 | 3727 | -5.5% |
| top 0.8 | 0.780 | 0.626 | 0.181 | 0.213 | 2340 | -41% |
| top 0.9 | 0.715 | 0.617 | 0.179 | 0.148 | 1012 | -74% |

Paired comparison against off:

- step 0.6 (run earlier with the shipped build): identical on every metric, no
  early-stop exclusions.
- step 0.9, step 0.8, top 0.6, top 0.7: recall@10, precision@5, snippet hit and
  `shown_coverage` differences are exactly 0. Token differences are all
  significant (p < 0.001), e.g. top 0.7: -36.9 [-48.2, -26.8] at 2,000 (down
  in 74 tasks, up in 4) and -215.5 [-229.9, -201.1] at 8,000 (down in 329, up
  in 2). MRR: top 0.6/0.7 at 8,000 moved by -0.000 (up 0, down 1 / 3 tasks,
  p = 1.0 / 0.25).
- top 0.8: recall@10 -0.007 [-0.016, -0.001], p = 0.127 (no change); MRR
  -0.003/-0.004, p < 0.001 (worse); `shown_coverage` -0.008 (p = 0.125) at
  2,000 and -0.015 [-0.027, -0.006] (p < 0.001, worse) at 8,000.
- top 0.9: recall@10 -0.076 and -0.073, `shown_coverage` -0.046 and -0.081,
  all p < 0.001 (worse).

Reciprocal rank moves slightly because an exclusion changes which items follow;
it is not a ranking change of the kept items.

## Frozen sets (178 tasks), run once, top 0.7 only

| Budget | recall@10 | MRR | precision@5 | shown_coverage | tokens (off -> on) |
|---|---|---|---|---|---|
| 2,000 | 0.751 -> 0.751 | 0.621 -> 0.620 (p=1.0) | 0.166 -> 0.166 | 0.206 -> 0.206 | 1947 -> 1918 (-29.1 [-43.9, -16.9], -1.5%) |
| 8,000 | 0.753 -> 0.753 | 0.624 -> 0.623 (p=0.13) | 0.167 -> 0.167 | 0.248 -> 0.248 | 4038 -> 3819 (-218.7 [-239.1, -198.3], -5.4%) |

## Reading

- The first rule (step 0.6) was a no-op: no item pair in the sample falls that
  far. Step rules at 0.8-0.9 fire but save 1-4%.
- A floor relative to the top item at 0.7 saves 1.9% / 5.5% of packet tokens
  with no loss on any recall metric on both the pooled and the frozen sets.
  The saving is small in absolute terms (about 30 and 220 tokens).
- The safe range is narrow: 0.8 already loses `shown_coverage` and 0.9
  loses recall. That the datasets show no loss at 0.7 does not mean other
  repositories have the same score spread.
- The offline metrics do not measure agent task success. `early_stop` stays
  off. No timing benchmark was run.
