# Always-fresh index, Phase 13 (2026-12-02)

How quickly an edit reaches search and trace, measured with
`scripts/freshness-benchmark.py` on the Phase 10 TypeScript workspace:
[honojs/hono](https://github.com/honojs/hono) `717dc17c` (576 files),
[colinhacks/zod](https://github.com/colinhacks/zod) `d40c3299` (739 files) and
[sindresorhus/ky](https://github.com/sindresorhus/ky) `3541888` (114 files),
one workspace, release build, Apple M5, 24 GB. Raw results:
[`results/2026-12-02-phase13-freshness.json`](results/2026-12-02-phase13-freshness.json)
(the run reported here; a second run gave the same picture within a few
milliseconds).

```
python3 -I scripts/freshness-benchmark.py target/release/barnhouse "$TMPDIR/barnhouse-bench/src" out.json
```

## Results

| Scenario | Result |
|---|---|
| Edit reported by the Claude Code `PostToolUse` hook (10 edits to `hono:src/hono.ts`) | hook returns in **44 ms** median, 66 ms max (whole process: event recording plus re-index) |
| Same edits visible afterwards to `search` and to a symbol-level `trace` (checked with `auto_refresh = false`, so only the hook could have indexed them) | **10 / 10** |
| Edit made without a hook; first `search` afterwards | 73 ms median, 101 ms max; **10 / 10** found the new symbol |
| Query cost on an unchanged tree (`search`, 15 runs) | 21.0 ms with `auto_refresh = false`, 44.3 ms with it on (**+23 ms**: one `git status` and a size/mtime check of 1,429 files per query) |
| 24 hooks started at once on 24 files across the three repositories, 3 rounds (two runs) | **0 lost updates**, 0 paths left queued, 0 hook errors; all 24 finished within 1.0–1.6 s of wall time |
| `index refresh` of 200 files killed (`SIGKILL`) after 50 ms | current snapshot unchanged, all 200 paths still queued, `doctor` healthy; the next refresh completed and every edit was searchable |

## What the measurements found

The first concurrent run lost nothing but left a path queued with `database
is locked`: SQLite transactions began deferred and, in WAL mode, a transaction
that reads before writing fails immediately (without waiting for
`busy_timeout`) when another process committed in between. Every store write
transaction now takes the write lock up front (`BEGIN IMMEDIATE`). This also
affected concurrent hook event recording before Phase 13.

The first measurement of query cost was +36 ms, because the freshness check
used the full repository inspection (remotes, default branch); it now runs one
`git status` per repository.

## Caveats

- Freshness is judged by file size and modification time. On file systems with
  coarse timestamps, a same-size rewrite within the same timestamp tick is not
  detected until the next change or `barnhouse index`.
- More than 1,000 untracked files, or more than 200,000 indexed files in a
  repository, are not checked per query (reported as not verified);
  `barnhouse index` or `barnhouse watch` covers them.
- The query cost grows with the number of registered repositories and indexed
  files (one `git status` and one `stat` per indexed file).
- One machine, one workspace; Python repositories were not measured here (the
  mechanism is language-independent).
