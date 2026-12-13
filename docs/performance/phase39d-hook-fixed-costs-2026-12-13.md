# Phase 39d: the edit refresh keeps the stored remote and default branch

Date 2026-12-13. Code on top of `951f5f6` (39c). `scripts/scale-benchmark.py
--sizes 10000,100000 --samples 90`, one run at a time on an idle machine, order
before, after, after, before. Raw results `results/2026-12-13-phase39d-*.json`.
Not agent task success.

## Change

The repository refresh of the after-edit hook (the queue drain, also used by
`barnhouse refresh`) no longer asks Git for the remotes (`git config
--get-regexp`) and the default branch (`git symbolic-ref`): two processes of
3.2 and 3.3 ms in the 39a profile. `GitInspector::inspect_basic` leaves them
empty and a repository that already has a stored record keeps its stored
`remote_url` and `default_branch`. `index`, `repo add` and `status` still ask
Git. A repository without a stored record (never indexed) is inspected in full.
A changed remote or default branch therefore shows in `repo` output after the
next `index`, `repo` or `status`, not after an edit.

Not done: one database connection and one config load per hook. The 39a
profile puts all database opens at about 2 ms (3.8 opens) plus 0.9 ms (2
read-only opens) at both sizes, which is the most such a change could save,
and it would touch ADR 0053's one-transaction rule. No time was measured for
config loading.

## Results (p50 ms; before = mean of runs 1 and 4, after = mean of 2 and 3)

| Metric | 10,000 before | 10,000 after | 100,000 before | 100,000 after |
|---|---|---|---|---|
| after-edit hook | 57.2 | 50.1 | 251.7 | 242.3 |
| first after-edit hook | 69.7 | 63.0 | 288.1 | 277.9 |
| `search`, dirty | 56.2 | 49.5 | 214.5 | 205.9 |
| `context compile`, dirty | 91.2 | 84.5 | 454.6 | 447.4 |
| `search`, clean | 34.7 | 34.8 | 142.5 | 141.3 |
| `context compile`, clean | 66.5 | 66.6 | 373.0 | 372.3 |
| first / second `search` after a commit | 80.0 / 37.4 | 80.8 / 37.5 | 480.5 / 166.2 | 481.5 / 166.2 |
| before-edit, Read hook | 6.0, 5.8 | 6.0, 5.9 | 6.3, 5.9 | 6.3, 5.9 |

The saving is 7 ms (12%) at 10,000 files and 9 ms (3.7%) at 100,000, about the
two processes' 6.5 ms plus the refresh's own glue; the dirty-tree queries
(which refresh before answering) gain the same. Peak memory and index times
did not change.

## Checks

Gate 715 tests, 0 failed; concurrency test 30/30. New tests: a basic
inspection equals a full one except for the two fields; an edit refresh keeps
the stored remote and `index` updates it.
