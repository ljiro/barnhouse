# 41f — Cold-index cost of migration 0021's indexes

Agent: **Sonnet**. Size M. A migration is possible (`0023`), but only if adopted. Read [README](README.md) first.

## Why (measured 2026-12-14)

Phase 40's index work made the cold index **15–24% slower** and the database **2.2–2.3% larger**: 19.2 → 23.8 s at 100,000 files.
The 40j bisect (`docs/performance/phase40-results-2026-12-14.md`, raw files in `results/phase-40-timed/bisect-40j/`) attributes about 3 s at
100,000 files to `idx_symbol_calls_callee`, and the rest to the stored specifier stem with its partial index `idx_file_imports_stem`.
- The **stem** pays for itself: `context compile` is −16% to −21%.
- The **callee** index bought about −4% on the after-edit hook in the bisect. That is the weaker trade.

## Options to measure (decision rule first)

1. **Keep as is.** This is the baseline.
2. **Defer index creation on a first index.**
   - When the tables are empty for **every** repository (a new workspace's first `barnhouse index`), drop the two indexes before the bulk load
     and create them after, inside the same index lock.
   - Hooks and queries that run during the load stay correct without the indexes, just slower. Check that ADR 0053's single-transaction hook
     writes still work.
   - Measure `cold_index_s` and the time to `CREATE INDEX` afterwards.
3. **Drop `idx_symbol_calls_callee`** through migration 0023, and see what the after-edit hook loses at 10,000 and 100,000 files. The bisect
   binaries `pre40j`, `j1`, `j2` and `post40j` show the callee index alone. Rebuild them if the scratchpad was cleaned (commits `9346388`,
   `1a2a6d9`, `73507e9`, `9a5917c`).
4. A narrower callee index, for example a partial index on calls that the call index can resolve. Only if 3 shows the index matters.

**Decision rule (suggested; the orchestrator may tighten it):**
- Prefer the option with the lowest cold index whose `hooks.after_edit`, `dirty.search` and `clean.context_compile` at 100,000 files are
  within noise of option 1.
- If none qualifies, keep option 1 and document the trade in an ADR.

## Check

- Gate (README) and the concurrency test 10× (indexing and storage).
- Any migration: `scripts/generate-db-fixture.sh 23`, and confirm `every_foreign_key_child_column_is_indexed` still passes.
- Timing runs only in an exclusive slot, order before, after, after, before.
