# 42P9: Share Go import rows across their fan-out edges

Status: **proposed** (the user approves). Models: **architect** design (this note, 2026-12-21); **Sonnet** `implementer`; **Sonnet**
`reviewer`; **Haiku** `clerk` times. Size **S**. Migration: **none**. ADR: none unless kept (then a short ADR with the timing). Security
review: **not needed** (no SQL, no I/O, no new input). Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first. Opened by
the [42P4 Part 1 ruling](42P4-half-narrow.md#architect-ruling-on-part-1-go-2026-12-21).

## Why (evidence)
On the Terraform `.go` after-edit hook (instrumented post-42P2 build, 90 samples, 2 runs;
[report](../../performance/phase42p4-half-narrow-2026-12-21.md), step 7), the hook p50 was 143.3 / 142.2 ms. `build_graph` took 38.04 /
37.95 ms (26.5% / 26.7%). Of that, `graph.resolve` (the row loop) took 36.80 / 36.77 ms and `graph.go_modules` 0.94 / 0.93 ms.
`COUNT graph.resolve_edges` = 126,827.

Where the time goes (`crates/barnhouse-knowledge/src/native/graph.rs`, `build_graph`, and `resolve.rs`, `resolve_go`):
- `resolve_go` returns `GoTarget::Files(files)` through `let lookup = |dir: String| packages.get(&dir).cloned();`. This allocates one
  `String` per target file. These strings become `Target::File`, so they are needed.
- For each target: `graph.incoming.entry(path.clone()).or_default().push((row.path.clone(), row.clone()))` and
  `graph.outgoing.entry(row.path.clone()).or_default().push((target, row.clone()))`. Each `ImportRow` clone allocates `path`,
  `specifier` and `bindings` (with their strings), and each `entry(...clone())` allocates a key even when the key already exists.

That is about 10 allocations per edge. Most of them repeat the same row once for every file of the target package.

## The change (architect's choice)
Options: (a) **shared rows** (chosen). (b) Package-level edges expanded lazily, rejected: every consumer (`traverse`, `importers`,
`build_calls_for`, `import_step`, tests) would have to expand them and reproduce today's insertion order, so more code and more identity
risk. (c) Restrict the graph to the edited file's neighbourhood, rejected: it would be a new narrow path, while the graph is cached
whole and shared with `call_index` and `importers`, and `import_needles` deliberately returns `None` for Go.

What (a) changes, in `graph.rs` only, apart from type adaptations:
1. `ImportGraph.outgoing: BTreeMap<String, Vec<(Target, Rc<ImportRow>)>>` and
   `incoming: BTreeMap<String, Vec<(String, Rc<ImportRow>)>>`. The domain `ImportRow` does not change. `Rc` matches the existing
   `Rc<ImportGraph>` cache (single-threaded).
2. In the row loop, wrap each row once (`let row = Rc::new(row)`) and push `Rc::clone(&row)` for every edge, on the Go and the
   non-Go branch alike.
3. Go branch: look up the importer's `outgoing` vector **once per row** (not one `entry(row.path.clone())` per target). For `incoming`,
   allocate the key only when it is absent (`get_mut`, then `insert`). Keep the push order exactly as it is today, target by target.
4. Consumers (`native.rs` `importers` / `build_calls_for`, `traverse.rs`, `native_tests.rs`) adapt by deref only. No logic change.

**Not in scope** (the implementer must not decide; any of these goes back to the architect): changing `resolve_go`'s signature or
`GoTarget`; `Rc<str>` targets; dropping the importer `String` from `incoming`; memoising resolution; any cap, filter or neighbourhood
logic; touching the Python split loop beyond the shared-row wrap; new SQL.

## Must not change
Hook text and its delivery fingerprints, the order of every `outgoing` / `incoming` vector, limits (`MAX_DEPENDENTS`, trace limits), the
caches (`graph_cache` still holds the whole graph, `call_cache` unchanged), and freshness (the same current-snapshot rows, ADR 0034).

## Tests that prove identity (two commits)
1. **Commit 1, goldens on unchanged code** ("Add import-graph goldens (42P9)"). In `native_tests.rs`, a full graph dump: every key and
   every edge in order, with `Debug` of the **whole** row (`specifier`, `kind`, `type_only`, `line`, `bindings`), not only
   `specifier`/`line` like the existing `show`. Dumps cover:
   (a) the existing nested-module Go fixture;
   (b) a new Go fixture with a package of ≥ 3 files imported by ≥ 2 files, an aliased import, a dot import, a blank import, an external
   import and a `_test.go` file;
   (c) `NARROW_FILES` (TS);
   (d) the 42P4 Django-like Python fixture.
   Also check in, as golden strings, the `serde_json` of `importers()`, `trace` (both directions, depth 2) and `analyze_impact` (depth 1,
   narrowing on and off, for every Go symbol of (b) as a single target and for one file+symbols target), plus the after-edit hook text
   for one Go file edit in (b). All must be green on unchanged code.
2. **Commit 2, the change** ("Share import rows across fan-out edges (42P9)"). The golden files and strings are byte-identical:
   `git diff <c1> <c2> -- <golden paths>` must be empty, and the reviewer checks it.
3. **Fresh == incremental:** golden (b) is also produced on an incrementally updated index (edit two Go files, reindex) and equals the
   fresh one.
4. Existing Go/Python/TS `impact`, `trace` and `importers` tests stay unchanged and green. Full gate plus
   `cargo test -p barnhouse-cli --locked --test concurrency -- --test-threads=1`.

## Timing (clerk, timing lane, under the amended protocol of the 42P4 ruling)
**BEFORE** = `just before-binary <merge-base on main>`, **AFTER** = the branch head. Plain binaries; `just same-binary` must say
"different binaries", and both sha256 values are recorded. Clones: the pinned Terraform `ff79b3b490ca06ec4acc0003212f46a0e89c9008` and
Django `56b3b1bf02099ec86c6a4ef7ed17dd674689cedd`, full clones, SHAs checked. **Load gate:** start each run only when the 1-min load is
≤ 3.0. Record it, and wait if it is higher (Part 1 ran at 6.7).
- **Arm B (primary), Terraform `.go`, separate-arm hooks:** 3 runs per binary in the order BEFORE AFTER AFTER BEFORE BEFORE AFTER,
  `caffeinate -is python3 -I -B scripts/scale-benchmark.py --barnhouse <bin> --out <f>.json --sizes '' --repo <terraform>
  --edit-ext .go --git-state refreshed --samples 90`.
- **Arm A (guard), Django `.py`:** the same flags and order. The Python and TS rows take the shared-row wrap too.
- **Arm G (guard, paired):** `paired-bench.py --barnhouse BEFORE --barnhouse AFTER --repo <terraform> --target <go file>
  --impact go=<PATH#QUALIFIED> --samples 40 --warmup 5 --runs 5 --control search --floor-pct 2`. This exercises the full call index on
  the Go graph, which the comment edit never reaches. Before timing, the clerk picks and records an exported Go function with exactly
  one definition and ≥ 1 caller in another package, and checks that `impact … --json` succeeds on both binaries. `trace` and
  `context_compile` are diagnostics and must give identical outputs.
- TS is **not timed** (it gets the same one-clone-saved-per-row change as Python). Report it as unmeasured.
- Optional diagnostic after the verdict: `go-graph.patch` applied to AFTER, 1 Terraform `--profile` run, to report `graph.resolve`. It
  never decides anything.

## Decision rule (written 2026-12-21, before any measurement)
mB and mA are the means of the per-run `after_edit` p50s, and S_B = max−min of the BEFORE p50s, per repository.
- **Arm B keeps** iff mB − mA > max(S_B, 1.2 ms, 5% × mB), which is ≈ 7 ms at 140 ms. **Escalate** (no rerun) if
  3.3% × mB ≤ mB − mA < 5% × mB. Otherwise **fails**.
- **Upper-bound sanity check:** the expected saving is ≤ 36.8 ms (`graph.resolve`, ≈ 26% of the hook). The estimate is 10–18 ms
  (**unmeasured**). If mB − mA > 36.8 ms + S_B, the run is **invalid**: call the architect. Something other than this change moved.
- **Arm A fails** iff mA − mB > max(S_B, 2% × mB). **Arm G fails** iff the paired verdict is `worsens` at floor 2%.
- **Gates (invalid, no verdict, call the architect, no rerun first):** a repository's BEFORE or AFTER p50s range over more than 20% of
  their median; `after_edit.with_output` or `pre_edit.with_output` is not constant across a repository's 6 runs; `stderr_count` ≠ 0;
  a clone SHA mismatches; the paired control check fails or outputs differ; a run started above the load gate.
- **KEEP** iff arm B keeps, arms A and G do not fail, and tests 1–4 are green. **DROP** (revert commit 2, keep the goldens of commit 1)
  if any fails outside the escalation band.

## Files owned
`crates/barnhouse-knowledge/src/native/graph.rs`, `crates/barnhouse-knowledge/src/native.rs` and
`crates/barnhouse-knowledge/src/native/traverse.rs` (deref adaptations only), and `crates/barnhouse-knowledge/src/native_tests.rs`.
**Not** `resolve.rs`, not the domain crate, not the store. Add `changelog.d/42P9.md` only if kept.

## Uncertain
The size of the saving (allocation count is a proxy, not a time). The cost of dropping the cached graph at process exit is in no span;
the hook total includes it. Go edits that change a function (the full Go call index) are covered only by arm G's `impact` command, not by
a hook arm.

## Architect ruling (2026-12-24, arm G)
**No re-run. Arm G is not tripped.** The rule fails arm G only on a `worsens` verdict. In `scripts/paired-bench.py`
`paired_stats`, `worsens` requires `slower == len(d)`, so all 5 runs must be slower. Runs 1 and 2 both started inside the load gate
(2.77, 2.84), and in both AFTER is faster on `impact_go` (−35.7, −38.4 ms) and on `trace` (−34.7 ms). That leaves at most 3 of 5 runs
that could be slower, so `worsens` cannot happen whatever runs 3–5 show. This applies the written rule and does not loosen it. Run 3
(start load 3.9) is **excluded** as a gate breach, and the ruling does not depend on it. The other gates hold on the valid runs: outputs
are identical across binaries, and the `search` control is flat (d = 0.00, +0.17 ms) and not all one sign.

Limits: arm G has no paired statistic, so do **not** claim that Go `impact` improved. Report it as "guard not tripped (2 valid runs of 5;
improvement unmeasured)". KEEP still requires tests 1–4 to be green, and the timing report does not cover them. Then KEEP is decided by
arm B (+33.37 ms > 7.55) and arms A and G.
