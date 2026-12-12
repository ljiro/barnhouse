# Phase 39a: where the after-edit hook spends its time (2026-12-12)

`scripts/scale-benchmark.py --sizes 10000,100000 --samples 90`, Apple silicon with 10 CPUs, macOS, release builds, run under `caffeinate -is` with nothing else running. Baseline: `main` at `e06b662`, built from a scratch worktree, run twice with the profiling build in between (order before, profile, before). Raw results: `results/2026-12-12-phase39a-*.json`; the `head` field names the checkout the script ran from. Not agent task-success measurements.

The script gained five measurements in this phase: the first after-edit hook on a freshly indexed workspace, a `PostToolUse` `Read` hook (recorded only, so start-up plus one small write), the first and second `search` after a real commit (5 rounds), peak resident memory per command (`/usr/bin/time -l`, macOS), and `--profile`, which reads per-step times from a build with the profiling patch. The cold index now runs under `time -l`, which adds a few milliseconds to a run of seconds; earlier reports' cold-index numbers are therefore not exactly comparable. Peak memory is one run per command.

## Baseline (main `e06b662`)

### 10,000 files

| metric | run 1 | run 2 | profiling build |
|---|---|---|---|
| Cold index (s) | 1.21 | 1.18 | 1.15 |
| No-op index (s) | 0.136 | 0.135 | 0.134 |
| Database (MB) | 59 | 59 | 59 |
| search p50, clean (ms) | 41.3 | 39.4 | 42.0 |
| context compile p50, clean (ms) | 72.7 | 71.2 | 72.5 |
| search p50, dirty (ms) | 67.4 | 59.7 | 60.3 |
| context compile p50, dirty (ms) | 100.7 | 94.7 | 97.9 |
| Before-edit hook p50 (ms) | 6.0 | 5.5 | 5.7 |
| After-edit hook p50 (ms) | 62.0 | 60.4 | 61.3 |
| After-edit hook p95 (ms) | 70.8 | 61.7 | 67.3 |
| First after-edit hook, fresh index (ms) | 71.3 | 60.6 | 60.5 |
| Read hook (recorded only) p50 (ms) | 5.8 | 5.6 | 5.7 |
| First `search` after a commit, p50 (ms) | 125.7 | 125.5 | 124.2 |
| Second `search`, p50 (ms) | 33.9 | 33.7 | 33.4 |
| Peak RSS: cold index (MB) | 27 | 27 | 27 |
| Peak RSS: no-op index (MB) | 24 | 24 | 24 |
| Peak RSS: search (MB) | 14 | 14 | 14 |
| Peak RSS: context compile (MB) | 21 | 21 | 21 |
| Peak RSS: before-edit hook (MB) | 12 | 12 | 12 |
| Peak RSS: Read hook (MB) | 14 | 13 | 14 |
| Peak RSS: `--version` (MB) | 8 | 8 | 8 |

### 100,000 files

| metric | run 1 | run 2 | profiling build |
|---|---|---|---|
| Cold index (s) | 19.3 | 20.81 | 20.59 |
| No-op index (s) | 1.074 | 1.127 | 1.085 |
| Database (MB) | 594 | 594 | 594 |
| search p50, clean (ms) | 151.9 | 157.2 | 151.7 |
| context compile p50, clean (ms) | 385.8 | 394.9 | 385.0 |
| search p50, dirty (ms) | 221.7 | 232.0 | 222.6 |
| context compile p50, dirty (ms) | 473.7 | 483.6 | 466.2 |
| Before-edit hook p50 (ms) | 6.1 | 6.4 | 6.0 |
| After-edit hook p50 (ms) | 258.4 | 262.5 | 257.9 |
| After-edit hook p95 (ms) | 269.7 | 280.6 | 263.4 |
| First after-edit hook, fresh index (ms) | 268.6 | 260.6 | 258.8 |
| Read hook (recorded only) p50 (ms) | 5.7 | 6.9 | 5.7 |
| First `search` after a commit, p50 (ms) | 969.3 | 998.7 | 973.9 |
| Second `search`, p50 (ms) | 145.5 | 147.5 | 144.9 |
| Peak RSS: cold index (MB) | 39 | 39 | 39 |
| Peak RSS: no-op index (MB) | 87 | 89 | 84 |
| Peak RSS: search (MB) | 31 | 31 | 31 |
| Peak RSS: context compile (MB) | 31 | 31 | 31 |
| Peak RSS: before-edit hook (MB) | 12 | 12 | 12 |
| Peak RSS: Read hook (MB) | 13 | 14 | 14 |
| Peak RSS: `--version` (MB) | 8 | 8 | 8 |

The profiling build's after-edit, hook, search and memory numbers lie inside the spread between the two plain runs, so the instrumentation does not visibly distort what it measures. (Cold index differs by up to 8% between the two plain runs themselves, 19.3 s and 20.8 s.) Hook stderr stayed empty in all runs.

## After-edit hook profile (p50 of 90 hooks, profiling build)

Each row is the p50 over hooks of that step's summed time; "calls" is the mean count per hook. Rows nest; a parent includes its children. Steps under 0.5 ms are omitted. Process start-up is the wall time minus `hook.total`: about 4 ms at both sizes.

### 10,000 files: after-edit hook, p50 61.3 ms

| step | p50 ms | calls |
|---|---|---|
| · db.open ExistingOnly | 2.03 | 3.82 |
| · · db.tx.commit | 1.1 | 5.82 |
| · db.tx.hold agent_store.rs:583:23 | 0.5 | 1.82 |
| hook.ingest | 2.0 | 1 |
| · · · · git rev-parse --is-bare-repository --show-toplevel | 3.24 | 1 |
| · · · · git status --porcelain=v2 --branch | 14.78 | 1 |
| · · · · git symbolic-ref -q --short | 3.3 | 1 |
| · · · · git config --local --get-regexp | 3.17 | 1 |
| · · · drain.refresh_entry | 24.76 | 1 |
| · · · · paths.discover | 5.69 | 1 |
| · · · · · db.tx.hold index_store.rs:1099:23 | 1.35 | 1 |
| · · · · paths.store_refresh | 1.39 | 1 |
| · · · drain.refresh_paths | 7.32 | 1 |
| · · refresh.drain | 32.34 | 1 |
| · refresh.total | 35.13 | 1 |
| hook.refresh_edited | 35.17 | 1 |
| · · · db.open ReadOnly | 0.88 | 2 |
| · · · · git ls-files -z -- | 3.89 | 1 |
| · · · · git var -l | 4.29 | 1 |
| · · · · git ls-files -v -z | 3.94 | 1 |
| · · · compute.dependents_of | 18.31 | 1 |
| · · deliver.compute | 19.16 | 1 |
| · · deliver.write | 1.07 | 0.82 |
| · deliver.total | 20.32 | 1 |
| hook.deliver | 20.33 | 1 |
| hook.total (after startup) | 57.5 | 1 |

### 100,000 files: after-edit hook, p50 257.9 ms

| step | p50 ms | calls |
|---|---|---|
| · db.open ExistingOnly | 2.03 | 3.83 |
| · · db.tx.commit | 1.31 | 5.83 |
| · db.tx.hold agent_store.rs:583:23 | 0.51 | 1.83 |
| hook.ingest | 1.99 | 1 |
| · · · · git rev-parse --is-bare-repository --show-toplevel | 3.25 | 1 |
| · · · · git status --porcelain=v2 --branch | 108.74 | 1 |
| · · · · git symbolic-ref -q --short | 3.66 | 1 |
| · · · · git config --local --get-regexp | 3.21 | 1 |
| · · · drain.refresh_entry | 119.28 | 1 |
| · · · · paths.discover | 53.92 | 1 |
| · · · · · db.tx.hold index_store.rs:1099:23 | 1.44 | 1 |
| · · · · paths.store_refresh | 1.47 | 1 |
| · · · drain.refresh_paths | 55.81 | 1 |
| · · refresh.drain | 175.34 | 1 |
| · refresh.total | 178.92 | 1 |
| hook.refresh_edited | 178.95 | 1 |
| · · · db.open ReadOnly | 0.92 | 2 |
| · · · · git ls-files -z -- | 9.59 | 1 |
| · · · · git var -l | 4.45 | 1 |
| · · · · git ls-files -v -z | 11.49 | 1 |
| · · · compute.dependents_of | 70.97 | 1 |
| · · deliver.compute | 71.87 | 1 |
| · · deliver.write | 1.12 | 0.83 |
| · deliver.total | 72.91 | 1 |
| hook.deliver | 72.93 | 1 |
| hook.total (after startup) | 253.89 | 1 |

### Finer split at 100,000 files (profiling build with more spans, 60 hooks)

| step | p50 ms |
|---|---|
| git status --porcelain=v2 --branch | 112.53 |
| drain.refresh_entry | 123.68 |
| paths.discover | 55.59 |
| sync.hidden | 28.07 |
| sync.versions | 2.8 |
| sync_within | 31.8 |
| with_backends.assemble | 0.54 |
| impact.query | 41.03 |
| compute.dependents_of | 73.67 |
| deliver.write | 1.1 |

`paths.discover` makes 1102 directory-entry checks for one path (30 hooks) and spends 55.39 ms in the walk; building the walker takes 0.19 ms. (The `discover.filter_calls` row in the raw JSON is a count, not milliseconds.)

## What the profile says

At 100,000 files the after-edit hook is about 258 ms. Roughly:

| part | ms | share |
|---|---|---|
| `git status` in the refresh (38c-1's number) | 109 | 42% |
| `paths.discover`: a restricted walk of one path | 54–56 | 21% |
| Graph query (`impact.query`) | 41 | 16% |
| Git calls in the pre-query sync (`ls-files`, `var -l`, `ls-files -v`) | 28 | 11% |
| three small Git calls in the refresh (3–4 ms each) | 10 | 4% |
| every database open, transaction and commit | ~10 | 4% |
| process start-up | 4 | 2% |

(Parts overlap by a few milliseconds of glue and do not add to exactly 258.)

- **Git is about 55% of the hook** (~147 ms of ~258) across 7 Git processes. The database work is about 10 ms at 100,000 files and a few milliseconds at 10,000 (opens, transactions and commits summed from the profile), small next to this.
- **`paths.discover` was not in any earlier estimate.** A walk restricted to one file still takes 5.7 ms at 10,000 files and 55 ms at 100,000, because the walker reads and ignore-matches every sibling of each ancestor directory (1,102 entry checks). This tree puts 1,000 directories under one `src/`, which is a harsh shape; real repositories with wide directories will see less, and narrow ones almost nothing. Not measured on a real repository.
- **The pre-query sync repeats Git work the refresh already did** (28 ms of Git at 100,000; 12 ms at 10,000). 39e's cache of the hidden-change flags targets exactly these three calls.
- **The graph query is 41 ms at 100,000** (and ~6 ms at 10,000): not a target of any 39 task.
- **The first hook is not slower than the rest** (259 vs 258 ms at 100,000), so the "first hook after a commit" cost shows up in `search`, not in hooks.
- **The first `search` after a commit costs 974 ms at 100,000 files and 124 ms at 10,000; the second costs 145 and 33 ms.** That is a full re-walk of the tree (the extra ~830 ms is of the same order as a no-op index, 1.1 s; the profile does not break it down further). This is what 39f targets and is now measured.
- **Start-up is small.** A recorded-only `Read` hook takes 5.7 ms at both sizes (4 ms process start-up, ~2 ms for the session write), and before-edit takes 6 ms. A `--version` run peaks at 8 MB.
- **Memory:** a no-op index peaks at 87 MB at 100,000 files (24 MB at 10,000); a cold index only 39 MB; `search` and `context compile` 31 MB; hooks 12–14 MB. The no-op index peaks higher than the cold one; the cause was not investigated. A page-cache setting (39g) could add to memory, so it must report RSS next to time.

## Consequences for the Phase 39 tasks

- 39c (one `git status` per `index`; bounded wait) is unchanged. The hook already runs `git status` once per process (109 ms of the hook), so nothing in the hook is removed by it.
- 39d is bounded by the measured database total: about 10 ms of 258 at 100,000 files, so at most a few milliseconds can be saved per hook; the profile does not split it between avoidable and necessary work.
- 39e now has a measured target: 28 ms per hook at 100,000 files (11%), 12 ms at 10,000 (20%). It must keep the freshness rule of ADR 0041.
- 39f is justified by a measured number (974 ms vs 145 ms for the first search after a commit).
- A new candidate, **39l — restricted discovery without sibling scans** (54 ms at 100,000 on this tree, 5.7 ms at 10,000), needs a real-repository measurement before it is adopted: run the profile on a wide and a narrow real repository first.
- The biggest single item, `git status` at 109 ms, has no task: it is Git's own working-tree scan. Only Git-side settings (untracked cache, fsmonitor) change it, and Barnhouse passes `core.fsmonitor=false` and makes no writes to the user's repository.

## Not measured

- Real repositories (only synthetic trees with 1,000 directories under `src/`).
- Agent task success.
- Windows and Linux (`time -l` is macOS/BSD; the script omits peak memory elsewhere).
- Peak memory is one run per command, not a distribution.
- The profile spans cover the after-edit path only through `--profile`; the profiling patch (`results/2026-12-12-phase39a-profiling.patch`) is not meant to be merged.

