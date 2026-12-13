# Phase 39e: Git's index-derived flags kept between processes

Date 2026-12-13. Code `1a170d1` on top of `508fde0` (the result files name
`508fde0` as HEAD because the builds were uncommitted). Method: `scripts/scale-benchmark.py
--sizes 10000,100000 --samples 90`, one run at a time on an idle machine, order
before, after, after, before. Raw results: `results/2026-12-13-phase39e-*.json`.
None of this measures agent task success.

## Change

`ls-files -v` (the flagged files) and the list of tracked `.gitattributes`
files depend on the index file alone. They are stored in the workspace cache
directory keyed on a blake3 hash of `.git/index` and used by the pre-query
sync. `git var -l` and the attributes files themselves are read every time
(configuration and file edits do not change the index). No cache for worktrees,
submodules or split indexes.

## Results (p50 ms; before = mean of runs 1 and 4, after = mean of runs 2 and 3)

| Metric | 10,000 before | 10,000 after | 100,000 before | 100,000 after |
|---|---|---|---|---|
| after-edit hook | 61.8 | 54.6 | 261.4 | 247.9 |
| `search`, clean | 40.2 | 34.7 | 154.9 | 140.5 |
| `search`, dirty | 60.9 | 53.0 | 226.2 | 212.6 |
| `context compile`, clean | 72.5 | 66.1 | 389.4 | 375.6 |
| first `search` after a commit | 126.0 | 123.8 | 970.8 | 977.7 |
| second `search` after a commit | 34.0 | 35.7 | 147.8 | 165.9 |
| PreToolUse, Read hook, cold/no-op index, RSS | unchanged | | unchanged | |

The saving is 7 ms (11%) per after-edit hook at 10,000 files and 13 ms (5%) at
100,000, below the 28 ms 39a measured for the three Git calls because `git var
-l` (a process) stays and the hash and read of the index cost a few ms.

## Regression

The second `search` after a commit is **about 16 ms slower at 100,000 files**
(147.8 to 165.9; both after-runs 164.6 and 167.1, both before-runs 149.5 and
146.2) and about 2 ms slower at 10,000. Likely cause, not measured: the first
search after a commit takes the full walk and never reaches the cached calls,
so the second search is a cache miss that hashes the index twice and writes the
file. Each change of the index costs one miss; later calls hit. Not adopted
further: a hit-only design would need to trust the index's mtime.

## Checks

Gate: fmt, clippy `-D warnings`, 706 tests, 0 failed. Concurrency test 30/30.
Four new tests (answers with no Git while the index is unchanged; follows
`--assume-unchanged` and `--skip-worktree`; sees edited and newly tracked
attributes files; damaged cache and split index). The `eval-at-parent.py`
check was not run: the change affects only which files a query re-checks, not
what is indexed or ranked.
