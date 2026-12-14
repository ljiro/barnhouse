# Phase 37 — Usage-aware retrieval: task pointers

Approved 2026-12-10 (all sub-phases). Roadmap: [ROADMAP.md § Phase 37](../../architecture/ROADMAP_HISTORY.md#phase-37--usage-aware-retrieval).
Each file here is a self-contained brief for one agent (Sonnet or smaller).
The orchestrator (main agent) assigns them, reviews diffs against the code,
cherry-picks, runs the gate and the frozen sets, and writes the ADRs.

## Order and dependencies

| Task | Title | Depends on | Touches (do not overlap in parallel) | Agent size |
|---|---|---|---|---|
| [37a](37a-change-frequency-prior.md) | Change-frequency prior (opt-in feature) | — | domain `context.rs`, config `model.rs`, application `context.rs` (evidence scoring ~L837), `history_store.rs` | Sonnet |
| [37b](37b-memory-bm25-retrieval.md) | Memory retrieval: one BM25 query, any-word fallback | — | application `context.rs` (memory block ~L895–1035), `memory_store.rs`, `memory.rs` | Sonnet |
| [37c](37c-memory-usage-stats.md) | Memory usage counts in audit and index order | — | `memory_quality.rs`, `edit_context.rs`, a new store query | Sonnet / Haiku |
| [37d](37d-agent-access-prior.md) | Agent-access prior with loop guard (opt-in) | 37a merged | same files as 37a, `activity` store | Sonnet |
| [37e](37e-mcp-send-once.md) | MCP send-once per session — verify, then build | — | `barnhouse-mcp` only | Sonnet |
| [37f](37f-session-primer.md) | Session primer | 37d shows a signal | `edit_context.rs`, hooks | hold |

Parallel-safe sets: {37a, 37c, 37e} together, then {37b, 37d} (37b and
37a both edit `crates/barnhouse-application/src/context.rs`: run 37b after
37a is cherry-picked, or give 37b only the memory block and rebase).

## Rules every task inherits (also in `CLAUDE.md`)

- Own Git worktree and branch under the session scratchpad, own
  `CARGO_TARGET_DIR`. Never share a target dir. Never push. Never force.
- One commit per fix: code first ("Add/Make …"), docs separately
  ("Document Phase 37x: ADR …") — the orchestrator writes ADRs unless told
  otherwise.
- New ranking features ship **opt-in, default off**. Defaults change only
  after the frozen sets (ADR 0033 rule: "no change" unless p < 0.05 and the
  interval excludes 0).
- Measure retrieval with `scripts/eval-at-parent.py` and judge with
  `scripts/compare-evals.py`; never `barnhouse eval` at the pinned commit.
  Pool tuning + held-out for power; **do not run the `*-frozen.json` sets** —
  the orchestrator runs them once per phase on the final build.
- Write the decision rule into your report **before** running the
  measurement.
- No timing benchmarks while other agents build. Run long evals as one
  background script; do not poll.
- Gate before reporting:
  `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
  (`PATH=/opt/homebrew/opt/rustup/bin:$PATH`). Touching storage or hooks:
  also run `cargo test -p barnhouse-cli --test concurrency` 3× (flaky = bug).
- Hot path: hooks stay O(1) per edit; no repository-wide scans in write
  transactions. Never read `HEAD` for snapshot data; use the snapshot's commit.
- Schema change: new numbered migration only, then
  `scripts/generate-db-fixture.sh <version>`; config change:
  `BARNHOUSE_UPDATE_SCHEMAS=1 cargo test -p barnhouse-config`.
- Update `CHANGELOG.md` (Unreleased) for user-visible changes.
- Privacy: counts only, derived from tables Barnhouse already keeps; no
  transcripts, prompts or tool arguments stored; respect `[activity]`
  retention.

## What to report back

1. Branch, commits (ids, one line each), files touched.
2. Gate output (test count, failures).
3. The decision rule you wrote down, the commands run, the result tables
   (`compare-evals.py` output verbatim), and what was **not** measured.
4. Anything in the brief that turned out wrong against the code.

## Benchmark setup (shared)

- Clones: `scripts/benchmark.sh` pins nine repositories (hono, zod, ky,
  click, httpx, flask, gin, chi, cobra). Set `BENCH_CACHE` to reuse; earlier
  scratchpads may hold `clones/` (check
  `/private/tmp/claude-501/-Users-liammorales-Projects-barnhouse/*/scratchpad/`).
  Blobless clones fail transiently (git exit 128): rerun with `--resume`.
- Datasets: `fixtures/eval/public-{ts,py,go}{,-holdout,-frozen}.json`.
- Variants with one binary: `eval-at-parent.py --config-append FILE`;
  paired binaries: several `--barnhouse` paths in one run.
- Run under `caffeinate -is`.
