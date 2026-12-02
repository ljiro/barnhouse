# Edit-time context, Phase 14 (2026-12-02)

What the edit hooks add, measured offline with
`scripts/edit-context-benchmark.py` on the Phase 10 corpora (hono `717dc17c`,
zod `d40c3299`, ky `3541888`; click `08b803c`, httpx `e347fb5`, flask
`49943b5a`), one workspace per corpus, release build, Apple M5, 24 GB. Raw
results:
[`results/2026-12-02-phase14-edit-context.json`](results/2026-12-02-phase14-edit-context.json).

```
python3 -I scripts/edit-context-benchmark.py target/release/barnhouse "$TMPDIR/barnhouse-bench/src" out.json
```

**Not measured:** whether agents make fewer tool calls, use fewer tokens or
produce more correct changes with this context. That needs live agent
sessions on the same tasks with and without Barnhouse (an A/B harness), which
were not run. Memory injection quality is not measured either: the benchmark
repositories have no approved memories.

## Does the after-edit context name the other files a change touches?

For every Phase 10 task whose real commit changed two or more files (88 of
240), the first non-test file is treated as the file being edited, and the
other changed files are checked against its after-edit dependents
(importers, callers of changed symbols, HTTP clients).

| Corpus | Tasks | Other changed files | Named by the dependents | Tasks with at least one named | Median dependents | Median text |
|---|---|---|---|---|---|---|
| TypeScript (hono, zod, ky) | 49 | 79 | 12 (**15%**) | 10 / 49 | 4 | 427 chars |
| Python (click, httpx, flask) | 39 | 54 | 20 (**37%**) | 17 / 39 | 7 | 587 chars |

Most misses are out of reach for a "what depends on this file" answer by
design. In 12 TypeScript misses checked by hand, none of the missed files
imports the edited file: they are files the edited file itself depends on
(for example `ky:source/core/Ky.ts` changed together with the types and
helpers it imports) or parallel siblings (two locale files, two Lambda
adapters). The context is capped at 3,000 characters (largest: 3,000 for
TypeScript, 2,885 for Python); `barnhouse context file` gives the full list.

## Hook cost (TypeScript workspace, `hono:src/hono-base.ts`, 10 edits)

| Hook process | `edit_time = false` | `edit_time = true` |
|---|---|---|
| `PreToolUse` (memories before the edit) | 3.7 ms | 4.8 ms |
| `PostToolUse` (record, re-index, dependents) | 31.4 ms | 91.2 ms |

- 10 of 10 edits produced after-edit context; repeating the hook in the same
  session produced **nothing** (0 repeated deliveries).
- The activity timeline holds **one entry per delivery** (10 `after edit`
  entries for 10 deliveries).
- The extra ~60 ms after an edit is the impact query (with its freshness
  check) and the workspace map for HTTP clients.

## Caveats

- Changed symbols are found by comparing the file's definitions with the
  previous index; if the previous snapshot was taken after an earlier edit of
  the same file, only the latest change counts.
- Calls through variables resolve only by a unique name in the repository
  (`inferred`); dynamic dispatch is not followed (ADR 0014).
- One machine; latency grows with workspace size (map and impact queries).
