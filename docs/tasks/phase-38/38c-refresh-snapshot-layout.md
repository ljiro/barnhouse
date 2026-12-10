# 38c — Refresh without copying unchanged snapshot rows

## Why

At 100,000 files the after-edit hook is ~560 ms p95 (target < 500,
ADR 0041). The remaining cost is the targeted refresh writing a new
snapshot that copies every unchanged `snapshot_files` row (Handoff,
"Code facts"; research note 2026-12-04).

## Where things are

- Refresh: `crates/barnhouse-indexer/src/pipeline.rs:390` (`refresh_paths`).
- Snapshot rows: `crates/barnhouse-database/src/index_store.rs:466` and `:858`
  (`INSERT INTO snapshot_files …`).
- Current-only search rows: ADR 0034, `sync_search_rows` at snapshot
  completion — must keep incremental and fresh indexes scoring identically.
- Everything that reads "the current snapshot":
  `grep -rn current_snapshot_id crates`.

## Step 1 — design note (report, no code)

Compare at least: (a) overlay snapshots (a snapshot = base + delta rows,
reads union them, periodic compaction); (b) mutate the current snapshot in
place with a version counter instead of creating a new snapshot per
refresh. For each: migration shape, every reader that changes, how
snapshot-commit consistency (never read `HEAD`) is kept, crash safety,
cost of `db maintain`, and what `eval-at-parent.py` fresh-vs-incremental
identity needs. The orchestrator reviews and asks the user before step 2.

## Step 2 — build (after approval)

New migration + fixtures; `scripts/scale-benchmark.py` at 10k **and** 100k,
every metric including the pre-edit hook; concurrency test 30×; retrieval
identity check (fresh vs incremental index on a pooled set).
