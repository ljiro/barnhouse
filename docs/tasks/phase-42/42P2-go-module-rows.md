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

## Architect ruling on the timing (2026-12-20)
**Verdict: inconclusive. No decision yet. Re-run once under the protocol below. The re-run is final.** The rule and its metrics stay
exactly as written above.

*Evidence.* Terraform at `ff79b3b`. BEFORE is `249f20c` (sha256 `577702a7…`) and AFTER is `8a2cf00` (`29259068…`), 3 runs per arm in the
order B A A B B A. If the rule were applied literally, `trace` improved by 82.9 ms (−33.3%) against a before-spread of 123.5 ms, and
trace-bench `context compile` improved by 82.9 ms (−32.2%) against a spread of 124.2 ms. Neither metric clears its spread, so the literal
answer is DROP. The before arm is bimodal, though: per-run p50s fall near 175 ms or near 290 ms. 42P3 found the same bimodality without
42P2 involved (`docs/performance/phase42p3-search-timing-2026-12-20.md`). So the spread measures the instrument, not the code. Neither
DROP nor KEEP can be called on these numbers. The scale-benchmark clean `search` (+55.5%) and `context compile` (+7.0%) are just as
noise-dominated, so they cannot count as "worsens" either.

*The hook figure does not decide this.* The after-edit hook p50 fell from 175.3 to 142.1 ms (−18.9%). Both spreads are tight (6.8 and
1.8 ms), and the hook directly measures `build_graph`, the step this task targets. The rule names `trace` and `context compile` only.
Swapping in a better-looking metric after seeing the numbers would loosen the rule. Record the hook figure as supporting evidence only.
The figure also refutes the premise note above ("saves nothing on the hook path until 42P4"), which is worth stating in 42P4's notes.

*Why warm-up alone will not fix it.* trace-bench already warms up before sampling and is still bimodal (277.9, 173.0, 296.5 ms). Each
whole run lands in one mode, so the cause is machine state that lasts for a run: load, core placement or thermal state, or Spotlight/IO
work on a fresh clone. It is not a cold cache. The hooks run late in each scenario and are stable. The cure is pairing. Both binaries
must see the same machine state.

*Protocol (42P2 re-run, 42P4's rule, 42Q4's Git-port check):*
1. **Paired alternation inside one run** whenever the two arms share a schema (no migration between them, as here). Use one clone,
   indexed once by BEFORE. Check that AFTER's `trace` output on it is byte-identical. Then alternate B, A, B, A per sample, 40 samples per
   binary per run, for `trace … --depth 3 --json`, `context compile` and `search`. When a migration separates the arms, use separate
   workspaces in ABBA order instead.
2. **5 runs per arm**, under `caffeinate -is`, with nothing else building or benchmarking. Log `sysctl -n vm.loadavg` at the start of
   each run.
3. **Untimed warm-up** of 5 calls per command per binary after `index` and before sampling.
4. **Decision:** apply the original rule unchanged to the per-run p50s. Spread is max−min of the 5 BEFORE per-run p50s. Also report the
   median per-sample A/B ratio as a diagnostic, not as a criterion.
5. **Validity gate (written now):** if the BEFORE per-run p50s still range over more than 20% of their median, the run is
   noise-dominated. For 42P2 that means **DROP** (the rule's default). For later tasks, stop and call the architect before any further
   run.
6. Hooks mutate the repository, so they stay as separate-arm runs. They are already stable.

*Tooling.* Items 2, 3 and 5 change only the clerk's procedure. Items 1 and 3 need a script change: promote the scratch `trace-bench.py`
into `scripts/` with a repeatable `--barnhouse`, per-sample alternation and warm-up. In `scripts/scale-benchmark.py`, add the same
warm-up and alternation to `queries()` (it runs straight after `index` with no warm-up today). This is a separate small implementer
task. It must land before 42P4 is timed.

*Board wording for now:* `42P2 — timing inconclusive (before arm bimodal, spread 123 ms > effect 83 ms); hook −18.9% recorded, not
decisive; re-run under the paired protocol; that result is final, DROP if still noise-dominated.`
