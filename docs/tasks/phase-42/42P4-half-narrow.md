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

## Architect ruling on the timing protocol (2026-12-21)
Written before any 42P4 measurement. It maps Part 3 onto `docs/performance/README.md` items 1–6 and replaces Part 3's "2 runs each",
"30 runs" and the instrumented after-run. Thresholds stay as written, except two openly marked tightenings (steps 3 and 6). Names:
**BEFORE** = `fca1284`, **AFTER** = `e012767`. Arms A–D are the brief's arms; they are not the binaries.

**Deviation accepted.** `half_narrow` takes the half path only when every key **and** every candidate call is Python
(`traverse.rs`: `keys.iter().any(|k| !is_python(&k.path))` and `calls.iter().any(|c| !is_python(&c.path))` → `None`). This is narrower
than the design (TS keys with Python callers no longer get it), but it only falls back to the full index, so identity holds. Its cost: a
Python key whose bare name is also called from a `.js` file pays the named read **and** the full build. Django has JS, so step 4 times
that case.

1. **Binaries.** `just before-binary fca1284 $SCRATCH/bin/bh-before` and `just before-binary e012767 $SCRATCH/bin/bh-after` (`$SCRATCH` =
   the session scratchpad). Then `just same-binary` on the two. It must say "different binaries". Record both sha256 values in the report.
2. **Clones** (full clones, not blobless). Put each in its own empty directory under `$SCRATCH/bench-cache/`. Run
   `git clone https://github.com/django/django.git $SCRATCH/bench-cache/django`, then in that directory (shell `workdir`, never `git -C`)
   `git checkout --detach 56b3b1bf02099ec86c6a4ef7ed17dd674689cedd`. Do the same for `https://github.com/hashicorp/terraform.git` →
   `$SCRATCH/bench-cache/terraform`, `ff79b3b490ca06ec4acc0003212f46a0e89c9008`. Check `git rev-parse HEAD` in each against these SHAs.
   If either check fails, stop.
3. **Hooks, arms A and B (separate-arm, item 6).** Use 3 runs per binary per repository, in the order BEFORE AFTER AFTER BEFORE BEFORE
   AFTER, all under `caffeinate -is` with nothing else running:
   `python3 -I -B scripts/scale-benchmark.py --barnhouse <bin> --out <file>.json --sizes '' --repo <clone> --edit-ext <ext>
   --git-state refreshed --samples 90`. Arm A: Django, `.py`. Arm B: Terraform, `.go`. Do all 6 Django runs, then all 6 Terraform runs.
   Per repository, take each binary's 3 per-run `after_edit` p50s. mB and mA are their means, and S_B = max−min of the BEFORE p50s.
   - **Arm A keeps** iff mB − mA > max(S_B, 1.2 ms, 5% × mB). **Escalate** (no rerun) if 3.3% × mB ≤ mB − mA < 5% × mB. Anything else
     **fails** arm A.
   - **Arm B fails** iff mA − mB > max(S_B, 2% × mB). (Arm B does not reach the call index: a `.go` comment edit changes no symbol.
     It is a guard on the shared path, not a test of the half path.)
   - **Gate (tightened, openly):** a repository's run is invalid if the BEFORE **or** the AFTER per-run p50s range over more than 20% of
     their median. Item 6 gates only one arm. Here the keep claim rests on the AFTER runs, and a two-mode AFTER (see item 1's 175/290 ms)
     could fake a 5% gain.
   - **Hook output:** `after_edit.with_output` and `pre_edit.with_output` must each be constant across the 6 runs of a repository
     (each field equal to itself in every run, not to the other field; wording amended 2026-12-21, meaning unchanged), and
     `stderr_count` must be 0 in all of them. (The files are picked deterministically by `spread`, so the counts are comparable.) If not,
     the run is invalid. This checks only that each hook produced output. Byte identity of the text rests on tests 1–4 (differential
     `analyze_impact`), which must be green on `e012767` before timing. The timing does not prove it.
4. **`impact`, arms C and D (paired, items 1, 4 and 5).** Both binaries share schema 0021+, so use `paired-bench.py`. **Tooling (an
   implementer, its own commit before timing, "Add --impact to paired-bench (42P4 timing ruling)"):** add a repeatable option `--impact
   LABEL=PATH#QUALIFIED`, where LABEL matches `[a-z0-9_]+` and is unique, and the value contains `#`. Each option adds a command
   `impact_<LABEL>` = `[binary, "impact", f"app:{spec}", "--depth", "1", "--json"]` to `commands()`. It goes through the existing
   self-identity, cross-binary identity, warm-up, alternation, `paired_stats` and `summary.json`, with no special case. `--control` still
   accepts only the four built-in names. The existing four commands' argv stay byte-identical. `--selftest` gains a parse check of one
   `--impact` value and must pass. If `impact … --json` errors on the shared workspace (for example "not defined"), stop and call the
   architect.
   - **Arm D symbol (clerk, before any timing, recorded in the report):** a Django function or method `NAME` that meets all of these.
     `git grep -nw "def NAME"` shows exactly one definition, in a `.py` file. `git grep -nw "NAME("` shows 1–3 call sites, all in `.py`
     files. `git grep -lw NAME -- '*.js'` is empty. Record the command outputs.
   - **Arm C classification (diagnostic, recorded before timing):** the output of `git grep -lE '\.get\(' -- '*.js' | wc -l`. If it is
     nonzero, arm C is the mixed-caller fallback case: expect the full path plus a wasted named read. If it is zero, also add a third
     command `--impact mixed=<PATH#QUALIFIED>`: a Python function with a single definition whose bare name is also called in a Django
     `.js` file (chosen the same way as arm D and recorded). Judge it like C and D. This adds a guard arm. It only tightens the rule.
   - **Run:** `caffeinate -is python3 -I -B scripts/paired-bench.py --barnhouse bh-before --barnhouse bh-after --repo
     $SCRATCH/bench-cache/django --target django/db/models/query.py --impact common=django/db/models/query.py#QuerySet.get --impact
     rare=<arm D spec> --samples 40 --warmup 5 --runs 5 --control search --floor-pct 2 --out <dir>`.
   - **Control: `search`**, the item-5 default. Neither path of the change is in search. It spawns Git and reads SQLite like `impact`
     does (the full path, `fallback`/C, may run Git; the half path runs none). This matters only within one binary, because both binaries
     take the same path for the same command. `memory_search` is a diagnostic here.
   - **Arms C, D (and `mixed`) fail** iff the verdict is `worsens` at floor 2%: all 5 d_r > 0, D > S, D > 2% × M. As in 42Q4, this
     equals rule (2)'s "no more than spread and 2%". `improves` is reported and not required. `trace` and `context_compile` are
     diagnostics only, but their outputs must still be identical, because the control check needs every command identical.
5. **Instrumented after-run of A: dropped from the gate.** It explained time and never decided anything. It is folded into step 7
   (same rebased patch), so no separate rebase is done for it. Until then the report says "attribution: unmeasured".
6. **Verdict.** **KEEP** iff all of these hold: arm A keeps (step 3), arm B does not fail (step 3), C, D (and `mixed`) do not fail
   (step 4), and tests 1–6 are green on `e012767`. **DROP** (revert `e012767` alone, delete the code) if any of them fails, except in
   the escalation band of step 3. **Invalid, giving no verdict, stop and call the architect with the numbers, no rerun first:** the
   paired control check FAILs; any command's outputs differ, or a self-difference falls outside the allow-listed masks; paired-bench exits
   2; a hook gate trips (20% range, `with_output` mismatch, stderr) or a clone SHA does not match. The clerk reports to the orchestrator,
   and the orchestrator calls the architect.
7. **Part 1 (Go `build_graph` after 42P2).** This is a separate step after step 6's verdict is recorded. It is not conditional on arm B,
   because arm B's comment edit cannot show the split and the Go path is the same in both binaries. Run it next in the timing lane,
   because Part 1 is a precondition for any Go task. **Implementer:** in a scratch worktree off current `main` (record the commit), apply
   `docs/performance/results/phase42p1/hook-breakdown.patch` and resolve conflicts by hand (42P2 and 42P4 moved code). Add a span
   `graph.go_modules` around the `current_go_modules` call and a span `graph.resolve` around the import-row loop in `graph_reading`. Write
   the edge count as a stderr line `COUNT\tgraph.resolve_edges\t<n>`, never as `PROF`. Extend `scale-benchmark.py`'s `profile_lines` so
   that it collects `COUNT\t` lines separately (mean per label under `*_profile.counts`) and keeps them out of `stderr_count`. Commit the
   script change. Save the rebased patch as `docs/performance/results/phase42p4/go-graph.patch`. Build with `CARGO_TARGET_DIR` in the
   worktree and record the sha256. **Clerk:** Terraform `--edit-ext .go --git-state refreshed --samples 90 --profile`, 2 runs. Then 1
   Django `.py` run with the same flags (step 5's attribution, diagnostic). Apply Part 1's Go rule as written (≥30% / 20–30% / <20%).

**Uncertain:** whether `get` in Django takes the fallback (step 4 classifies it by grep, which approximates the parser's callee
extraction). The time of the named read on the fallback is unmeasured until arm C runs. TS/JS keys are now always on the full path. That
is not a regression against `fca1284`, but the design's TS benefit is unclaimed.

## Architect ruling on Part 1 (Go), 2026-12-21
**Decision: open a Go task, `42P9-go-import-fanout.md`, status `proposed`. No idle repeat is needed before the user approves it.**
The fix is to share import rows instead of cloning them per edge. Its identity follows from how it is built, it is small, and it has a
drop rule written now. The clerk's `with_output` reading is the intended one, and step 3's wording is amended to match.

1. **Go task: yes.** The share is 26.5% / 26.7% (band 20–30%). `graph.resolve` is 36.8 ms of a 142–143 ms hook, and `graph.go_modules`
   is 0.9 ms, so 42P2 already did its part. The remaining cost is allocation, visible in `build_graph` (`graph.rs`). `resolve_go`'s
   `lookup` returns `packages.get(&dir).cloned()`, which allocates one `String` per target file. Then each target does
   `.incoming.entry(path.clone())…push((row.path.clone(), row.clone()))` and `.outgoing.entry(row.path.clone())…push((target,
   row.clone()))`. That is about 10 allocations per edge, times 126,827 edges. Of the three options, **shared rows (`Rc<ImportRow>`) plus
   one `outgoing` lookup per row** was chosen. Package-level edges expanded lazily would change the meaning for every consumer
   (`traverse`, `importers`, `build_calls_for`, `import_step`), which would then have to rebuild the insertion order. A Go neighbourhood
   restriction is a new narrow path: the graph is cached whole and shared with `call_index` and `importers`, and `import_needles` is
   `None` for Go for a good reason. Both cost more and carry more identity risk. The brief has the tests, the arms and the rule.
2. **Idle repeat: not required.** The two runs agree to 0.1 ms on `build_graph`. On the hook total, 42P4's own arm B BEFORE runs
   (load ≤ 2.1, plain binary) gave 139.9–140.5 ms, against 142.2–143.3 ms for the instrumented build at load 6.7: about 2% higher, and
   that includes the profiling overhead. Suppose the whole ~3 ms difference had landed in `build_graph`. The share would then be
   35/140 = 25%, still inside the band. The ruling rests on the identified per-edge allocation cost, not on the 30% line. 42P9's BEFORE
   runs are taken idle, under a load gate, and they serve as the repeat.
3. **`with_output`:** yes, "each field constant across the 6 runs of a repository" is the intended reading. Pre equal to after was never
   meant, because the pre-edit hook prints nothing for these edits. Step 3's sentence was amended in place, with the same meaning.

**Uncertain:** the `Rc` saving is **unmeasured**. The estimate is 2 of ~10 allocations left per edge, about 10–18 ms off
`graph.resolve`. The cost of dropping the cached graph at exit is not in any span. Go call-index edits (symbol changes) are still
unmeasured.
