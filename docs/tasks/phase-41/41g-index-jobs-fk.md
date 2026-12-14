# 41g — `index_jobs.snapshot_id` foreign key: measure, index if it pays

Agent: **Haiku**. Size S. Migration `0023` only if adopted. If 41f also adopts a migration, use one migration (coordinate with the orchestrator).
Read [README](README.md) first.

## Why

ADR 0064 added the test `every_foreign_key_child_column_is_indexed` (`crates/barnhouse-database/src/migrations.rs`). The test keeps an
allowlist `UNINDEXED_FOREIGN_KEYS` with a reason for each entry. `index_jobs.snapshot_id` is on that allowlist, but its parent rows are deleted
during pruning:
- `prune_history` in `crates/barnhouse-database/src/index_store/snapshot_view.rs`
- `crates/barnhouse-database/src/maintenance.rs`

They are deleted with `DELETE FROM index_jobs WHERE snapshot_id IN (...)`, which scans `index_jobs`. The table holds roughly one row per index
run, so it is probably small, but **unmeasured**. The missing `idx_symbols_snapshot` cost dirty searches 7%: see ADR 0064.

## Steps

1. Count `index_jobs` rows in a busy workspace. Use the 100,000-file scale-benchmark workspace after its runs, or generate 1,000 index runs.
   Read `EXPLAIN QUERY PLAN` for the pruning deletes.
2. Time `prune_history` with 10, 1,000 and 10,000 `index_jobs` rows (a test or a small Rust bench; no scale-benchmark run needed).
3. Decision rule (write it first): add `CREATE INDEX idx_index_jobs_snapshot ON index_jobs (snapshot_id)` only if pruning costs more than 1 ms
   at 1,000 rows. Otherwise update the allowlist reason with the measured numbers.

## Check

Gate (README). For a migration: the fixture (`scripts/generate-db-fixture.sh 23`), the concurrency test 5×, and a changelog fragment `changelog.d/41g.md`.
