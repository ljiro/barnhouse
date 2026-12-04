# Honest evaluation, Phase 26 (2026-12-04)

Every retrieval number before this report was measured with each task at the
pinned commit, which already contains the task's change: the change's own
new names could match the task. Here every task is scored at its **parent
commit**, indexed **from scratch** (an incrementally updated index ranks
differently; see the bug below), and every comparison is **paired** with a
95% bootstrap interval and a sign-flip permutation test. A difference is
reported as better or worse only when p < 0.05 and the interval excludes 0.
Method: [ADR 0033](../decisions/0033-honest-evaluation.md). Tools:
`scripts/eval-at-parent.py`, `scripts/compare-evals.py`. Raw per-task
results: [`results/2026-12-04-phase26.json`](results/2026-12-04-phase26.json).

Binaries: before Phase 22 (`d906282`), after 22 (`aaaca2e`), 23a
(`8dd0729`), 23b (`d63ff7f`), 23c (`afb575e`), and the current ranking
(25c, `00b3e30`; Phases 24–25 changed no ranking). Datasets: the tuning
and held-out sets (TypeScript, Python, Go; 360 tasks) and the new **frozen**
sets (180 tasks, run once). Relevant files a commit added cannot exist at
its parent and are dropped (two frozen tasks lost all their files and were
skipped). `estimated_tokens` is not comparable across Phase 22, which
changed the estimator.

## Does each change hold up? (tuning + held-out pooled, 360 tasks)

| Change | Budget | Recall@10 | MRR | P@5 | Snippet covers changed lines |
|---|---|---|---|---|---|
| 22 Honest accounting | 2,000 | no change | no change | no change | **worse −0.031** (12 down, 1 up) |
| | 8,000 | no change | no change | no change | no change |
| 23a Signature lines | 2,000 | **+0.059** (36 up, 3 down) | **+0.014** | **+0.009** | **worse −0.031** (12 down, 1 up) |
| | 8,000 | no change | no change | no change | no change |
| 23b Grouped rendering | 2,000 | no change | no change | no change | **+0.042** (15 up, 0 down) |
| | 8,000 | no change | no change | no change | no change; estimated tokens **−1,254** per packet |
| 23c Shortened symbols | 2,000 | no change | no change | no change | **+0.019** (7 up, 0 down) |
| | 8,000 | no change | no change | no change | no change |
| 25c Covering symbol keeps the file's rank | 2,000 | **+0.016** | **+0.133** | **+0.009** | no change |
| | 8,000 | **+0.030** | **+0.141** | **+0.012** | no change |
| **All (before 22 → now)** | 2,000 | **+0.081** | **+0.145** | **+0.021** | no change |
| | 8,000 | **+0.030** | **+0.141** | **+0.012** | no change |

Every earlier claim holds in direction; effects are smaller than reported
where they were measured at the pinned commit. Two costs the old metrics
could not see: Phase 22 and 23a each cost snippet coverage at 2,000 tokens
(packets hold less full code), which 23b and 23c won back. 23c's benefit,
reported as unmeasurable, shows here.

## Barnhouse against grep, current build

| Dataset | Budget | Recall@10 Barnhouse / grep | MRR Barnhouse / grep | Snippet hit | Before (pinned commit) |
|---|---|---|---|---|---|
| TypeScript tuning | 2,000 | 0.715 / 0.464 | 0.572 / 0.298 | 0.233 | 0.753 / 0.633 |
| TypeScript held-out | 2,000 | 0.631 / 0.581 | 0.503 / 0.338 | 0.300 | 0.733 / 0.632 |
| TypeScript frozen | 2,000 | 0.689 / 0.497 | 0.524 / 0.288 | 0.317 | — |
| Python tuning | 2,000 | 0.778 / 0.553 | 0.572 / 0.335 | 0.450 | 0.779 / 0.619 |
| Python held-out | 2,000 | 0.767 / 0.621 | 0.506 / 0.304 | 0.367 | 0.767 / 0.696 |
| Python frozen | 2,000 | 0.684 / 0.547 | 0.466 / 0.266 | 0.305 | — |
| Go tuning | 2,000 | 0.889 / 0.706 | 0.695 / 0.409 | 0.567 | 0.911 / 0.833 |
| Go held-out | 2,000 | 0.847 / 0.803 | 0.694 / 0.385 | 0.367 | 0.908 / 0.803 |
| Go frozen | 2,000 | 0.815 / 0.709 | 0.641 / 0.342 | 0.441 | — |

At 8,000 tokens recall is equal or slightly higher (TypeScript held-out
0.681) and snippet hit higher (e.g. TypeScript frozen 0.350, Go frozen
0.508).

**Frozen sets, pooled (178 tasks), Barnhouse − grep:** recall@10 +0.145
[+0.079, +0.209] at 2,000 and +0.150 at 8,000; MRR +0.245 [+0.183, +0.305]
and +0.254; P@5 +0.052 and +0.058; all p < 0.001. Before Phase 22 → now on
the frozen sets: MRR better in every language and budget (+0.11 to
+0.14); recall better for Python at 2,000 (+0.144); otherwise no change.

Leakage inflated both systems, grep more than Barnhouse: grep's recall on
the TypeScript tuning set falls from 0.633 to 0.464 at the parent commit.
Barnhouse's lead over grep is larger than previously reported.

## Bug found: incremental and fresh indexes rank differently

Full-text BM25 statistics count every stored file version, including the
previous snapshot's, and the content search takes 5,000 matches before
filtering to the current snapshot (`search_store.rs:300`). After an
incremental refresh, 3 of 6 sampled tasks scored differently from a fresh
index. Users' rankings depend on indexing history. The fix needs a
migration and is recorded in the roadmap; evaluation indexes every task
from scratch until then.

## Not measured

Agent task success (Phase 27, skipped), repositories larger than the
benchmark corpora (the largest, TypeScript, has about 1,400 files; Phase 28,
skipped), and Claude's own token counts.
