# Retrieval experiments, Phase 29 (2026-12-08)

> **Correction (2026-12-09, [ADR 0043](../decisions/0043-centred-snippets-and-shown-lines.md)):** the snippet metric here
> counted a symbol's whole line range, not the lines shown. Its rates are
> upper bounds and its differences have not been re-measured.

Decision: [ADR 0036](../decisions/0036-one-pass-selection-and-retrieval-experiments.md).
One-pass selection raises MRR and is now the default. Per-repository history
statistics made retrieval worse and were removed. Test links, the
generic-query gate and the constant variants showed no gain.

Method: [ADR 0033](../decisions/0033-honest-evaluation.md). Each task at its
parent commit, fresh index; paired 95% bootstrap intervals and sign-flip
test; "better" or "worse" only when p < 0.05 and the interval excludes 0.
Budgets 2,000 / 8,000. These benchmarks do not measure agent task success.

## Binaries

| Name | Commit | Notes |
|---|---|---|
| `bh-main` | `5e0de08` | `main` before Phase 29 |
| `bh-p29` | `f39efb0` after rebase | per-repository history statistics |
| `bh-p29b` | `549b5a9` | BM25 restored; used for the frozen run |
| `bh-final` | `39e15e8` | one-pass on by default |

Commit ids are those of the Phase 29 branch and change if it is rebased.
Tuning = `public-{ts,py,go}.json` (180 tasks), held-out = `*-holdout.json`
(180), frozen = `*-frozen.json` (178; 2 skipped as before).

## History scoring: per-repository statistics (rejected)

`similar_commits` on, `bh-main` to `bh-p29`, tuning + held-out (360):

| Metric | 2,000 | 8,000 |
|---|---|---|
| Recall@10 | −0.026 (p = 0.010), worse | −0.024 (p = 0.033), worse |
| MRR | −0.043 (p = 0.002), worse | −0.037 (p = 0.008), worse |

With BM25 restored, `bh-p29b` gave the same ranking and metrics as
`bh-main` on all 360 tasks at both budgets.

## Features, against the defaults before Phase 29

| Feature | Set | Recall@10 (2k / 8k) | MRR (2k / 8k) |
|---|---|---|---|
| One-pass | tuning | +0.009 / +0.009 (n.s.) | **+0.053 / +0.052** |
| One-pass | held-out | **+0.028** / +0.012 (n.s.) | +0.023 / +0.015 (n.s.) |
| One-pass | pooled 360 | **+0.019** / +0.010 (n.s.) | **+0.038 / +0.034** |
| Test links | pooled 360 | 0.000 / 0.000 | 0.000 / 0.000; +18 tokens at 8k |
| `similar_commits` (unchanged since 29a) | pooled 360 | **+0.076 / +0.072** | **+0.051 / +0.049** |

Gate, against `similar_commits` alone: it changed the metrics of 1 task of
360. The task sets hold almost no generic tasks, so its effect on them is
unmeasured.

## Constant variants (tuning sets only, 180 tasks)

| Constant | Tried (default) | Result |
|---|---|---|
| `HISTORY_WEIGHT` | 0.5 (1.0) | no change; −67 tokens at 8k |
| `GATE_MAX_SHARE` | 0.05, 0.25 (0.1) | no change |
| `LINK_SCORE` | 0.3, 0.8 (0.5) | no change |

`similar_commits` with one-pass against `similar_commits` alone: no change
(+26 tokens at 2k).

## Frozen sets (178 tasks, run once), one-pass

| Set | Metric | 2,000 | 8,000 |
|---|---|---|---|
| Pooled | MRR | 0.550 → 0.621, **+0.071** [+0.038, +0.105], p < 0.001 | 0.553 → 0.624, **+0.071** [+0.039, +0.105], p < 0.001 |
| Pooled | Recall@10 | 0.732 → 0.751, +0.020 (p = 0.065) | 0.734 → 0.753, +0.020 (p = 0.065) |
| Pooled | Snippet hit | +0.011 (n.s.) | 0.000 |
| Pooled | Tokens | +3 (n.s.) | 0 |
| TypeScript | MRR | **+0.119** (p = 0.002) | **+0.120** (p = 0.002) |
| Python | MRR | **+0.065** (p = 0.029) | **+0.063** (p = 0.022) |
| Go | MRR | +0.028 (p = 0.109) | +0.028 (p = 0.109) |

Raw per-task results: `results/2026-12-08-phase29-frozen-*.json`. After the
default changed, `bh-final` matched the evaluated one-pass arm on all 360
tuning and held-out tasks (the frozen sets were not run again).

## Signature lines (a cost)

360 tuning and held-out task texts, repositories at their pinned commits (not
parent commits; a size comparison, not an evaluation). Mean per packet,
two-pass → one-pass:

| Budget | Signature lines | Full items | Distinct files |
|---|---|---|---|
| 300 | 1.46 → 0.71 | 2.52 → 2.69 | 3.12 → 3.03 |
| 1,000 | 4.58 → 3.24 | 10.15 → 9.63 | 10.25 → 9.68 |
| 2,000 | 9.21 → 7.65 | 19.51 → 19.14 | 20.09 → 19.17 |
| 8,000 | 0.42 → 0.27 | 50.73 → 50.83 | 39.84 → 39.81 |

## Memory-versus-code shift

Three approved, non-binding memories per task built from its words
(`--seed-memories 3`), 360 tasks, `similar_commits` off → on:

| Per packet | 2,000 | 8,000 |
|---|---|---|
| Memories | 0.41 → 0.48 (higher) | 2.90 → 2.91 (no change) |
| Memories in the top 10 | 0.04 → 0.09 (higher) | 0.04 → 0.08 (higher) |
| Code items | 29.0 → 30.3 (higher) | 50.9 → 51.4 (higher) |

Memories rank somewhat higher with history on, without displacing code items
by count. Seeded memories are synthetic. Nothing was changed.
