# Phase 40 — Agent ergonomics, lean output, hot paths, structure: task briefs

**Proposed 2026-12-14, not approved.** Do not start any task until the user
approves Phase 40 (or the task) explicitly. Roadmap:
[ROADMAP.md § Phase 40](../../architecture/ROADMAP.md#phase-40--agent-ergonomics-lean-output-hot-paths-structure).

Each brief is self-contained and written for a **Sonnet or Haiku** agent.
The orchestrator (main agent, usually Opus) assigns tasks, reviews each diff
against the code, cherry-picks in order, runs the full gate once on the
combined result, writes ADRs and reports, and pushes.

Line numbers in the briefs are from `c8fea25` and drift: **find code by the
quoted text (`grep -n`), not by line number.** Every gain in a brief is an
estimate from reading code; nothing has been measured yet.

## How to work (every task)

1. Read `CLAUDE.md` (repository root), then your brief, then the files it
   names. Nothing else is required.
2. Work in your own Git worktree and branch under the session scratchpad,
   with your own `CARGO_TARGET_DIR` (never share `target/`):
   ```sh
   git worktree add "$SCRATCH/wt-40x" -b phase-40x main
   export CARGO_TARGET_DIR="$SCRATCH/target-40x"
   export PATH=/opt/homebrew/opt/rustup/bin:$PATH
   ```
3. Code commit first ("Make …" / "Add …"), docs separately only if the
   brief asks. Never push, never force, never edit an applied migration.
4. Gate before reporting (all three must pass):
   ```sh
   cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
   ```
   Touching storage, hooks or indexing: also
   `cargo test -p barnhouse-cli --test concurrency` **3×** (one failure =
   a real bug, report it).
5. Update `CHANGELOG.md` (Unreleased) for anything a user or agent can see.
6. If the brief is wrong against the code, stop and say so in the report
   instead of improvising a bigger change.

## Hard rules (from CLAUDE.md; breaking one fails the task)

- Never modify source files of registered repositories; Git is read-only;
  no shell-string execution; no network listeners.
- Packets: output **above the footer stays byte-identical** across compiles
  of an unchanged index (prompt caching). No ids, times or counts that vary
  above the footer.
- Hooks: keep `scripts/edit-context-benchmark.py` co-change recall; delivery
  fingerprints never include volatile data (line numbers); untrusted text
  printed by hooks goes through `one_line`.
- MCP: `structuredContent` stays complete; terse text is for clients that
  get `structuredContent` (protocol 2025-06-18+), JSON text for older ones.
  **Test both eras** when changing results (`crates/barnhouse-mcp/src/tests.rs`
  has examples).
- Hot path: per-edit work stays O(1); no repository-wide scans inside write
  transactions. Read snapshot data at the snapshot's commit, never `HEAD`.
- Ranking/selection changes ship opt-in unless the pooled eval shows no
  change; never run the `*-frozen.json` sets (the orchestrator does, once).
- Schema change: a **new** numbered migration (next is `0021`), then
  `scripts/generate-db-fixture.sh 21`. Config change:
  `BARNHOUSE_UPDATE_SCHEMAS=1 cargo test -p barnhouse-config`.
- Never two migrations on parallel branches (only 40j has one).
- Timing benchmarks only on an idle machine (no other agent building),
  under `caffeinate -is`. Do not poll a running benchmark.
- Scratchpad only; never write to `/tmp`.

## Tasks

| Task | Title | Agent | Depends on | Files it owns (no parallel overlap) |
|---|---|---|---|---|
| [40a](40a-tool-names-in-text.md) | Name MCP tools in agent-facing text | Haiku | — | `edit_context.rs` (strings), `render.rs` (one line), `agent.rs`, `changes.rs`, stale wording sites, `tools.rs` (one description) |
| [40b](40b-actionable-errors.md) | Actionable errors and lenient list inputs | Sonnet | — | `native.rs` (one error), `knowledge.rs` errors, `args.rs`, application "not registered" sites |
| [40c](40c-lenient-targets.md) | Paths and short names as trace targets | Sonnet | 40b | `knowledge.rs` (`parse_target`, `resolve_node`), `search_store.rs` (one query) |
| [40d](40d-status-and-startup.md) | Status lists repositories; MCP starts without a workspace; doctor; CLI JSON errors | Sonnet | — | `terse.rs` (status only), `commands.rs` (mcp serve), `main.rs`, doctor checks |
| [40e](40e-terse-mcp-text.md) | Leaner terse MCP text | Sonnet | 40a, 40d | `terse.rs`, `tools.rs` (task projections) |
| [40f](40f-shorter-hook-text.md) | Shorter after-edit text | Haiku | 40a | `edit_context.rs` (render functions) |
| [40g](40g-leaner-packets.md) | Leaner packets | Sonnet | 40a | `barnhouse-context/src/render.rs`, packet estimate in `context.rs` |
| [40h](40h-workloads.md) | Python, Go and busy-workspace benchmark workloads | Sonnet | — | `scripts/scale-benchmark.py` |
| [40i](40i-graph-building.md) | Graph building for Python and Go | Sonnet | 40h (for numbers) | `resolve.rs`, `native.rs` (`build_graph`), `calls.rs` |
| [40j](40j-hook-query-indexes.md) | Hook query indexes (migration 0021) | Sonnet | 40h | `search_store.rs`, `agent_store.rs`, `index_store.rs` (one check), `maintenance.rs`, `migrations/` |
| [40k](40k-small-reads.md) | Flag-cache key once; unordered baseline reads | Haiku | — | `flag_cache.rs`, `barnhouse-repositories/src/lib.rs`, `index_store.rs` (read fns) |
| [40l](40l-fts-limit-first.md) | Full-text limit before the snapshot join | Sonnet | 40j | `search_store.rs` (full-text queries) |
| [40m](40m-discovery.md) | Parallel full walks; restricted discovery (39l) | Opus design, then Sonnet | 40h | `barnhouse-indexer/src/discovery.rs` |
| [40n](40n-store-errors.md) | One store-error mapping | Sonnet | Tracks A–C merged | `ports.rs` (`StoreError`), `error.rs`, five `store_error` helpers, stores |
| [40o](40o-composition-root.md) | One composition root; split CLI `run` | Sonnet | 40d, 40n | `apps/barnhouse-cli/src/*`, `tools.rs` (`Tools::new`), `tui/src/data.rs` |
| [40p](40p-compile-stages.md) | Stages for `compile_with`; hook renderers module | Sonnet | 40f, 40g | `application/src/context.rs`, `edit_context.rs` |
| [40q](40q-split-stores.md) | Split `index_store.rs` and `native.rs` (move only) | Sonnet | 40i, 40j, 40k, 40l | those two files |
| [40r](40r-test-and-port-hygiene.md) | One CLI test binary; strict `GitInspector`; `WorkspaceName` | Haiku | 40o | `apps/barnhouse-cli/tests/`, `ports.rs` (`GitInspector`), `barnhouse-shared` |

## Order

- **Wave 1 (parallel, no file overlap):** 40a, 40b, 40d, 40h, 40k.
- **Wave 2:** 40c (after 40b), 40e (after 40a, 40d), 40f and 40g (after
  40a; 40f and 40g can run in parallel), 40i and 40j (after 40h has a
  baseline; 40j alone because of its migration). Timed runs one at a time.
- **Wave 3:** 40l (after 40j), 40m (design note first, reviewed by the
  orchestrator).
- **Wave 4 (structure, no behaviour change):** 40n, then 40o; 40p; 40q;
  40r last.
- 39g (page cache for index connections, [brief](../phase-39/README.md))
  is still open and can run in any timed slot of Wave 2–3.

## What to report back (every task)

1. Branch, commits (id + one line each), files touched.
2. Gate output: test count, failures, and the concurrency runs if required.
3. Measurements the brief asked for: the decision rule written **before**
   measuring, the commands, the raw numbers (and where the JSON is), and what
   was **not** measured.
4. Anything in the brief that was wrong against the code.

## Benchmarks (where to find them)

| Script | Measures | Usage |
|---|---|---|
| `scripts/mcp-result-sizes.py` | MCP result chars/tokens per call | `BARNHOUSE WORKSPACE CALLS.json` (write the calls file; store it with the results) |
| `scripts/tool-list-sizes.py` | `tools/list` + instructions size | `BARNHOUSE [WORKSPACE]` |
| `scripts/edit-context-benchmark.py` | after-edit text size, co-change recall, hook latency | `BARNHOUSE CLONES_DIR OUT_JSON [--replay]` |
| `scripts/packet-tokens.py` | real `o200k_base` packet tokens | `WORKSPACE DATASET.json BINARY [BINARY…]` |
| `scripts/eval-at-parent.py` + `scripts/compare-evals.py` | retrieval (recall@10, MRR, P@5) with paired intervals | see `CLAUDE.md`; datasets `fixtures/eval/public-{ts,py,go}{,-holdout}.json` |
| `scripts/scale-benchmark.py` | hook/query/index latency, RSS at 10k/100k files | `--barnhouse BIN --out FILE --sizes 10000,100000 [--repo PATH]` |

Token counts need a tiktoken venv in the scratchpad
(`python3 -m venv $SCRATCH/venv && $SCRATCH/venv/bin/pip install tiktoken`).
Build "before" binaries from `main` in a separate worktree with its own
`CARGO_TARGET_DIR`. Benchmark clones: `scripts/benchmark.sh` pins them; earlier
scratchpads may still hold them (`ls /private/tmp/claude-501/-Users-liammorales-Projects-barnhouse/*/scratchpad/`).
