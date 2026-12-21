# ADR 0074: Half-narrow Python impact queries for the after-edit hook

- Status: accepted (2026-12-21), kept by the decision rule written before measuring (42P4 brief, Part 3, with the architect's timing ruling of 2026-12-21).
- Date: 2026-12-21
- Phase: 42 (task 42P4)

## Context

The after-edit hook asks for depth-1 impact of the edited file and its changed symbols. For Python the import-based `narrow` path gives up at
once, so `analyze_impact` built the complete call index: it read every symbol and every call of the repository to answer "who calls these few
names". 42P1 measured this as 57.7% of Django's hook p50 (`call_index.read_symbols` + `read_calls` + `build_calls` = 169.9 ms of 294.5 ms).

## Decision

At depth 1, when `narrow` returned nothing and every target and every candidate call is in a Python file, `half_narrow`
(`barnhouse-knowledge/src/native/traverse.rs`) reads only the calls whose callee is one of the target names and only the symbols whose name
is one of those names or an imported alias of one, builds bindings and stars only for the caller files, and answers from that partial index.
The whole import graph is still used. The partial index is never stored in `call_cache`. Depth greater than 1, Go, TypeScript and
JavaScript keys or callers, and any unknown target fall back to the full index, so the output is the same as before.

Why the answer is identical: at depth 1 the traversal asks only `incoming` for each key, and `resolve` reads only the caller's bindings and
stars, the definitions named like the callee, and the symbols named like the callee (rule 5). Those are exactly the rows `half_narrow` reads.
The differential test compares the serialised `analyze_impact` output with narrowing on and off, byte for byte, for every symbol alone,
for sets of two and three, and for file plus symbols, on a Django-like fixture and on an incrementally updated index (ADR 0034).

**Deviation from the design, kept.** TypeScript and JavaScript are excluded: the name rule (a symbol's `name` equals the last segment of its
qualified name) fails for a dotted `namespace A.B`. A Python name that a `.js` file also calls therefore pays the named read and then the
full build.

## Result (timing under the amended protocol; report `docs/performance/phase42p4-half-narrow-2026-12-21.md`)

| Arm | Before | After | Result |
|---|---|---|---|
| Django `.py` hook p50 (3 runs per arm) | 290.8 ms | 111.0 ms | −179.8 ms (−61.8%); the rule needed more than 14.5 ms |
| Terraform `.go` hook p50 | 140.1 ms | 139.0 ms | −1.1 ms, inside the 2.8 ms threshold |
| `impact` on `QuerySet.get` (a name that JS also calls; paired, 5 × 40) | — | +3.97 ms (+1.0%), 5 of 5 runs slower | below the 2% floor, not a failure; **a real small cost** |
| `impact` on `Query.resolve_lookup_value` (rarely called) | — | −179.4 ms (−43%) | improves |

The control (`search`) was flat and the outputs were identical.

## Consequences

- The benchmark's Django edit appends a variable nobody calls, which is close to the best case. Edits to commonly called names read more rows;
  only arm C (`get`) tested that, and it is not faster.
- The fallback for a Python name that JS also calls costs about 1% on that query. It is not mitigated.
- The hook text is unchanged. This was proved by the differential tests, not by the timing.
- Go is unchanged (separate measurement: 42P4 Part 1).
