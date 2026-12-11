# Agent-access prior (Phase 37d), 2026-12-11

Opt-in ranking feature `[context.ranking] agent_access` (default 0). See ADR 0056.

## Decision rule (written before any run)

The feature stays opt-in whatever the numbers say. No default changes.

1. **Frozen sets (`public-{ts,py,go}-frozen.json`), run once on the final build,
   budgets 2,000 and 8,000, `agent_access = 0.2` against 0.** The evaluation
   workspaces are fresh and hold no activity, so the prior is 0 for every file.
   Expected result: identical per-task results and identical tokens. Any
   difference is a bug, not a finding. This run checks "no regression"; it
   cannot show a benefit and no benefit is claimed from it.
2. **Replay (`scripts/access-prior-replay.py`) over a workspace with real
   activity logs.** Needs at least 30 packets that name a file the session then
   read or edited, from at least 5 sessions. Below that, report "too little
   activity" and stop. At or above it, report recall@10 and MRR (paired,
   sign-flip permutation, "better"/"worse" only if p < 0.05 and the interval
   excludes 0, otherwise "no change") next to the packet token counts (which
   the replay cannot change).
3. **Session primer (37f).** Starts only if the replay shows "better" on at
   least one metric and "worse" on neither. Otherwise 37f should not start.

## Results

Binary: release build of the branch (`phase-37d-agent-access`), one binary,
`eval-at-parent.py` (each task at its parent commit), config-append
`[context] similar_commits = false` with and without
`[context.ranking] agent_access = 0.2`; `compare-evals.py` per language and budget.

| Frozen set | Tasks | Budget | recall@10 | MRR | tokens (mean) | tasks changed |
|---|---|---|---|---|---|---|
| ts | 60 | 2,000 | 0.739 → 0.739 | 0.647 → 0.647 | 1,956 → 1,956 | 0 |
| ts | 60 | 8,000 | 0.739 → 0.739 | 0.649 → 0.649 | 3,520 → 3,520 | 0 |
| py | 59 | 2,000 | 0.684 → 0.684 | 0.545 → 0.545 | 1,952 → 1,952 | 0 |
| py | 59 | 8,000 | 0.689 → 0.689 | 0.552 → 0.552 | 5,018 → 5,018 | 0 |
| go | 59 | 2,000 | 0.832 → 0.832 | 0.669 → 0.669 | 1,933 → 1,933 | 0 |
| go | 59 | 8,000 | 0.832 → 0.832 | 0.670 → 0.670 | 3,584 → 3,584 | 0 |

All differences +0.000 [+0.000, +0.000], 0 up, 0 down, p = 1.000: "no change",
as the rule predicted. This is a no-regression check only.

## Not measured

- Any benefit: the evaluation workspaces have no activity.
- The replay on real logs: no workspace with activity exists on this machine;
  the script's mechanics were checked on synthetic rows (not evidence).
- Latency (no timing benchmarks were run); live selection under a budget; agent task success.

## Verdict

Ship opt-in, not merged. No signal: 37f (session primer) should not start.
