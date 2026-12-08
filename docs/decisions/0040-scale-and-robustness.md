# ADR 0040: Scale and robustness

- Status: accepted (after-edit target not met)
- Date: 2026-12-08
- Phase: 28

## Context

The Phase 28a baseline ([report](../performance/scale-2026-12-07.md)) showed
nearly every operation growing linearly with the number of files. A one-file
edit cost 2.9 s in the after-edit hook at 100,000 files, and 5.9 s at
200,000. Three things scaled with the repository rather than with the
change: refreshing an edit, which rewrote every file's entry; checking
freshness before a query, which compared every file with the working tree;
and dependents, which loaded the whole call graph. Windows hooks and CI were
also unreliable, and the database grew without bound.

## Decisions

1. **28a: benchmark.** `scripts/scale-benchmark.py` generates TypeScript
   trees of 10k–200k files and times indexing, search, context, both hooks
   and database size, giving p50/p95 over 30 samples.
2. **28b: Windows.** Edited paths are reported with forward slashes;
   absolute paths in subdirectories are accepted; files are checked out with
   LF on every platform; tests that cannot hold on Windows are skipped there
   with a reason.
3. **28c: refresh proportional to the change.** A refresh copies unchanged
   files inside SQLite and reads only the refreshed paths. Counts, search
   rows and pruning are updated from the differences. Migration 0016 indexes
   the foreign keys followed when pruning.
4. **28d: check only what Git cannot vouch for.** Before a query, only
   these files are compared with the working tree:
   - files Git reports, or hides with assume-unchanged or skip-worktree;
   - files indexed while Git could not vouch for them (migration 0017,
     `snapshot_files.unverified`).

   Guard: if any attributes file (committed, repository-private, user or
   system) uses `filter` (including LFS), `ident` or
   `working-tree-encoding`, every file is checked. These can hide a content
   change from `git status`. Line-ending conversion does not count, because
   it hides only carriage returns. The per-query check also stops at its
   time budget or on cancellation.
5. **28e: retention.** Agent sessions idle for 24 hours are marked ended.
   Optional `[retention]` settings for `db maintain` are off by default.
   Opening a current database no longer takes the write lock.
6. **28f: dependents read only what surrounds their targets.**
   - One-step impact reads the calls, symbols and imports around its
     targets.
   - Route clients are found without building the workspace map.
   - The unused Git freshness label is skipped.

   Narrow and full lookups are checked for equality in tests. Python or Go
   targets, and names called from more than 2,000 files, still read
   everything.
7. **Not merged:** a custom SQLite busy handler (`p28-lock`). It raised
   the median write wait from 0.5 ms to about 20 ms, and nothing needs it
   now. It stays parked in case "database is locked" returns.

## Results

[Report](../performance/scale-2026-12-08.md). At 100,000 files, baseline →
now (p50 / p95, ms):

| Operation | Baseline | Now |
|---|---|---|
| After-edit hook | 2872/2893 | 683/728 (paired 28f runs: ~655/670) |
| Search, clean | 407/416 | 265/267 |
| Search, dirty | 1186/1320 | 795/1192 (p95 noisy) |
| Context, dirty | 2741/3113 | 2216/2615 |

Costs:
- No-op index takes 15–28% longer.
- The database is 7–9% larger.
- Cold index takes 5–10% longer.

Co-change recall did not change.

The after-edit target (p95 under 500 ms at 100k) was **not met**. A profile
attributes the remainder to:
- refresh writes, ~255 ms (including ~80 ms of WAL checkpoints);
- a second `git status` for the pre-query sync, ~100 ms;
- the tree walk, ~40 ms.

Windows CI is not yet green (two path tests in `barnhouse-repositories`).
These are offline measurements on one synthetic tree and one machine. No
effect on agent task success was measured.

## Not done

- After-edit under 500 ms at 100k (roadmap 34a).
- Parallel file checks for dirty queries (34d).
- A real 100k-file public repository.
- 200k files after the changes.
- An index on call names (the lookup still scans stored calls when it
  reads everything).
- Why the after-edit hook gives no output in 5–9 of 30 samples.
