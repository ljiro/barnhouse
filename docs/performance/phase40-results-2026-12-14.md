# Phase 40: measured effects (code, hot paths, output size)

Date 2026-12-14. Machine: arm64, 10 CPUs, macOS 27.2, idle (no builds or tests running), `caffeinate -is`.
Not agent task success. Raw results: `results/phase-40-timed/`; comparison script `scripts/phase40-compare-timed.py`.

**Binaries.** *Before* = `c8fea25` (last commit before Phase 40 code), *after* = `df0e18f`, both `cargo build --release --locked`.
The result files' `head` field records the benchmarked repository's HEAD, not the binary; ignore it.

**Method.** `scripts/scale-benchmark.py` with its default 30 samples per metric (the Phase 39 reports used 90), one run at a time,
order before, after, after, before; each cell is the mean of the two runs of an arm. A change is called a change only if its size exceeds
the difference between the arm's own two runs **and** is at least 2%; otherwise "within noise". Synthetic TypeScript trees at 10,000 and 100,000 files
(`--sizes 10000,100000`); Django at `56b3b1bf` (2,943 `.py` files, edits and samples restricted to `.py`) and Terraform at `ff79b3b4` (2,095 `.go` files, `.go`);
10,000 files with 50,000 seeded activity rows (`--activity-rows 50000`). Only one machine and one session; no frozen retrieval sets were run (no selection logic
changed except 40l, whose packets were byte-identical in its own check).

## Summary

| Where | Metric | Before | After | Change |
|---|---|---|---|---|
| Django (Python) | after-edit hook p50 | 3,587 ms | 434 ms | **-88%** |
| Django | `context compile` p50 (clean / dirty) | 3,537 / 3,531 ms | 276 / 295 ms | **-92% / -92%** |
| Django | `search` p50 (clean / dirty) | 315 / 332 ms | 242 / 260 ms | -23% / -22% |
| Django | no-op index | 0.406 s | 0.329 s | -19% |
| Synthetic 100,000 files | `context compile` p50 clean | 369 ms | 284 ms | **-23%** |
| | `context compile` p50 dirty | 440 ms | 388 ms | -12% |
| | after-edit hook p50 | 241 ms | 228 ms | -5% |
| | no-op index peak RSS | 67.7 MB | 60.8 MB | -10% |
| | database size | 571.4 MB | 553.7 MB | -3.1% |
| Synthetic 10,000 files | `context compile` p50 clean | 65.2 ms | 59.0 ms | -10% |
| 10,000 files + 50,000 activity rows | after-edit hook p50 | 55.5 ms | 52.7 ms | -5% |
| **Regressions** | cold index, 100,000 files | 20.8 s | 24.5 s | **+17%** (10,000: 1.15 → 1.26 s, +10%) |
| | dirty `search` p50, 100,000 files | 205.5 ms | 211.5 ms | +2.9% (p95 +7.9%; 10,000 files +5.8%) |
| | Terraform (Go) cold index / database | 1.59 s / 70.9 MB | 1.71 s / 72.8 MB | +7.9% / +2.6% |

Unchanged within noise: `pre_edit` and `read` hooks (5.9–6.4 ms, startup-dominated), clean `search` at 10,000 files, RSS of every query and hook
process, first `search` after a commit at 100,000 files (462 → 464 ms), no-op index at 10,000 files.

**Go (Terraform) shows no improvement**: every query and hook metric is within noise or slightly worse. None of the Go paths had the quadratic
resolution that Python had, so the Go-specific part of 40i (one symbol read instead of two) is not visible at this size.

The full per-metric tables for all four workloads are in `results/phase-40-timed/compare.md`.

## What produced which result (attribution)

Only 40j was bisected (its commits are separable). The others are attributed by what the change does and by their own packet or
byte-identity checks; their timings are not separated.

- **Django -88% / -92%:** the Python import resolution of 40i (every absolute import scanned every file; now a per-graph suffix map). Predicted
  by the code survey; 40i's own check shows identical eval scores on `public-py` and `public-go` at 8,000 tokens (60 of 60 cases each).
- **`context compile` -10% to -23% on synthetic trees:** 40j's stored specifier stem (relative-import narrowing no longer scans every relative
  import). In the bisect, clean `context compile` at 100,000 files is 362 ms before 40j, 365 ms with only the callee index, 364 ms with the
  symbols index dropped, and 304 ms once the stem lookup lands.
- **Cold index +10–17% and database +8 MB:** the new callee index (`idx_symbol_calls_callee`): 19.98 s before 40j, 23.02 s with that index only
  (dropping the symbols index brings it to 22.02 s; the stem column and the activity change bring it to 23.62 s).
- **Dirty search +3–8% (p95 up to +12%): a mistake in 40j, being fixed.** Dropping `idx_symbols_snapshot` was based on the premise that it only served two
  `NOT EXISTS` checks. `symbols.snapshot_id` is a foreign key to `index_snapshots`, so SQLite looks symbols up by it on every snapshot deletion;
  without the index each deletion scans the table. Bisect at 100,000 files, dirty search p50 / p95: 204 / 218 ms before 40j, 201 / 215 with the
  callee index only, **212 / 238 once the index is dropped**, 218 / 244 at the end of 40j. The saved 31 MB was not a real saving. Migration 0022
  restores the index and a test now asserts that every foreign-key child column has an index (ADR 0064).
- **Activity pruning only every 256 rows:** after-edit with 50,000 rows -5% (55.5 → 52.7 ms), but also -2.7% on an unseeded tree, so the
  benefit attributable to the pruning change alone is small (about 2–3 ms of the 5 ms seed cost). The count cap is now approximate by up to 256
  rows (the seeded run ends at about 50,090 rows, as designed).

## After the 0022 fix (final build `020c8e5`)

Re-measured against the pre-40j binary (`9346388`, so this isolates the 40j fix and everything after it, not all of Phase 40), 10,000 and 100,000
synthetic files, order final, pre-40j, pre-40j, final, same method. Raw: `results/phase-40-timed/final/`.

| Metric (100,000 files unless noted) | pre-40j | final | Change |
|---|---|---|---|
| dirty `search` p50 / p95 | 201.4 / 213.5 ms | 201.7 / 218.9 ms | within noise (the regression is gone) |
| after-edit hook p50 | 237.6 ms | 197.6 ms | **-16.8%** |
| first after-edit hook | 275.3 ms | 237.6 ms | -13.7% |
| clean `context compile` p50 | 363.2 ms | 285.9 ms | **-21.3%** |
| dirty `context compile` p50 | 435.4 ms | 356.4 ms | -18.1% |
| clean `search` p50, first search after a commit, no-op index, pre-edit hook | | | within noise |
| cold index | 19.2 s | 23.8 s | **+24.0%** (10,000 files: 1.125 → 1.295 s, +15.1%) |
| database size | 571.4 MB | 584.6 MB | **+2.3%** |
| after-edit hook p50, 10,000 files | 49.05 ms | 45.3 ms | -7.6% |

**Standing cost of Phase 40's index work:** the cold index is 15–24% slower and the database 2.2–2.3% larger than before migration 0021, because of the
callee index and the stored specifier stem; the earlier -3% database size was the dropped symbols index, which is back (0022). Both are one-time costs per
repository (and the database growth is permanent); the gains above are per query and per edit. The callee index's own share of the cold-index cost is
about 3 s at 100,000 files (bisect above); whether it earns that against its after-edit effect (about -4% in the bisect) was not measured separately
from the stem lookup in the final build.

## Output size (deterministic, not timings)

| Change | Measure | Result |
|---|---|---|
| 40e terse MCP text (hono, terse era) | tokens per call, `o200k_base` | trace/impact 413 → 251, 419 → 246, 274 → 163 (about -40%); `task_get` 3,123 → 172; `task_list` 279 → 57; memory search 211 → 153; files search 176 → 126; symbol search 259 → 247 |
| 40f after-edit text | median chars (co-change recall unchanged) | TypeScript 258 → 245; Python 312 → 293; replay 465 → 406 over nine repositories |
| 40g packets | real tokens per packet at 2,000 / 8,000 | -6 to -12 tokens (about 0.3–0.6%); retrieval identical on 300 pooled tuning + held-out tasks |
| Decision 2 session orientation | tokens added per session without a focused task | +58 (`o200k_base`) |
| Decision 1 instructions | `tools/list` plus instructions | 3,155 → 3,234 tokens (+79) |
| Decision 7 recovery brief | tokens, one synthetic brief | 184 → 148 (-36) |

Claude's tokenizer counts more than `o200k_base`. Whether agents call Barnhouse more often because of the instructions and the orientation
is **not measured** and cannot be offline; it needs the live A/B that is blocked on API access.

## Not measured

- Agent task success (any of the above); whether the "when to use" text changes tool use.
- Retrieval on the frozen sets (none was run; 40g and 40l packets were checked byte-identical or metric-identical on pooled non-frozen sets).
- Windows or Linux timings; larger Python repositories than Django; the migration's time on a 100,000-file database (0021 backfills the stem
  column, 0022 builds an index: neither was timed in isolation).
- Per-item timing for 40k, 40l and 40o–40r beyond their effect in the combined runs.
