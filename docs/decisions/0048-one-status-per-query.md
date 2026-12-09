# ADR 0048: One `git status` per query; no parallel stats

- Status: accepted
- Date: 2026-12-09
- Phase: 34d

## Context

Phase 28 left "parallel stat of the files to check" for dirty queries: a dirty
`search` took ~730 ms at 100,000 files against ~265 ms clean. The profile
(`sample` over repeated dirty searches, a `git` PATH shim logging every
call) did not show a stat cost:

- Checking the files that Git cannot vouch for (the 10 modified files plus
  the one edited again, in the benchmark) is under 4 ms of the query.
- The stat check itself, `symlink_metadata` over every file, only grows large
  when attributes (`filter`, `ident`, `working-tree-encoding`) force every
  file to be checked. A 100,000-file copy of the benchmark tree with
  `*.ts ident` in `.git/info/attributes`: a search takes ~3.9 s, of which
  `lstat` is ~65 ms (129 ms of two searches in the profile) and `git status`
  is ~3.3 s (two runs of ~1.5 s each, Git hashing every file for `ident`).
- A dirty search ran `git status` three times (~125 ms each at 100,000
  files): the sync's look, the refresh's look (to record what the new
  snapshot matches) and the freshness labels after it. A clean one ran it
  twice. The rest of the extra ~450 ms is the refresh itself (writing the new
  snapshot's rows ~115 ms, completing it ~100 ms of which ~65 ms WAL
  checkpoints, the walk of the edited files' directories ~40 ms).

So **parallel stats were not built**: there is nothing at benchmark scale to
parallelise, and in the one case where the stat check is large its share
(2%) is dwarfed by Git. The saving that exists is the repeated `git status`.

## Decisions

1. **One status serves every look of a query.** ADR 0047's
   `GitInspector::sharing_status` now answers every look at a root within one
   second of the last real one (before: one further look). `GitCli` keeps one
   stored status per root, shared by the clones the sync and the refresh use.
   Used for one query only: `with_backends` (every knowledge query that syncs:
   search, symbol, trace, impact, file context, ...) and `context compile`.
   Never kept between queries, so the long-running MCP server cannot serve an
   old status. A process that already reuses statuses (the edit hook, ADR
   0041) keeps its own once-only rule: the copy is a plain clone.
2. **Semantics.** Where a look began more than a second after the first (a
   refresh that long), Git is asked again. A change made inside that second
   is seen by the next query, as with the edit hook; the evidence is labelled
   by the status the sync worked from, which is the state it indexed.
   With a slow Git it also helps correctness: a repository whose first
   `git status` took several seconds exhausted the 2 s sync budget before the
   refresh was recorded, so its evidence was labelled dirty; with one status
   the refresh finishes.

## Results

At 100,000 files (p50, two runs per arm, in both orders; [report](../performance/scale-2026-12-09-dirty.md)):
search clean 266 → 155 ms (−42%), search dirty 730 → 506 ms (−31%), compile
dirty 862 → 748 ms (−13%); compile clean, hooks, indexing, database size
unchanged. At 10,000 files: search clean 56 → 42, dirty 119 → 91, compile
dirty 137 → 123 ms. Query results are identical: search, symbol, trace,
impact and compile output on clones of one dirty workspace (modified and
untracked files) match between the two binaries.

**A first version regressed the after-edit hook** (549 → 663 ms p50 at
100,000 files, 91 → 107 ms at 10,000): the query inside the hook took a
fresh status cache and so lost ADR 0041's reused status. It was caught by
comparing every metric, fixed (a reusing inspector's copy is a plain clone,
with a test), and re-measured; the figures above are the fixed build. Both
runs are kept in `docs/performance/results/`
(`…phase34d-first-attempt-regressed-run{1,2}.json`).

## Not done

- Parallel stats (see Context). Where attributes force every file to be
  checked, the cost is Git's own status, which this does not change beyond
  running it once instead of twice or three times.
- The refresh itself (~300 ms of a dirty query at 100,000 files): snapshot
  row copying needs a different layout; WAL checkpoints stay as ADR 0041
  decided; the directory walk for the edited files (~40 ms) is not cheaply
  replaceable without repeating ignore rules.
- Compile clean: it already shared one status (ADR 0047).
