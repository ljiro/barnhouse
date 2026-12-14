# Retrieval quality, Phase 11 (2026-12-01)

Before and after [Phase 11](../architecture/ROADMAP_HISTORY.md#phase-11--retrieval-quality-done),
measured with `scripts/benchmark.sh` on the same machine (Apple M5, 24 GB),
workspace (hono `717dc17c`, zod `d40c3299`, ky `3541888`) and settings as the
[baseline](baseline-2026-12-01.md). Raw results: `results/2026-12-01-phase11-*`.

| Build | |
|---|---|
| Before | `main` at `1f6c892` (identical retrieval to the baseline) |
| After | Phase 11: content-terms index, BM25 content search, repository affinity, test down-weighting |

## Datasets

- **Tuning set** — [`public-ts.json`](../../fixtures/eval/public-ts.json): the
  60 baseline tasks, whose failures were analysed to design the changes.
- **Held-out set** — [`public-ts-holdout.json`](../../fixtures/eval/public-ts-holdout.json):
  60 different tasks from the next-older qualifying commits (no overlap),
  created before the first "after" run and not looked at during development.

No weights were tuned against either set: the reported "after" numbers are
the first configuration that was run.

## Results (8,000-token budget)

| Dataset | System | MRR | Recall@10 | Precision@5 | Tasks with a right file in the top 10 | Est. tokens | Latency (ms) |
|---|---|---|---|---|---|---|---|
| Tuning | Before | 0.225 | 0.492 | 0.073 | 36 / 60 | 4,556 | 57 |
| Tuning | **After** | **0.385** | **0.703** | **0.150** | **47 / 60** | 4,922 | 61 |
| Tuning | grep baseline | 0.302 | 0.633 | 0.130 | 44 / 60 | 109,102 | 80 |
| Held-out | Before | 0.226 | 0.440 | 0.080 | 35 / 60 | 4,635 | 56 |
| Held-out | **After** | **0.401** | **0.660** | **0.163** | 45 / 60 | 4,894 | 60 |
| Held-out | grep baseline | 0.369 | 0.632 | 0.150 | **46 / 60** | — | — |

At a 2,000-token budget (held-out): MRR 0.218 → 0.376, recall@10 0.440 →
0.599 — still **below** the grep baseline's 0.632 recall at that budget.

Per repository, tasks with a right file in the top 10 (after vs grep):
tuning — hono 14 vs 9, zod 14 vs 16, ky 19 vs 19; held-out — hono 14 vs 14,
zod 16 vs 17, ky 15 vs 15.

## Costs

| | Before | After |
|---|---|---|
| Full index, 1,429 files | 0.61 s | 0.72 s |
| Re-index after a one-file edit | 0.070 s | 0.072 s |
| Database | 9.4 MB | 11.0 MB |
| Compile latency per task | 56–57 ms | 60–61 ms |

## Reading the results

- On held-out tasks Barnhouse now ranks the first right file higher than
  grep (MRR 0.40 vs 0.37) and finds more of the right files in its top ten
  (recall 0.66 vs 0.63) while handing over packets of about 4,900 estimated
  tokens. On "at least one right file in the top ten" it is level with grep
  (45 vs 46), and still slightly behind on zod.
- Small budgets still lose recall: a 2,000-token packet has room for fewer
  items than grep's top ten.
- Labels are files changed by real commits, evaluated after the change (see
  the baseline caveat); 60 tasks per set from three TypeScript repositories
  is a small sample. Individual contributions of the four changes were not
  measured separately.
