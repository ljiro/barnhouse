# 42P4 — Half-narrow Python impact queries (whole import graph, named calls and symbols)

Models: **architect** design (this note, 2026-12-20); **Sonnet** `implementer`; **Sonnet** `reviewer`; **Haiku** `clerk` times.
Size **M**. Migration: **none**. ADR: none unless kept (then a short ADR with the timing). Security review: **not needed** (no new SQL;
see "Files owned"). Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first. Opened by 42P1's rule
([report](../../performance/phase42p1-hook-breakdown-2026-12-20.md)): the call-index build is 57.7% of Django's after-edit hook p50.

## Why (evidence)
Django `.py`, after-edit hook p50 294.5 ms (two runs within 1.2 ms): `call_index.read_symbols` 52.0 + `read_calls` 80.2 +
`build_calls` 37.7 = **169.9 ms**; `build_graph` 13.1; `graph.read_files_imports` 10.4; `refresh` 72.8; `impact.narrow` 0.0.
The hook asks for depth-1 impact of the file plus its changed symbols (`edit_context.rs`: `.impact_unlabelled(layout, &targets, 1,
MAX_DEPENDENTS, cancel)`). `narrow` gives up at once for Python (`graph.rs`, `import_needles`: `if is_python(path) || is_go(path) ||
stem.is_empty() { return None; }`), so `analyze_impact` calls `call_index`, which reads **every** symbol and call (`current_symbols`,
`current_calls`, no name filter) to answer "who calls these few names".

**Benchmark caveat.** `scripts/scale-benchmark.py` appends `bh_scale_{n} = {n}` to a `.py` file, so the only changed symbol is a new
variable nobody calls: the named reads return ~0 calls and ~1 symbol. The Django number is therefore close to the **best case**. Edits to
commonly called names (`get`, `save`) read more rows; that cost is covered by the extra timing arms below, not by the hook run.

## Part 1 — Go: why there is no call index in the Terraform hook, and what must be measured first
- **No call index:** for non-TS/Python files the benchmark appends a comment (`// bh scale {n}`). `changed_symbols` (`edit_context.rs`)
  only lists definitions whose hash changed, so it is empty, `analyze_impact` gets a file target only, and `call_index` is never reached.
  Real Go edits that change a function **do** build the full call index; that cost is **unmeasured**.
- **What the 71 ms was:** the 42P1 binary is `6e0da97`, which is **older** than 42P2 (`8a2cf00`, "Read only go.mod module rows"). In that
  binary `build_graph` loaded every symbol of the repository to keep the `go.mod` rows. After 42P2, `build_graph` on the hook path
  (`graph()` → `graph_reading(repository, &mut None)`) calls `current_go_modules` and then does pure CPU work: the Python split loop (none
  for Go), grouping `.go` paths into `go_packages`, and per import row `resolve_go`, which fans one row out to **every file of the target
  package**, cloning the `ImportRow` twice per file (`incoming` and `outgoing`). How the remainder splits is unknown.
- **Must be measured before any Go work** (clerk, timing lane, separate from 42P4's timing): rebase the 42P1 patch onto current `main`,
  add spans `graph.go_modules` (the query), `graph.resolve` (the row loop) and an edge count printed under a label that `profile_lines`
  does **not** read as ms (the 39a `discover.filter_calls` pitfall). Terraform `--edit-ext .go --git-state refreshed --samples 90`, 2 runs.
- **Rule for Go (written before measuring):** if post-42P2 `build_graph` is **≥ 30%** of the Terraform hook p50, the architect writes a
  separate Go task (likely the fan-out clones); if 20–30%, escalate with the numbers; below 20%, record and close. **42P4 does not touch
  Go**: the half-narrow path falls back to the full index whenever a target or a candidate call is in a `.go` file (below).

## Part 2 — Python design: half-narrow
### What the traversal needs (read from `calls.rs`)
At depth 1, `call_trace` calls only `index.incoming(to)` for each start key. `incoming` takes the calls with
`callee == last '.' segment of to.qualified` (`by_callee`) and keeps those whose `resolve(call)` equals `to`. For a call `c` with callee
`N`, `resolve` reads **only**:
1. `bindings[c.path]` and `stars[c.path]` — built from the import graph (kept whole, so identical);
2. `defs` at `(file, q)` where `q`'s last segment is `N` (`key(path, name)`, `self/cls` → `Class.N`, module/package receiver → `N`,
   class binding → `Class.N`, unbound receiver → `receiver.N`, Go `T.N`) — **or** `q = imported` of a `Binding::Symbol` whose local name
   is `N` in `c.path` (`from x import foo as N` probes `key(x, "foo")`);
3. `by_name[N]` — the "only callable definition with that name" rule (rule 5): it needs **all** callable symbols named `N`.

If the half index answers each of these probes like the full index, every branch of `resolve` is taken identically, so the matched calls,
their order (both queries `ORDER BY f.path, c.line, c.id`, so the named rows are a subsequence) and the `Strength` are identical. Call
indices `i` differ but only feed `seen_calls`, never the output. A name-keyed lookup is therefore **complete for depth 1**: unresolved,
qualified (`self.repo.find_page`: callee `find_page`, receiver dotted → `Some(_) => None` → rule 5 on `by_name`) and dynamic calls go
through the same probes. Depth > 1 is not complete (the frontier's callers need other names): it keeps the full index.

### The design (architect's choice)
Options considered: (a) lazy named reads per traversal step — needed only for depth > 1, which the hook never asks; rejected (cost
without a measured user). (b) pre-select by names reachable from the edited file's symbols — that is (c) at depth 1. **(c) chosen:** one
named read per query, depth 1 only.

New `fn half_narrow(&self, repository, keys) -> BackendResult<Option<(Rc<ImportGraph>, Rc<CallIndex>)>>` in `native/traverse.rs`, tried
in `analyze_impact` when `narrowing && depth == 1` and `narrow` returned `None` (so TS keeps its existing path; TS repos with Python
callers, which `narrow` rejects, also get it):
1. `keys` empty, or any key path `is_go` → `None`.
2. `names` = last `.` segment of each key (exactly as `narrow`); `calls = current_calls_named(names)`; any call path `is_go` → `None`.
3. `graph = self.graph(repository)` — the **whole** graph, cached in `graph_cache` and reused by the file traversal.
4. `wanted = names ∪ { b.imported : row ∈ graph.outgoing[c.path] for each distinct caller path, b ∈ row.bindings, b.local ∈ names,
   b.imported != "*" }` (post-split rows, i.e. what `build_calls` sees).
5. `symbols = current_symbols_named(wanted)` (filters `y.name`; all kinds, so same-file variables that shadow are present).
6. `index = build_calls_for(&graph, &symbols, calls, Some(&caller_paths))`: `build_calls` gains an optional filter so bindings and stars
   are built only for caller files; with `None` it must stay byte-for-byte the current function (the full path calls it with `None`).
7. Any key not `defines`d → `None` (the full path then reports the same "not defined" error).
8. **Never** insert the half index into `call_cache` (it is partial); return it through the existing `narrow` map in `analyze_impact`.

### Invariant the design relies on
Probe (2) is found by `y.name` only if **every symbol's `name` equals the last `.` segment of its `qualified_name`**. Python builds
`qualified_name` as `prefix.name` (`parsers/src/python.rs`); TS/JS must be checked. A test asserts it for every parser fixture of
Python, TS and JS; if a language violates it, `half_narrow` returns `None` when a key or candidate call is in that language (escalate
before choosing a different fix).

### Tests that prove identity (all must pass before timing)
1. **Differential** (`native_tests.rs`): a Django-like fixture — packages with `__init__.py`, absolute and relative imports, `from pkg
   import submodule`, an alias `from x import foo as bar` where `bar` is also defined elsewhere, a star import, `self.`/`cls.` calls,
   `Class()` calls, `module.f()` calls, two functions with the same name (rule 5 ambiguity), a same-file variable named like an imported
   function, a dotted receiver, a TS file calling a Python-named function, and a Go package in the same repository. For **every** symbol
   as a single target, for sets of 2–3 targets, and for file+symbols as the hook sends them: `serde_json` of `analyze_impact(req, true)`
   equals `analyze_impact(req, false)` byte for byte.
2. **Branch taken:** a test proves the half path ran (e.g. `call_cache` empty after the query) — otherwise test 1 proves nothing.
3. **Fallbacks:** Go key, Go caller, unknown symbol (same error text as today), depth 2 → full index (`call_cache` populated).
4. **Fresh == incremental (ADR 0034):** test 1 repeated on an index updated incrementally (edit two files, reindex) equals the same on a
   fresh index.
5. **Name invariant** test (above). 6. Existing Python/TS/Go `impact` and `trace` tests unchanged and green; full gate + concurrency test.

## Part 3 — Expected savings and decision rule
- **Upper bound (not a promise):** the whole 169.9 ms (57.7%) if the named reads and the filtered `build_calls` cost ~0 on the benchmark's
  edit; the graph (23.5 ms) stays. Floor ≈ 125 ms hook p50. Common names: **unmeasured**.
- **Timing (clerk, timing lane):** before = a fresh build of the merge-base on `main` (do not reuse 42P1's `6e0da97` numbers; 42P2/42P3
  landed since); after = the branch. Plain binaries, sha256 recorded and compared. Arms, 2 runs each before and after:
  A. Django `--edit-ext .py --git-state refreshed --samples 90` (hook p50). B. Terraform `.go`, same flags.
  C. `barnhouse impact` depth 1 on Django `django/db/models/query.py#QuerySet.get` (common name), 30 runs. D. same on a rarely called
  Django function the clerk picks **before** timing and records. One instrumented after-run of A to show where the time went.
- **Decision rule (written 2026-12-20, before measuring):** **keep** iff (1) arm A's p50 improves by more than the before-runs' spread
  (1.2 ms in 42P1; use the new before-runs' spread if larger) **and** by ≥ 5%; (2) arms B, C, D each worsen by no more than their
  before-runs' spread and 2%; (3) tests 1–6 pass (byte-identical). Otherwise **drop** and delete the code. Near the threshold (A between
  3.3% and 5%): escalate with the numbers; do not rerun until it passes.

## Part 4 — Files owned, agents, constraints
- **Files:** `crates/barnhouse-knowledge/src/native/traverse.rs` (`half_narrow`), `crates/barnhouse-knowledge/src/native.rs`
  (`analyze_impact` order, `build_calls` optional filter), `crates/barnhouse-knowledge/src/native_tests.rs`, parser test files for the name
  invariant. **Not** `graph.rs`, **not** `search_store.rs`: `current_calls_named` / `current_symbols_named` exist, bind names through
  `json_each(?1)`, and are served by `idx_symbol_calls_callee` (migration 0021) and `idx_symbols_name` (0003). No migration.
  If the implementer finds a new store query necessary: **stop** and escalate (it would need security review and `EXPLAIN QUERY PLAN`).
- **Freshness:** unchanged (same current-snapshot rows). **Hook output:** unchanged (proved by test 1). **Migration:** none.
- **Architect decided:** depth-1 only; whole graph; `wanted` set as above; Go and invariant-violating languages fall back; no row cap;
  no caching in `call_cache`; `build_calls` filter with a `None` identity path; the tests; timing arms; decision rule.
- **Implementer must not decide:** adding caps or heuristics (e.g. `NARROW_CALLER_FILES`) to the half path; extending it to depth > 1 or
  Go; new SQL or indexes; caching the partial index; changing hook text, ordering or limits; relaxing a test to equality "modulo" anything;
  touching the decision rule. Any of these → back to the architect.
- **Done when:** gate green, board `committed`; clerk report `docs/performance/phase42p4-half-narrow-<date>.md`; rule applied; board
  `measured`; `changelog.d/42P4.md` only if kept.

## Uncertain
Common-name cost (arms C/D answer it); whether TS/JS satisfy the name invariant (test 5); the post-42P2 Go split (Part 1).
