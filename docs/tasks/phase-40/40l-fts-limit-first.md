# 40l — Full-text limit before the snapshot join

Agent: **Sonnet**. Size M. No migration. After 40j (same file). Read
[README](README.md) first.

## Why

Full-text queries in `crates/barnhouse-database/src/search_store.rs`
(symbols ~L211, paths ~L259, content ~L439) join the `CURRENT` tables
(`snapshot_files`, `repositories`, `index_snapshots`) for every full-text
match before `ORDER BY … LIMIT`. Since ADR 0034 / migration 0014 the
full-text tables only hold current versions of registered repositories, so
the join no longer filters anything. A compile runs about 3 × terms + 1 of
these queries (`crates/barnhouse-application/src/context.rs`, code
candidates block); full-text work is ~140 ms of a 385 ms compile at 100k
files (ADR 0047 profile).

## Steps

1. **Verify the premise** with tests, not just reading: after
   `repo remove`, after a refresh, and after an in-place walk, the
   full-text tables hold no rows for files outside current snapshots (grep
   `sync_search_rows`, `remove_search_rows`). If it fails anywhere, stop and
   report — that is a bug in its own right.
2. `EXPLAIN QUERY PLAN` each query before; save the output.
3. Rewrite: rank and `LIMIT` inside a subquery over the full-text table
   plus `symbols`/`files` (repository filter through columns those tables
   have), then join snapshot columns for the surviving rows only. Keep the
   ORDER BY tie-breaks exactly (ADR 0034: ties broken by location).
4. `EXPLAIN QUERY PLAN` after; save both in the report.

## Decision rule

Ship only if packets are **byte-identical** (eval `public-ts`, `public-py`,
`public-go` at 2,000 and 8,000, old vs new binary, with and without
`--incremental`) and `context_compile`/`search` p50 at 100k improves.

## Measure

`scripts/scale-benchmark.py --sizes 10000,100000`, old/new/new/old.

## Check

Gate (README).
