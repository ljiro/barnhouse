# ADR 0050: Documentation files no longer force "run everything"

- Status: implemented (default); measured offline by commit replay
- Date: 2026-12-10
- Phase: 35 (35d leftover)
- Amends: [ADR 0039](0039-affected-tests-and-removed-code.md) §1

## Context

ADR 0039 made affected tests conservative: any changed file the import graph
cannot answer for gives "run everything". Documentation was one of them. In
the Phase 30 replay, 263 of 540 commits (48.7%) said "run everything", and
for 170 (31%) documentation files were the only reason.

## Decision

A changed `.md`, `.mdx` or `.rst` file is set aside, with a note
(`N documentation file(s) (.md, .mdx, .rst) were assumed not to affect
tests`), when all of these hold:

- it is not under a test directory (`is_test_path`);
- no part of its path starts with `.` (`.github/`, `.claude/` and other tool
  configuration stay blockers);
- **no test file is indexed in the same directory.** Tests read prose beside
  them: zod's `packages/docs/content/api.test.ts` reads `api.mdx`. Such a
  file gives "run everything, because <path> is documentation next to test
  files".

`.txt` stays a blocker (requirements files, test data). A commit that only
changes set-aside documentation answers "no tests import the N changed
file(s)". Other changes in the commit are answered as before.

## Measurements

`scripts/edit-context-benchmark.py --replay`, 540 commits (60 per repository,
nine pinned repositories), one macOS arm64 machine, 2026-12-10. Before:
`ce341c4`. Report: [affected-tests-docs-2026-12-10](../performance/affected-tests-docs-2026-12-10.md).

| | Before | Docs set aside always (rejected) | Adopted (not beside tests) |
|---|---|---|---|
| "Run everything" | 263 (48.7%) | 93 (17.2%) | 129 (23.9%) |
| … only for documentation | 170 | 2 | 38 |
| Proxy commits answered | 249 of 413 | 364 | 336 |
| Changed tests found (proxy recall) | 316 / 346 (91.3%) | 516 / 564 (91.5%) | 443 / 487 (91.0%) |

The first version was rejected after a search of the clones' test files for
`.md` / `.rst` / `.mdx` names found the zod test reading `api.mdx`; the
replay's proxy (tests the commit itself changed) cannot see such misses.

## Consequences

- About half of the "run everything" answers in the replay become lists.
- A test that reads documentation elsewhere (another directory, through a
  configured doctest runner such as `pytest --doctest-glob`, Sphinx
  doctests) is not found. The note in the answer says documentation was
  assumed not to affect tests.
- Root-level documentation in repositories with tests at the root (Go
  packages) still gives "run everything"; most of the remaining 38 are
  `README.md` / `readme.md` there.
- Precision and time saved are not measured; agent task success is not
  measured.
