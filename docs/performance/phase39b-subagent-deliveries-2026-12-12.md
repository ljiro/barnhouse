# Phase 39b: deliveries per agent (2026-12-12)

[ADR 0060](../decisions/0060-subagent-aware-deliveries.md), migration 0020. `scripts/scale-benchmark.py --sizes 10000,100000 --samples 90`, Apple silicon with 10 CPUs, macOS, release builds, run under `caffeinate -is` with nothing else running, in the order after, after, before. "Before" is `main` at `e06b662` (also measured twice in the [39a report](phase39a-hook-profile-2026-12-12.md): that makes three before runs); "after" is `53390f5`. Raw results: `results/2026-12-12-phase39b-{after-run1,after-run2,before-run3}.json` and the 39a before runs. Not agent task-success measurements.

## Hook and query cost: no change

| metric | before (3 runs) | after (2 runs) |
|---|---|---|
| 10,000 files: after-edit hook p50 (ms) | 62.0, 60.4, 62.8 | 63.2, 63.1 |
| 10,000 files: before-edit hook p50 (ms) | 6.0, 5.5, 6.0 | 6.0, 6.0 |
| 100,000 files: after-edit hook p50 (ms) | 258.4, 262.5, 260.6 | 263.4, 261.8 |
| 100,000 files: after-edit hook p95 (ms) | 269.7, 280.6, 264.0 | 275.7, 278.8 |
| 100,000 files: before-edit hook p50 (ms) | 6.1, 6.4, 6.3 | 6.3, 6.3 |
| 100,000 files: first `search` after a commit (ms) | 969, 999, 1004 | 996, 1001 |
| 100,000 files: cold index (s) / no-op index (s) | 19.3–20.8 / 1.07–1.13 | 19.7–19.9 / 1.10 |
| database size at 100,000 files (bytes) | 593.8–593.9 M | 593.5–593.8 M |
| peak RSS, before-edit hook (MB) | 12.1–12.2 | 12.1–12.3 |

Every after value lies inside the spread of the before runs, except that the 10,000-file after-edit hook is about 1 ms (about 1.5%) above the highest before run (63.2 and 63.1 against 62.8 and 62.0); with two runs per side that cannot be told from noise or excluded. The hook adds one column to a primary key it already reads and writes, and reads one more optional JSON field. Hook stderr was empty in every run.

## Migration 0020 on a 100,000-file database (v19, 553 MB copy)

With Git's caches warm (`barnhouse repo list`): the 0.1.0-schema-compatible v19 binary takes 1.77 s; the first open with the new binary, which takes the pre-migration backup and migrates, takes 4.87 s (about 3.1 s extra, the same as ADR 0058 measured for the backup); later opens take 1.78 s. The backup file is `pre-migration-v19-to-v20-<UTC>.db`. The migration itself is a rebuild of `context_deliveries`, which holds one row per item given to a session (empty in this workspace); it is not measurable next to the backup.

## What a subagent costs

By design a subagent's session now receives context its parent already got. Per subagent the existing caps apply unchanged: before-edit context at most 2,500 characters per edited file, after-edit dependents at most 3,000 characters per file, and at most 12 full dependents lists (then one-line counts), so the dependents text is bounded by about 36,000 characters (about 10,300 tokens at 3.5 characters per token, ADR 0024) per subagent, plus memories. This is a bound, not a measurement of any session: no real Claude Code session with subagents was run.

## Tests

`a_subagent_is_given_what_its_parent_already_got` (application), `deliveries_are_per_agent_of_a_session` and the v19 → v20 migration test (database), `subagent_hooks_carry_their_agent_id` (translation), and `a_subagent_is_given_the_context_its_parent_got` (the real hook process, before-edit and after-edit). Full gate: 702 tests, 0 failed; concurrency test 30 of 30.

## Not measured

A live Claude Code session with subagents (that `agent_id` arrives as the docs describe was read, not observed here); token use of real subagent sessions; Windows and Linux; activity rows do not yet record the agent (the timeline shows deliveries as before).
