# Phase 35 measurements: centred snippets and session repeat share (2026-12-09)

Build: `p35` after `b6aacf2` (release), centred snippets off versus on
(`[context] centred_snippets = true`, one binary, `--config-append`). Tuning
and held-out sets of all six repositories pooled: 360 paired tasks, budgets
2,000 and 8,000, fresh index per task at its parent commit
(`eval-at-parent.py`), compared with `compare-evals.py`. Frozen sets were
not run. Agent task success is not measured.

## Centred snippets: no change

| Budget | Metric | Off | On | Difference (95% interval), p |
|---|---|---|---|---|
| 2,000 | recall@10 | 0.789 | 0.789 | +0.000, no change |
| 2,000 | `snippet_hit` (shown lines) | 0.303 | 0.311 | +0.008 [-0.006, +0.022], p=0.46 |
| 2,000 | `shown_coverage` | 0.188 | 0.193 | +0.006 [-0.005, +0.017], p=0.35 |
| 2,000 | estimated tokens | 1933.9 | 1934.1 | +0.2, p=0.48 |
| 8,000 | recall@10 | 0.787 | 0.787 | +0.000, no change |
| 8,000 | `snippet_hit` | 0.364 | 0.372 | +0.008 [-0.008, +0.025], p=0.51 |
| 8,000 | `shown_coverage` | 0.228 | 0.236 | +0.008 [-0.004, +0.021], p=0.20 |
| 8,000 | estimated tokens | 3942.6 | 3948.4 | +5.8, p=0.37 |

No metric changed significantly overall or in any repository (largest
per-repository token change: ky +69.5 at 8,000, p=0.11; cobra -22.5, p=0.06).
Ranking metrics are identical, as expected. Decision: `centred_snippets`
stays off; no frozen run.

With the corrected metric, only about 30-36% of tasks have a changed line
inside the lines a packet shows, and 19-23% of changed lines are shown
(`shown_coverage`).

## Session benchmark (four related queries per task, synthetic follow-ups)

| Budget | Share of tokens repeating shown code | Session tokens | Session recall |
|---|---|---|---|
| 2,000 | 0.186 | 6,608 | 0.923 |
| 8,000 | 0.223 | 10,584 | 0.954 |

Repeats are about a fifth of a session's tokens in this benchmark. The
follow-up queries are synthetic, and how often an agent would pass the
earlier packet's id is unmeasurable offline, so the saving from 35a is an
upper bound.
