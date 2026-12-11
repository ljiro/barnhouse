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
