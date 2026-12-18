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

**Tightened rule (written 2026-12-18 by the 41f implementer, before any option was timed).**
- Arms: 10,000 and 100,000 synthetic files, `scripts/scale-benchmark.py`, order before, after, after, before (two runs per arm, one binary per
  option; `before` = option 1 = main at `7d7aa5d`). "Beyond noise" means what `scripts/phase40-compare-timed.py` means: the two arm means
  differ by more than both arms' spread (max − min of its two runs) and by more than 2%.
- A candidate **qualifies** only if all of these hold at 100,000 files, and none worsens beyond noise at 10,000:
  1. `cold_index_s` is lower than option 1 beyond noise **and** by at least 1.0 s (about 5%; below that the code is not worth carrying);
  2. `hooks.after_edit`, `dirty.search`, `clean.context_compile` (p50) are **not slower** beyond noise (faster is fine);
  3. `database_bytes` is not larger, `cold_index_rss_bytes` is not larger beyond 2 MB, `noop_index_s` and the pre-edit hook are not slower beyond noise;
  4. its tests and the gate pass, and the concurrency test passes 10×.
- If several qualify: the lowest `cold_index_s`; if they are within noise of each other, the one with fewer moving parts (3 before 2 before 4).
- Option 4 is built and timed only if option 3 fails condition 2 on the after-edit hook (the index matters) and the narrower index is plausible.
- If none qualifies: keep option 1 and write the trade down in an ADR (0068). Nothing is adopted on a "noise" win.
- Memory (the +28% cold-index peak RSS, 30.6 → 39.3 MB at 100,000 files, unexplained in the 41l report): find the cause by bisect and by
  isolating the change (the two indexes, the stored stem, the `symbols_snapshot` index, `symbol_calls` growth). A fix is adopted only if it passes
  condition 3 and does not slow `cold_index_s` beyond noise; otherwise the cause is documented.

## Check

- Gate (README) and the concurrency test 10× (indexing and storage).
- Any migration: `scripts/generate-db-fixture.sh 23`, and confirm `every_foreign_key_child_column_is_indexed` still passes.
- Timing runs only in an exclusive slot, order before, after, after, before.
