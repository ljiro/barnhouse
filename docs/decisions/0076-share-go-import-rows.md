# ADR 0076: Share import rows across the edges of a Go import

- Status: accepted (2026-12-24), kept by the decision rule written before measuring (42P9 brief), with the architect's arm G ruling of 2026-12-24.
- Date: 2026-12-24
- Phase: 42 (task 42P9)

## Context

The 42P4 Part 1 instrumented build showed `build_graph` at 26.6% of the Terraform `.go` after-edit hook p50 (38 of 143 ms), almost all of it
in the row loop (`graph.resolve`, 36.8 ms for 126,827 edges). A Go import resolves to every file of the imported package, and the loop
cloned the whole `ImportRow` (`path`, `specifier`, `bindings`) twice per target file and allocated a map key per edge, about ten allocations
per edge, most repeating the same row.

## Decision

In `crates/barnhouse-knowledge/src/native/graph.rs`, `ImportGraph.outgoing` and `.incoming` hold `Rc<ImportRow>` (the graph is already shared
as `Rc<ImportGraph>`, single-threaded). Each row is wrapped once and the `Rc` is cloned for every edge, on the Go and non-Go branches alike
(Python and TypeScript rows share too). The Go branch looks up the importer's `outgoing` vector once per row and allocates an `incoming` key
only when it is new. Push order is unchanged, target by target. The domain `ImportRow`, `resolve_go`, `GoTarget`, the caches, the limits
and the store are untouched. Consumers adapt by deref. A Go row that resolves to no target still leaves no `outgoing` entry.

Why the output is identical: no value or order changes, only whether a row is owned or shared. This is proved by tests, not by the timing:
byte-identical golden dumps of the whole graph (every key and edge in order, `Debug` of the whole row) for the nested-module Go fixture, a
new Go fan-out fixture (a three-file package imported by several files, an aliased, a dot, a blank and an external import, `_test.go` files),
`NARROW_FILES` (TypeScript) and the Django-like Python fixture; the serialised `importers`, `trace` (both directions, depth 2) and
`analyze_impact` (depth 1, narrowing on and off, every Go symbol alone and file plus symbols); and the after-edit hook text for a Go edit.
The golden files were committed on unchanged code, and the change commit does not touch them. The fan-out goldens are also reproduced on an
incrementally updated index (ADR 0034).

**Deviations from the brief, kept.** The golden strings live in files, `crates/barnhouse-knowledge/goldens/` (graph, queries, impact) and
`crates/barnhouse-application/goldens/` (hook text), not inside `native_tests.rs`; `BARNHOUSE_UPDATE_GOLDENS=1` rewrites them. The goldens
commit also added `backend_version` to the strip list of the existing test `half_narrow_matches_on_an_incrementally_updated_index`; that test
passes without it, so the edit is not needed by this change (it only widens what the test ignores).

## Result (timing under the 42P4 protocol; report `docs/performance/phase42p9-go-import-fanout-2026-12-24.md`)

| Arm | Before | After | Result |
|---|---|---|---|
| B: Terraform `.go` hook p50 (3 runs per binary) | 151.07 ms | 117.70 ms | −33.37 ms (−22%); the rule needed more than 7.55 ms |
| A: Django `.py` hook p50 (guard) | 120.07 ms | 119.40 ms | −0.67 ms, guard not tripped |
| G: paired Go `impact` (guard) | — | — | guard not tripped (2 valid runs of 5; improvement unmeasured) |

Arm B's saving is below the 36.8 ms upper bound (`graph.resolve`). Outputs were identical across binaries and the `search` control was flat.

## Not measured

The TypeScript hook (it gets the same shared-row change; not timed by design); the `graph.resolve` span after the change (the optional
diagnostic was not run); whether Go `impact` itself got faster (arm G has no paired statistic: run 3 breached the load gate, runs 4 and 5
were not done); any benefit to an agent's task success; attribution of the 33 ms between fewer clones, fewer key allocations and the
earlier drop of the graph at exit. The binaries were built from the commits before the rebase onto `main`, so their commit ids differ from
the branch's.

## Consequences

- The Go hook is about a fifth faster on a large Go repository; Python and TypeScript are unchanged within noise.
- Graph consumers deref an `Rc`. A future threaded graph would need `Arc`.
