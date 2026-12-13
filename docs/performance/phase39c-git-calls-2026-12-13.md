# Phase 39c: Git call hygiene

Date 2026-12-13. Not a scale-benchmark run: two single measurements below.

## Changes

1. A Git process that times out is killed and then waited for at most 5 s
   (`REAP_TIMEOUT`) instead of without limit; the caller gets the timeout
   error either way. Test: a fake Git that sleeps 30 s with a 100 ms timeout
   returns the error in under 5 s. The 911 s and 86 s outliers of ADR 0058 are
   not explained by this wait (machine sleep or I/O throttling, as noted there).
2. `barnhouse index` shares one `git status` between reading the repository
   record and working out which files Git vouches for (it asked twice). The
   vouching rule ignores files written in the last two seconds, more than the
   one second a shared status may be old, so a change after the status is never
   marked verified.

Measured on the 100,000-file synthetic workspace (no-op `barnhouse index -q`,
15 alternating runs, 39f build against this one, median): **0.575 s to
0.464 s** (-0.111 s, about one `git status`, 109 ms in 39a).

## `GIT_OPTIONAL_LOCKS=0` on a copied tree (100,000 files)

`cp -R` of a repository, then `git status --porcelain=v2 -z` (seconds):

| Call | Time |
|---|---|
| `GIT_OPTIONAL_LOCKS=0`, first (cold file cache) | 7.95 |
| `GIT_OPTIONAL_LOCKS=0`, second | 1.73 |
| plain `git status`, first | 1.73 |
| plain `git status`, second | 0.11 |
| `GIT_OPTIONAL_LOCKS=0` after the plain ones | 0.11 |

A copied tree has index entries whose stat data no longer matches the files.
With `GIT_OPTIONAL_LOCKS=0` Git compares every file again on each call and
never saves what it learned (writing the index is what the setting forbids), so
Barnhouse's reads stay at about 1.7 s per status until something else (the
user's own `git status`, `git add`) refreshes the index. A normal repository
has fresh stat data and costs 0.11 s. Barnhouse does not write Git's index
(safety rule), so there is no code change: the note is this report. Anyone who copies a large repository sees a slow first status until they run `git status` themselves once.
`barnhouse repo list` on the original tree: 0.15 s.
