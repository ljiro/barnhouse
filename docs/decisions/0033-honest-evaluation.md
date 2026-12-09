# ADR 0033: Honest evaluation

> **Correction (2026-12-09, [ADR 0043](0043-centred-snippets-and-shown-lines.md)):** the snippet metric here
> counted a symbol's whole line range, not the lines shown. Its rates are
> upper bounds and its differences have not been re-measured.

- Status: accepted
- Date: 2026-12-04

## Context

Retrieval results since Phase 10 scored each task against an index of the
pinned commit, which already contains the task's change, so its new names
could match the task. Held-out sets had been consulted in several phases,
and results with 20–60 tasks were reported without intervals (a ±0.01
change is one or two tasks).

## Decision

1. **Parent commit**: `scripts/eval-at-parent.py` checks out each task's
   repository at the task commit's parent in its own clone, indexes, and
   runs `barnhouse eval` on that task, so Barnhouse and the grep baseline
   see the code before the change. Relevant files the commit added are
   dropped (no system can find them); tasks left with none are skipped.
   Other repositories stay at their pinned commits (distractors, the same
   for every system).
2. **Fresh index per task** by default, because an incrementally updated
   index ranks differently (bug recorded in the roadmap). `--incremental`
   with `--verify-fresh` exists for speed and checks.
3. **Paired statistics**: `scripts/compare-evals.py` pairs runs by task and
   reports means with 95% bootstrap intervals, the paired difference with
   its interval, tasks up and down, and a sign-flip permutation p-value. A
   difference is "better"/"worse" only when p < 0.05 and the interval
   excludes 0; otherwise "no change". Pooling tasks across datasets is
   allowed for power.
4. **Snippet hit**: whether a packet snippet (not a signature line) covers
   a line the commit changed in a relevant file.
5. **Data discipline**: tuning and held-out sets may be used while
   developing; the frozen sets (`fixtures/eval/public-*-frozen.json`, the
   third block of 20 commits per repository) are run once per phase, on
   the final build, and their results reported whatever they show.
6. **Provenance**: every result records the binary's and dataset's SHA-256,
   pinned commits, repositories in the workspace, Git and Python versions,
   and per-task timings; `--resume` refuses rows from another build or
   dataset.

## Consequences

- Phases 22–25 re-measured ([report](../performance/honest-eval-2026-12-04.md)):
  every claimed gain holds in direction, mostly smaller; the MRR dips
  reported for 23b were noise; Phase 22 and 23a cost snippet coverage at
  2,000 tokens, won back by 23b and 23c.
- Leakage did not favour one system throughout: it inflated grep's recall
  on most sets and Barnhouse's MRR on all of them.
- Earlier absolute numbers (pinned commit) remain in their reports but are
  not comparable with parent-commit numbers.
- A full run (6 builds, 540 tasks, two budgets) takes about 45 minutes on
  this machine; checkouts fetch blobs from the public repositories.
- Agent task success and large repositories remain unmeasured.
