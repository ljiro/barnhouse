# 42P2 — The Go graph reads only `go.mod` module rows

Model: **Sonnet** (`implementer`). Size S. Migration: none. ADR: none. Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why
To resolve Go imports, `crates/barnhouse-knowledge/src/native/graph.rs` loads **every symbol in the repository**, only to keep the `go.mod`
module rows:
```rust
if symbols.is_none() {
    *symbols = Some(self.store.current_symbols(repository).map_err(store_err)?);
}
for s in symbols.iter().flatten() {
    if s.kind == barnhouse_domain::SymbolKind::Module
        && (s.path == "go.mod" || s.path.ends_with("/go.mod"))
```
41d measured `build_graph` at 70 ms of Terraform's 173 ms hook.

## Premise check (first)
1. Find every other use of the `symbols` slot in the same function and its callers. If the call-index build **reuses** these loaded symbols
   (findings say it does), then a targeted query saves nothing on the hook path until 42P4. It still saves time for `trace` / file context /
   `context compile` paths that build the graph without the call index. Find which paths those are, and write it down.
2. Check that an index exists that serves "module symbols whose path ends in `go.mod`" for the current snapshot: read the migrations and
   `EXPLAIN QUERY PLAN` your query.

## Task
1. Add a `SearchStore` (or `IndexStore`) method, e.g. `current_go_modules(repository) -> Vec<(String /*path*/, String /*qualified*/)>`,
   with a default implementation that filters `current_symbols`, so fakes stay unchanged (the pattern in the handoff's learnings).
2. The SQLite implementation selects only `kind = module` rows of the current snapshot whose path is `go.mod` or ends in `/go.mod`.
3. `graph.rs` uses it when `symbols` is not already loaded. If it is already loaded, keep the filter, so nothing is read twice.

## Correctness bar
- A differential test: on a Go fixture with several modules (root `go.mod` plus nested ones), the import graph is equal before and after.
- `trace` and `impact` results stay byte-identical on the existing Go tests.
- Fresh == incremental (ADR 0034) still holds: the existing tests cover it, and they must pass unchanged.

## Timing
Orchestrator, in the timing lane together with 42P1 if possible: `trace` on a Terraform file and `context compile` on Terraform,
before/after, 2 runs each.
- Keep the change if either p50 improves by more than the before-runs' spread and 2%, and nothing worsens by more than that.
- Otherwise drop it. "Behaviour-neutral" is not enough reason to keep code.

## Done when
Gate green, board row `committed`, then `measured`. Add `changelog.d/42P2.md` only if kept.
