# Phase 39f: full walks change the file list in place

Date 2026-12-13. Code `cf28d36` on `6d53ea4`. `scripts/scale-benchmark.py
--sizes 10000,100000 --samples 90`, one run at a time on an idle machine,
order before, after, after, before. Raw results `results/2026-12-13-phase39f-*.json`.
Not agent task success. ADR 0062.

## Results (p50 unless noted; before = mean of runs 1 and 4, after = mean of 2 and 3)

| Metric | 10,000 before | 10,000 after | 100,000 before | 100,000 after |
|---|---|---|---|---|
| first `search` after a commit (ms) | 127.7 | 83.1 | 1,028.3 | 476.9 |
| no-op `index` (s) | 0.137 | 0.095 | 1.104 | 0.625 |
| no-op `index` peak RSS (MB) | 24.5 | 23.8 | 86.9 | 67.8 |
| database (MB) | 58.7 | 57.2 | 593.8 | 571.3 |
| second `search` after a commit (ms) | 37.2 | 38.9 | 167.2 | 166.0 |
| after-edit hook (ms) | 55.9 | 56.8 | 255.4 | 251.7 |
| `search`, clean (ms) | 34.5 | 35.9 | 141.8 | 148.9 |
| cold index (s) | 1.2 | 1.15 | 19.55 | 19.95 |

Unchanged within the spread between runs: every other metric in the files
(queries, `context compile`, hooks, the other RSS figures, WAL 0, hook stderr 0).
At 100,000 files the second "after" run was slower on several query metrics
(clean search 156 ms against 141 in the first) while the first was not: the
spread between runs there is of that order, so the 100,000 `search` rows
above are not a regression shown. Cold index +2% is in the same spread; a cold
index does not walk in place (no current snapshot).

Profile before the change (100,000 files, full walk after a commit, ms):
baseline 43, walk and list writes 502, completion checks 43, full-text rows
118, old list deleted 71, unreferenced versions 19, commit 40.

## Retrieval

`eval-at-parent.py`, `public-ts`, budget 8,000, 60 tasks, `after` binary
fresh index per task against `after` and `before` incrementally
(`--verify-fresh 10`): all six metrics identical (p = 1.0; `compare-evals.py`),
18 of 18 fresh-index checks the same.

## Checks

Gate 712 tests, 0 failed; concurrency test 30/30. New tests: the walk gives
what a forced full run and a fresh index give (files, symbols, search rows,
previous snapshot); counts; another commit; verified flags set again; fall
back above the limit; cancellation keeps the current snapshot.

## Not measured

Walks that read 2 to 2,000 files; share of the evaluation's checkouts that
walked in place.
