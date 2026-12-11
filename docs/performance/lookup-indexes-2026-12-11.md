# Lookup indexes and the slow first open (Phase 38d, 2026-12-11)

[ADR 0058](../decisions/0058-lookup-indexes-and-first-open.md). Release builds of `main` at `e658638` ("before") and of the branch (migration 0019, "after"), `scripts/scale-benchmark.py --sizes 10000,100000`, 30 samples per timed operation, Apple silicon with 10 CPUs, macOS, nothing else running (`caffeinate -is`), order before, after, after, before. Raw: `results/2026-12-11-phase38d-{before,after}{1,2}.json` (the `head` field names the checkout the script ran from, not the binary). Not agent task-success measurements.

## Scale benchmark (every metric)

### 10000 files

| metric | before1 | after1 | after2 | before2 | after/before (mean) |
|---|---|---|---|---|---|
| cold_index_s | 1.19 | 1.12 | 1.14 | 1.18 | 0.95x |
| noop_index_s | 0.138 | 0.138 | 0.142 | 0.137 | 1.02x |
| database_bytes | 5.87284e+07 | 5.87284e+07 | 5.8708e+07 | 5.87162e+07 | 1.00x |
| wal_bytes | 0 | 0 | 0 | 0 | - |
| clean.search.p50_ms | 41.6 | 41 | 41.1 | 41.1 | 0.99x |
| clean.search.p95_ms | 42.1 | 41.6 | 43.9 | 41.7 | 1.02x |
| clean.search.max_ms | 43.3 | 41.7 | 44.9 | 42.4 | 1.01x |
| clean.context_compile.p50_ms | 74.4 | 73.8 | 74 | 74.1 | 1.00x |
| clean.context_compile.p95_ms | 75.4 | 74.5 | 76.9 | 76.6 | 1.00x |
| clean.context_compile.max_ms | 76 | 74.8 | 78.6 | 79.5 | 0.99x |
| dirty.search.p50_ms | 63.2 | 61.9 | 62.1 | 62.3 | 0.99x |
| dirty.search.p95_ms | 70.3 | 69.7 | 71.2 | 70.1 | 1.00x |
| dirty.search.max_ms | 72.1 | 71 | 71.5 | 71.6 | 0.99x |
| dirty.context_compile.p50_ms | 96.7 | 95.7 | 95.6 | 96.3 | 0.99x |
| dirty.context_compile.p95_ms | 102.7 | 101.8 | 101.9 | 102.2 | 0.99x |
| dirty.context_compile.max_ms | 104 | 102.1 | 102 | 107.5 | 0.97x |
| hooks.pre_edit.p50_ms | 6.1 | 6 | 6.7 | 5.9 | 1.06x |
| hooks.pre_edit.p95_ms | 6.3 | 6.5 | 8.4 | 6.4 | 1.17x |
| hooks.pre_edit.max_ms | 6.4 | 6.7 | 8.5 | 7.5 | 1.09x |
| hooks.pre_edit.with_output | 0 | 0 | 0 | 0 | - |
| hooks.after_edit.p50_ms | 63.2 | 62.2 | 68.3 | 62.4 | 1.04x |
| hooks.after_edit.p95_ms | 70.4 | 69.4 | 75.5 | 69.1 | 1.04x |
| hooks.after_edit.max_ms | 70.5 | 72.7 | 76.1 | 69.3 | 1.06x |
| hooks.after_edit.with_output | 25 | 25 | 25 | 25 | 1.00x |
| hooks.stderr_count | 0 | 0 | 0 | 0 | - |

### 100000 files

| metric | before1 | after1 | after2 | before2 | after/before (mean) |
|---|---|---|---|---|---|
| cold_index_s | 20.67 | 19.37 | 21.42 | 20.98 | 0.98x |
| noop_index_s | 1.105 | 1.086 | 1.127 | 1.098 | 1.00x |
| database_bytes | 5.93859e+08 | 5.9365e+08 | 5.93777e+08 | 5.93953e+08 | 1.00x |
| wal_bytes | 0 | 0 | 0 | 0 | - |
| clean.search.p50_ms | 153.9 | 152.5 | 154.5 | 153.1 | 1.00x |
| clean.search.p95_ms | 157 | 156 | 168.6 | 156.9 | 1.03x |
| clean.search.max_ms | 157.7 | 156.7 | 170.3 | 160 | 1.03x |
| clean.context_compile.p50_ms | 394 | 390.1 | 398.6 | 392 | 1.00x |
| clean.context_compile.p95_ms | 410.3 | 397.3 | 422 | 401 | 1.01x |
| clean.context_compile.max_ms | 420.6 | 407.9 | 425.2 | 412.2 | 1.00x |
| dirty.search.p50_ms | 226.9 | 223.3 | 233 | 228.4 | 1.00x |
| dirty.search.p95_ms | 245.2 | 239.2 | 247.9 | 252.8 | 0.98x |
| dirty.search.max_ms | 250.2 | 254.6 | 262.7 | 255.8 | 1.02x |
| dirty.context_compile.p50_ms | 468.4 | 468.7 | 470.6 | 468 | 1.00x |
| dirty.context_compile.p95_ms | 477.3 | 496.9 | 486.3 | 486.5 | 1.02x |
| dirty.context_compile.max_ms | 488.7 | 506.7 | 499.3 | 488.3 | 1.03x |
| hooks.pre_edit.p50_ms | 6.3 | 6.5 | 6.4 | 6.3 | 1.02x |
| hooks.pre_edit.p95_ms | 7 | 7.3 | 6.8 | 7.4 | 0.98x |
| hooks.pre_edit.max_ms | 7.3 | 7.5 | 7.2 | 7.9 | 0.97x |
| hooks.pre_edit.with_output | 0 | 0 | 0 | 0 | - |
| hooks.after_edit.p50_ms | 260.7 | 265.2 | 260.7 | 260.5 | 1.01x |
| hooks.after_edit.p95_ms | 274.4 | 280.6 | 272.7 | 276.4 | 1.00x |
| hooks.after_edit.max_ms | 275.8 | 286.4 | 273.1 | 280.9 | 1.01x |
| hooks.after_edit.with_output | 21 | 21 | 21 | 21 | 1.00x |
| hooks.stderr_count | 0 | 0 | 0 | 0 | - |

Reading: no change on any metric. Per-run spread (e.g. 10,000-file pre-edit p95 6.3-8.4 ms, 100,000-file clean search p95 156-169 ms) is as large as the differences; the one-run outliers (after2 pre-edit p95 8.4 ms, after2 clean search p95 168.6 ms) do not repeat in after1 and before1/2, and are not regressions. Database size and WAL are unchanged (the benchmark has one commit, so the history index is empty; the snapshot index holds one row). The benchmark does not exercise a long commit history or many snapshots per file list, so it cannot show the benefit of either index.

## Lookup indexes at query level

A copy of the 100,000-file v17 database (571 MB) upgraded by hand to schema 18, with a synthetic history of 50,000 commits and 300,000 `history_commit_files` rows, `sqlite3` CLI, warm cache:

| Query | Without index | With index |
|---|---|---|
| Per-path commit times (`change_frequency_once`) | 21.8 ms, `SEARCH cf USING PRIMARY KEY` for each of the repository's commits | 0.47 ms, `SEARCH cf USING COVERING INDEX idx_history_commit_files_path` |
| Tip of a file list (`resolve_view`) | `SEARCH ... idx_snapshots_membership` + `USE TEMP B-TREE FOR ORDER BY` | `SEARCH ... idx_snapshots_membership_completed`, no sort (up to ~21 rows per list: not measurable in time) |

A context compile asks for ~30 paths, so the history lookup goes from about 650 ms to about 14 ms for such a repository (arithmetic from the per-path figures; not run end to end). `CREATE INDEX` on `history_commit_files (path)` took 0.09 s and added 8.5 MB (582.9 -> 591.4 MB, +1.5%) for 300,000 rows; the snapshot index builds in milliseconds. The old `idx_snapshots_membership` is now a prefix of the new index and was kept (dropping it is not measured).

## First open of a copied 100,000-file database

Fresh `cp -R` of a v17 workspace (571 MB database, 100,000-file Git repository) each round; `barnhouse repo list` three times; three rounds:

| Binary | First (s) | Second (s) | Third (s) |
|---|---|---|---|
| v17 (`ccd4125`, no migration) | 7.91, 7.86, 7.79 | 1.74, 1.71, 1.70 | 1.71, 1.71, 1.71 |
| v18 (`e658638`, migrates 17 -> 18) | 11.07, 11.12, 10.89 | 1.70, 1.70, 1.70 | 1.71, 1.71, 1.70 |

- The first open of a fresh copy takes ~6 s more than steady state **with no migration at all**. `git status` in the copied tree takes 7.8 s the first time and 0.11 s the second: `cp` changes inode, ctime and mtime, so Git re-reads and rewrites its index (the stat cache) once. This is the cause of the 8-11 s cold open; it is Git's, not Barnhouse's or SQLite's.
- The migration adds ~3.1 s (v18 first minus v17 first). The 0018 SQL itself takes 10 ms (`sqlite3`, `BEGIN IMMEDIATE`... `COMMIT`); the rest is the automatic pre-migration backup, `VACUUM INTO` of a 571 MB database (3.1 s with a cold file, 0.84 s warm). No `sqlite_stat1`/ANALYZE tables exist in the database, and a v18 database has no WAL or VACUUM work at open.
- Not reproduced: one `repo list` on the first fresh copy took 911 s (the next 1.7 s, then 26.7 s) and an `index` took 86 s once in the earlier session. A process sample showed `repo list` sleeping with 0.8 s CPU for ~15 minutes before it ran `git status`, while a copy of the 571 MB database plus 100,000 files had just finished; two further fresh copies were normal. Cause unknown (disk or machine contention is the likeliest, unproven). Reported, not fixed.
