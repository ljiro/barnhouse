# Similar past commits, Phase 29a (2026-12-04)

Does ranking files changed by past commits whose messages match the task
improve retrieval? Decision: [ADR 0035](../decisions/0035-similar-past-commits.md).
Short answer: yes on the tuning and held-out sets, **not significantly on
the frozen sets** (pooled), significantly better on TypeScript. The
setting `[context] similar_commits` ships **off by default**.

Method: [ADR 0033](../decisions/0033-honest-evaluation.md). Each task is
scored at its parent commit with a fresh index; runs are paired by task
with 95% bootstrap intervals and a sign-flip permutation test. A difference
is better or worse only when p < 0.05 and the interval excludes 0.

These are offline retrieval benchmarks. They do not measure whether agents
finish tasks more often.

## Binaries and data

| Run | Binary | Datasets |
|---|---|---|
| Prototype | offline prototype outside the product code: RRF over Barnhouse's top 10 and the files of the 10 best-matching commits per repository (all workspace repositories), 1-year half-life, equal weights | tuning + held-out (360 tasks) |
| Product, tuning + held-out | `bh-p29` = `a3faa6a` | tuning + held-out, TypeScript, Python, Go (360 tasks) |
| Tuning variants | baseline `bh-base` = `78aa1d5`, setting on; variants built from it | tuning sets only (180 tasks) |
| Frozen, run once | `bh-base` = `78aa1d5` | `fixtures/eval/public-*-frozen.json` (178 tasks; 2 skipped as in Phase 26) |

"Off" and "on" are the same binary with and without `similar_commits =
true` appended to each workspace's config.

## 1. Prototype (360 tasks)

| Metric | Barnhouse | + history (RRF) | Difference |
|---|---|---|---|
| Recall@10 | 0.770 | 0.857 | **+0.087** [+0.056, +0.119], p < 0.001 |
| MRR@10 | 0.586 | 0.678 | **+0.091**, p < 0.001 |

Control, "recently changed files" without message matching: recall@10 no
change, MRR **−0.08 to −0.10**. The gain comes from matching messages. The
prototype gained most on TypeScript.

## 2. Product, tuning + held-out pooled (360 tasks), off → on

| Budget | Metric | Off | On | Difference | Verdict |
|---|---|---|---|---|---|
| 2,000 | Recall@10 | 0.770 | 0.848 | +0.079 [+0.046, +0.112], p < 0.001 (50 up, 18 down) | better |
| 2,000 | MRR | 0.589 | 0.641 | +0.052 [+0.012, +0.091], p = 0.016 | better |
| 2,000 | Tokens | 1,932 | 1,922 | −11 | — |
| 8,000 | Recall@10 | 0.777 | 0.851 | +0.075 [+0.041, +0.109], p < 0.001 | better |
| 8,000 | MRR | 0.595 | 0.647 | +0.053 [+0.013, +0.093], p = 0.011 | better |
| 8,000 | Tokens | 3,942 | 4,284 | **+342** (345 up, 15 down) | more tokens |

The product keeps somewhat less of the prototype's MRR gain (+0.052 vs
+0.091).

## 3. Tuning variants (tuning sets, 180 tasks, setting on, against `78aa1d5`)

| Variant | Budget | Recall@10 | MRR | Decision |
|---|---|---|---|---|
| Symbols inherit their file's history score | 2,000 | no change | **−0.027** (p = 0.037) | rejected |
| | 8,000 | no change | **−0.035** (p = 0.002) | |
| Agreement floor 0.3 (instead of 0.5) | 2,000 | no change | no change | rejected |
| | 8,000 | no change | no change | |

Constants unchanged.

## 4. Frozen sets (178 tasks, run once on `78aa1d5`), off → on

| Set | Budget | Recall@10 off → on | Difference | MRR off → on | Difference | Verdict |
|---|---|---|---|---|---|---|
| Pooled | 2,000 | 0.730 → 0.773 | +0.042 [−0.005, +0.091], p = 0.090 | 0.552 → 0.590 | +0.039 [−0.016, +0.092], p = 0.169 | **no change** |
| Pooled | 8,000 | 0.732 → 0.778 | +0.046 [+0.001, +0.092], p = 0.062 | 0.556 → 0.585 | +0.030, p = 0.285 | **no change** |
| TypeScript | both | | +0.104 [+0.013, +0.197], p = 0.040 | | +0.136, p ≈ 0.01 | better |
| Python | 2,000 | | +0.019 | | +0.014 | no change |
| Go | 2,000 | | +0.003 | | −0.037 | no change |
| Go | 8,000 | | | | −0.046 | no change |

Tokens: −16 per packet at 2,000 (p = 0.012); +336 at 8,000.

The direction is positive pooled, but both intervals include or touch 0
and neither p-value is below 0.05. Go's MRR trends down at both budgets
(not significant).

## Commands

```sh
# Setting appended to each workspace's config.toml for the "on" runs:
printf '[context]\nsimilar_commits = true\n' > on.toml

scripts/eval-at-parent.py --barnhouse bh-base --clones "$BENCH_CACHE" \
  --dataset fixtures/eval/public-ts-frozen.json --budget 2000 8000 \
  --out frozen-off
scripts/eval-at-parent.py --barnhouse bh-base --clones "$BENCH_CACHE" \
  --dataset fixtures/eval/public-ts-frozen.json --budget 2000 8000 \
  --out frozen-on --config-append on.toml
# … the same for the Python and Go sets, then:
scripts/compare-evals.py frozen-off.bh-base.2000.json frozen-on.bh-base.2000.json
```

The tuning and held-out runs use `public-{ts,py,go}.json` and
`public-*-holdout.json` the same way, with `bh-p29`.

## Caveats

- **Task texts are commit subjects**, written in the same style as the
  history they are matched against. This probably flatters the feature.
  Real agent prompts are not measured.
- The frozen sets were run once, on the final build, and are reported as
  they came out.
- Harness runs hit transient Git blob-fetch failures (exit 128) in the
  benchmark clones; they were resumed with `--resume`. All 178 frozen tasks
  completed.
- At 8,000 tokens packets grow by about 340 tokens: history adds files the
  budget had room for. At 2,000 the budget binds and size does not grow.
- Not measured: agent task success, large repositories, the shift of
  non-mandatory memories relative to code (ADR 0035), and the effect of
  shared BM25 statistics across repositories on prompt caching.
