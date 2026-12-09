# Dirty queries and one `git status` (Phase 34d, 2026-12-09)

Method as in the [Phase 34c report](scale-2026-12-09.md):
`scripts/scale-benchmark.py --sizes 10000,100000`, 30 samples per operation,
Apple silicon with 10 CPUs, `caffeinate -is`, nothing else running, arms run
separately in the order before, after, after, before. "Before" is `077821b`
(Phase 34c); "after" is `be59e40` (branch `p34d`, [ADR 0048](../decisions/0048-one-status-per-query.md)).
Raw results: `results/2026-12-09-phase34d-{before,after}-run{1,2}.json`; the
`head` field names the checkout the script ran from, not the binary.

Times are p50/p95 in milliseconds, one cell per run.

## 100,000 files

| Metric | before run 1 | before run 2 | after run 1 | after run 2 |
|---|---|---|---|---|
| Search, clean | 266/268 | 267/269 | **156/158** | **155/157** |
| Search, dirty | 730/742 | 729/753 | **506/517** | **505/519** |
| Context compile, clean | 392/398 | 390/394 | 391/394 | 392/395 |
| Context compile, dirty | 863/871 | 861/871 | **747/758** | **748/761** |
| Pre-edit hook | 13/16 | 13/15 | 13/15 | 13/15 |
| After-edit hook | 554/568 | 553/568 | 550/564 | 550/562 |
| Cold index (s) | 19.29 | 19.31 | 19.33 | 19.40 |
| No-op index (s) | 1.107 | 1.105 | 1.105 | 1.112 |
| Database (MB) | 594 | 594 | 594 | 594 |

## 10,000 files

| Metric | before run 1 | before run 2 | after run 1 | after run 2 |
|---|---|---|---|---|
| Search, clean | 55/56 | 57/58 | **42/43** | **42/43** |
| Search, dirty | 117/123 | 121/126 | **91/97** | **91/98** |
| Context compile, clean | 72/72 | 75/76 | 75/76 | 75/76 |
| Context compile, dirty | 134/141 | 139/145 | **123/130** | **123/130** |
| Pre-edit hook | 6/7 | 7/7 | 7/7 | 7/7 |
| After-edit hook | 89/95 | 91/98 | 91/98 | 92/98 |
| Cold index (s) | 1.14 | 1.17 | 1.17 | 1.16 |
| No-op index (s) | 0.135 | 0.141 | 0.140 | 0.141 |
| Database (MB) | 59 | 59 | 59 | 59 |

## A regression found and fixed on the way

The first build of this change, measured the same way:

| After-edit hook p50/p95 | 10,000 files | 100,000 files |
|---|---|---|
| Before | 92/97, 92/99 | 554/570, 548/563 |
| First version | 107/113, 107/112 | 662/671, 664/679 |

Cause: the queries the hook itself runs took a fresh status cache and lost
the status the refresh had stored (ADR 0041). Search, compile and pre-edit
were already good in that build, which is why this showed only when every
metric was compared. After the fix the hook is back at before (550/564 and
550/562 at 100,000 files). The first-version results are kept as
`results/2026-12-09-phase34d-first-attempt-regressed-run{1,2}.json`.

## Reading it

- **Search:** −42% clean and −31% dirty at 100,000 files (−25% and −24% at
  10,000). The saving is the `git status` that was run once (clean) or twice
  (dirty) too often, ~110–125 ms each at 100,000 files; the 10,000-file
  saving is the ~12–14 ms each costs there.
- **Compile dirty:** −13% (862 → 748 ms at 100,000 files); compile clean did
  not change (it already shared one status after Phase 34c).
- **No other metric moved** beyond the spread between runs of one arm: both
  hooks, indexing, database size, compile clean.
- **Dirty search still costs ~350 ms more than clean** at 100,000 files
  (505 vs 155): the refresh (writing the snapshot's rows ~115 ms, completing
  it ~100 ms, ~65 ms of that WAL checkpoints; the walk of the edited files'
  directories ~40 ms; the sync's status ~125 ms). None of these is a per-file
  check of the dirty set.

## Why no parallel stats

Profile of dirty searches at 100,000 files: the check of the files Git cannot
vouch for (11 files here) is below 4 ms. A separate experiment forces every
file to be checked (`*.ts ident` in `.git/info/attributes`, the case where
attributes can hide changes from `git status`): one search takes ~3.9 s, and
`lstat` over 100,000 files is ~65 ms of it; Git's own status is ~3.3 s (it
hashes every `ident` file, twice). Parallelising the stats would save at
most ~2% there and nothing at benchmark scale, so it was not built. In that
attribute case sharing one status saves roughly 1.5 s of the 3.9 (estimated
from the two runs of `git status` it removes; not benchmarked end to end).

## Results are unchanged

Search, symbol lookup, trace, impact and `context compile` output (clean and
with four modified files and one untracked file, on clones of one 100,000-file
workspace, one clone per binary, Git's index warmed first, ids and snapshot
ids normalised) was identical between the two binaries.

## Limits

One synthetic tree, one machine, warm cache, one repository. A freshly
cloned workspace (`cp -c` changes every file's ctime) made the first
`git status` take seconds, which exhausted the 2 s sync budget in the
baseline and labelled its evidence dirty; that is a slow-Git artifact and
the comparison above warms Git's index first. The window is one second: a
file edited inside it is seen by the next query. Offline latency only.
