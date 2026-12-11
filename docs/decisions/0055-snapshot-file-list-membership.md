# ADR 0055: Snapshot file-list membership — a refresh changes the list in place

- Status: implemented (default); migration 0018
- Date: 2026-12-11
- Phase: 38 (38c-2)

## Context

The profile of the after-edit hook at 100,000 files (38c-1, p50 of 90 hooks,
561 ms) put 19.5% in copying every unchanged `snapshot_files` row into the new
snapshot, 15.3% in deleting the released snapshot's rows and scanning for
orphans, and 13.5% in the WAL checkpoint those two cause (~16,200 frames).
Fsync and transaction merging were not the lever (ADR 0053; `synchronous =
NORMAL` changed nothing). The refresh had to cost in proportion to the
change.

## Decision

1. **A snapshot has a membership: the file list it reads.** A full run owns
   its list (`membership_id` = its own id). A targeted refresh does not copy
   it: it changes the current list in place, in one write transaction, and
   records what it added and removed in `snapshot_changes` (the journal). The
   new snapshot's `membership_id` and `refreshed_from` point at the list and
   the base.
2. **Readers follow the list.** `repositories.current_membership_id` points at
   the current list, so search reads do not fan out over snapshots.
3. **One previous state.** The state before the last refresh is rebuilt from
   the journal (`previous_snapshot`, `snapshot_versions`, `changes`); the
   state two refreshes back is gone, as before. History pruning keeps the
   snapshot that owns a live list.
4. **Targeted refresh skips the full-text scan** when the repository is not
   searchable and has no `search_current` rows (an indexed `EXISTS`).
5. **A path given twice is refreshed once** (the journal's primary key would
   reject the second record).
6. **Migration 0018** is additive: existing snapshots own their lists; the
   backfill touches only `index_snapshots` and `repositories`. No
   `snapshot_files` row is rewritten and nothing is re-indexed.

## Measurements

Release builds of `main` at `ccd4125` ("before") and of the branch ("after"),
`scripts/scale-benchmark.py --sizes 10000,100000`, one machine, order before,
after, after, before; results in `docs/performance/results/`
(`2026-12-11-phase38c2-*`). Details: [scale-2026-12-11.md](../performance/scale-2026-12-11.md).
p50 in ms, mean of two runs per arm:

| Metric | 10,000 before | 10,000 after | 100,000 before | 100,000 after |
|---|---|---|---|---|
| After-edit hook | 89.4 | 60.3 (0.67×) | 554.3 | 259.8 (0.47×) |
| After-edit hook, p95 | 101.3 | 67.3 | 566.3 | 272.6 |
| Before-edit hook | 6.5 | 5.65 | 13.05 | 5.95 |
| Search, uncommitted changes | 86.1 | 62.0 (0.72×) | 509.5 | 225.8 (0.44×) |
| Context compile, uncommitted changes | 118.6 | 94.9 (0.80×) | 745.6 | 465.7 (0.62×) |
| Search, clean | 39.3 | 40.7 | 153.6 | 153.0 |
| Context compile, clean | 71.4 | 73.8 | 387.3 | 385.5 |
| Cold index (s) | 1.16 | 1.16 | 19.2 | 19.25 |
| No-op index (s) | 0.136 | 0.140 | 1.10 | 1.10 |
| Database (MB) | 58.7 | 58.75 | 593.7 | 593.7 |

WAL size 0 and hook stderr 0 in all runs. Fresh and incremental indexes give
identical results on every metric (recall@10, MRR, precision@5, snippet hit,
shown coverage, tokens; p = 1.0) for the public ts, py and go sets at an 8,000
budget. Not agent task-success measurements.

Tests: 689 pass in the workspace; the concurrency test passed 10 of 10 on the
merged result (30 of 30 on the branch). A test on a database upgraded from the
schema 17 fixture runs a targeted refresh and checks that file list,
full-text rows and previous state equal a fresh index of the same states.

## Caveats

- **Migration cost.** On a 100,000-file database (571 MB) the first open takes
  about 3.0 s more (4.7–4.8 s against 1.75 s, warm caches) and writes the
  automatic pre-migration backup (the size of the database).
- **First open of a freshly copied database was slow and is not investigated**
  (8–11 s cold; one `index` run took 86 s once). Probably file-cache effects of
  the copy; not shown to be.
- **10,000-file clean search** showed +3–6% in the first "after" run only; the
  second equals "before". Treated as run-to-run noise, not a regression, not
  confirmed.
- **Unfixed minor findings from review:** `resolve_view`'s sort may need an
  index on `(membership_id, completed_at)`, not measured; the journal omits
  changes of size or mtime only (no content change), so `changes` does not
  show them.
- The upgraded-database sanity run (3,000 files) used full runs, so the
  refresh path on an upgraded database is covered by the unit test only, not
  through hooks.

## Consequences

- The after-edit hook meets the ADR 0041 target (p95 < 500 ms at 100,000
  files): ~273 ms.
- Rows of `snapshot_files` are no longer per snapshot after a refresh; code
  that reads a snapshot's list must go through its membership.
