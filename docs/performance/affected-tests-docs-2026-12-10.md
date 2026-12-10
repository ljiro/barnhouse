# Affected tests and documentation files (35d leftover)

Measured 2026-12-10 on one macOS arm64 machine, release builds, one replay at
a time except the first pair (before and first version ran together; the
replay measures answers, not time). Before: `ce341c4`. After: `1bd3665`.
Decision: [ADR 0050](../decisions/0050-documentation-files-in-affected-tests.md).

Command: `python3 -I -B scripts/edit-context-benchmark.py --replay BINARY
CLONES OUT` (60 commits per repository; clones at the pins of
`scripts/benchmark.sh`).

## Whole commits applied to their parent

| | Before | Docs always set aside | Adopted |
|---|---|---|---|
| Commits | 540 | 540 | 540 |
| "Run everything" | 263 (48.7%) | 93 (17.2%) | 129 (23.9%) |
| … only for documentation | 170 | 2 | 38 |

"Run everything" by repository (of 60), before → adopted: chi 6 → 6,
click 56 → 5, cobra 27 → 16, flask 55 → 20, gin 15 → 10, hono 4 → 4,
httpx 39 → 12, ky 23 → 23, zod 38 → 33.

Remaining "documentation next to test files" reasons (adopted):
`readme.md` 20, `README.md` 8, `user_guide.md` 5,
`packages/docs/content/api.mdx` 3, `shell_completions.md` 3,
`CHANGELOG.md` 2, other 2.

## Proxy recall

Commits that changed existing tests and something else (413): only the
non-test changes applied; the tests the commit changed are the stand-in for
affected tests.

| | Before | Docs always set aside | Adopted |
|---|---|---|---|
| Answered (not "run everything") | 249 | 364 | 336 |
| Changed tests in answered commits | 346 | 564 | 487 |
| Found | 316 (91.3%) | 516 (91.5%) | 443 (91.0%) |

## Tests that read documentation (clones, by hand)

`grep` of test files for `.md`, `.rst`, `.mdx` names: click (test
arguments, help text), cobra (tests that generate docs into a temp dir),
flask and click CI workflows, httpx (a JSON fixture), zod (`attw.test.ts`
URLs; **`packages/docs/content/api.test.ts` reads `api.mdx`**). Only the
last one makes a documentation change affect a test; the adopted rule keeps
it a blocker.

Not measured: precision, time saved, doctest runners configured outside
test files, agent task success.
