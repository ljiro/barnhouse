# Phase 30b–c: affected tests and users of removed code

Measured 2026-12-08 on one macOS arm64 machine, release builds, one run at a
time. Before: `7c8a608`. After: `d92fcac`. Decision: [ADR 0039](../decisions/0039-affected-tests-and-removed-code.md).

These are offline measurements. They do not show whether agents use the
output or finish tasks more often.

Raw results are in `results/2026-12-08-phase30c-*.json`. The
`2026-12-07-phase30c-*-before.json` files are an earlier baseline taken
before `main` made edit hooks faster; they are superseded.

## Edit-context benchmark

`scripts/edit-context-benchmark.py`, hono/zod/ky and click/httpx/flask.

| | Before | After |
|---|---|---|
| Co-change recall, TypeScript (79 files) | 0.152 | 0.152 |
| Co-change recall, Python (54 files) | 0.370 | 0.370 |
| After-edit text, median chars (TS / Py) | 258 / 312 | 258 / 312 |
| PostToolUse median, context on (10 runs) | 86.7 ms | 89.7 ms |
| PostToolUse median, context off (10 runs) | 32.4 ms | 31.8 ms |

Nine of the ten hook runs with context on remove the line the previous run
appended, so the 3 ms is the removed-code path on hono.

## Commit replay

`--replay`: 937 single-file edits from up to 60 recent commits of nine
repositories (TypeScript, Python, Go). The score is whether the commit's
other changed files are among the edited file's dependents.

| | Cases | Recall before → after | Places listed | Hook p50 / p95 after (before) |
|---|---|---|---|---|
| All | 937 | 0.159 → 0.160 (718 → 722 of 4,521) | 7,204 → 7,209 | 52.2 / 70.4 (51.8 / 70.0) ms |
| Removed or renamed | 61 | 0.227 → 0.241 (63 → 67 of 278) | 410 → 415 | 53.7 / 69.6 (52.3 / 70.2) ms |
| Exports unchanged | 743 | 0.154 → 0.154 | 5,642 → 5,642 | 51.9 / 69.6 (51.6 / 69.4) ms |

Only 5 of 937 edits changed: 5 more places listed, 4 of them co-changed, and
no case lost one. This is too few for a significance claim. In removed or
renamed cases the median hook output grew from 457 to 597 characters.
"Removed or renamed" and "exports unchanged" are read by the script with
regular expressions, not from the index.

A first after build read the previous file version twice and its median hook
was about 2 ms slower on every edit; that was fixed before these runs.

## 100,000 files

The scale benchmark's synthetic TypeScript tree; 30 files, each edited by
both binaries on one workspace, alternating which goes first.

| After-edit hook | Before p50 / p95 | After p50 / p95 |
|---|---|---|
| Append a definition | 665.7 / 699.0 ms | 664.7 / 708.3 ms |
| Rename a definition | 831.4 / 850.1 ms | 927.1 / 947.2 ms |

A rename costs about 96 ms (12%) more; 21 of the 30 renames had users to
name (the rest have no importers). The synthetic tree has unique names, so a
real repository with common names could return more rows.

## 23e: importer count when exports did not change

Importers of a file were among the commit's other files 8.4% of the time when
its exports did not change (431 of 5,160; 95% interval resampling 463 commits
6.8–10.1%), against a threshold of under 5%. **Not adopted.** By repository:
chi 0.5%, cobra 2.4%, zod 5.1%, gin 6.3%, click 11.2%, flask 11.5%,
httpx 12.0%, hono 14.6%, ky 25.9%.

## Affected tests

540 commits applied whole to their parent: 263 (48.7%) gave "run
everything"; for 170 of them (31% of all commits) the only reasons were
documentation files.

For commits that changed existing tests and something else (413), only the
non-test changes were applied: 164 gave "run everything"; the other 249
listed 316 of the 346 tests the commit changed (91.3%). So about 9% of them
were missed. Changed tests are a stand-in for affected tests: unchanged
tests may be affected and changed ones need not be. Precision and time saved
were not measured.
