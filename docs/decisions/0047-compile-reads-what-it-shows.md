# ADR 0047: Context compile reads what it shows

- Status: accepted
- Date: 2026-12-09
- Phase: 34c

## Context

At 100,000 files `context compile` took ~1.65 s clean and ~2.1 s dirty (p50),
the slowest call an agent waits for. The roadmap guessed at per-repository
candidate building, full-text lookups and workspace-map work. A profile
(`sample` over repeated runs on a 100,000-file workspace, plus a `git` PATH
shim) showed otherwise. Of ~1.45 s in one clean compile:

| Where | Time | Share |
|---|---|---|
| Snippets: each one listed every current file of the repository (100,000 rows, sorted) to find one file's hash | ~580 ms | 40% |
| One-step import traces from the strongest hits: the whole import graph (all imports, all paths, resolution) built to follow the edges of five files | ~275 ms | 19% |
| Second `git status` (sync, then the freshness labels) and its helpers | ~100 ms | 7% |
| Symbol, file and content full-text queries (several) | ~140 ms | 10% |
| Sync before the query (`git status`, attributes, flagged files) | ~100 ms | 7% |
| Everything else (start-up, ranking, rendering, storing the packet) | rest | |

The planned candidates (per-repository building, repeated map work) do not
show up; one repository was measured, so parallel per-repository search was
not tried and nothing here says whether it would help a workspace of many
repositories.

## Decisions

1. **A snippet looks up its file** (`SearchStore::current_file`, one row by
   repository and path) instead of listing the repository twice (File nodes)
   or once (symbols) to compare a hash. Same row, same order of checks.
2. **File traces from a compile read only their rows.** The compile tells
   each backend which files it will trace next
   (`DependencyTrace::prepare_file_traces`, a hint with a no-op default).
   The native backend then reads, in one query, the rows of those files and
   the relative imports that can name them (the lookup one-step impact has
   used since Phase 28), resolves them against the files they can name, and
   answers depth-1 traces from that graph. Python and Go files (resolved
   against the whole file set), a missing snapshot, and any depth above 1
   still read the whole repository. Tests compare every file of the
   existing narrow-impact fixtures and eight generated trees, in all three
   directions and three limits, with the full graph.
3. **The sync's `git status` serves the freshness labels once**
   (`GitInspector::sharing_status`; `GitCli` reuses a status for one further
   call, only if it is under a second old). It is the mechanism of ADR 0041
   with an age bound, used for one compile only, so the long-running MCP
   server never keeps a status between queries. A change made between the two
   looks is seen by the next query, as with the edit hook. A refresh that
   takes over a second means the second look runs Git again.

## Results

Packets are identical: the rendered Markdown and JSON (minus packet id,
creation time and snapshot ids) of six tasks on the 100,000-file workspace,
clean and with eight files modified, and ten tasks on this repository's own
clone. The real clone is Rust and its packets hold no import expansions, so
the generated trees and unit tests carry the evidence for decision 2.

Cumulative wall time of one compile at 100,000 files (single query, clean):
1.45 s → 0.77 s (decision 1) → 0.48 s (decision 2) → 0.37 s (decision 3).

Benchmark (`scripts/scale-benchmark.py`, two runs per arm, in both orders;
[report](../performance/scale-2026-12-09.md)): at 100,000 files compile p50
clean 1,643–1,704 → 384–386 ms and dirty 2,093–2,175 → 843–845 ms; at
10,000 files 200–204 → 72–73 ms and 263–269 → 135–136 ms. No other metric
moved beyond run-to-run noise (search, hooks, index, database size).

## Not done

- Dirty compile still costs ~460 ms more than clean at 100,000 files: the
  query-time refresh (Phase 34d).
- Full-text queries (~140 ms) and the whole-task content search, run again
  per task term for coverage, were not changed.
- The same status sharing would apply to `search` and the other query
  commands (~100 ms of their ~260 ms at 100,000 files); not built here.
- Python and Go repositories keep building the whole graph for traces.
