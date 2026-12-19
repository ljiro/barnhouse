# Phase 42 — Harden, connect, measure the unexplained: task briefs

**Proposed 2026-12-19. Wave 1 (42R1, 42R2, 42U1, 42P0, 42D1) approved by the user 2026-12-19.** Every other task starts only on the user's go, and its status lives in [BOARD.md](../BOARD.md).
The evidence behind every task is in [findings-2026-12-19.md](findings-2026-12-19.md).

**Who runs this phase:** a **Sonnet orchestrator** (`.opencode/agents/orchestrator.md`). Opus is called as the `architect` subagent only at
the gates listed below. This file is written so the orchestrator can follow it literally. If a step needs a judgement that is not written
here, the orchestrator does not improvise: it asks the architect or the user.

**How to work:** [TEMPLATE.md](../TEMPLATE.md) (roles, brief template, working rules, merging). The numbers for this phase:
- Next free ADR **0072**; next migration **0023**.
- The orchestrator assigns a number when it approves a task; record it in the brief and on the board.
- Schema version is 22 and config version is 2.

## Goals, in priority order

1. **Release and CI that do not need a human to rescue them.** The 0.2.0 tag build failed on missing macOS runners (findings V1).
2. **Correctness and safety debts in the code:**
   - swallowed content-search errors (V4)
   - Windows `setup` (V3)
   - weaker copies of `one_line` (V8)
   - three subprocess implementations that behave differently
3. **Explain the Python/Go after-edit hook.** About 250 ms of the Django hook's ~295 ms is unexplained (V5, V6, V7). Measure first, then design.
4. **Connect to the agents the user actually runs**, starting with OpenCode (V9): MCP prompts, a skill, and workspace from the working directory.
5. **Quality of life:**
   - a `justfile`
   - completions
   - `doctor` gaps
   - error hints
   - config schema in editors
6. **Code structure:** de-duplication, a shared test kit, splitting the largest functions. This must never change behaviour.

Offline numbers here do not measure agent task success. Every connector task's benefit is **unmeasured** until the live A/B runs (on hold).

## Model routing (who does what)

| Work | Agent (`.opencode/agents/`) | Model |
|---|---|---|
| Plan, assign, launch, review diffs against briefs, merge, update the board | `orchestrator` | Sonnet |
| Design notes, decision drafts, premise checks for freshness, migrations, ranking, packet or hook text, MCP result shape, defaults, CLI surface; borderline verdicts | `architect` | **Opus** |
| Features and fixes to a brief, with tests | `implementer` | Sonnet |
| Behaviour-neutral refactors (de-duplication, splits, test kit) | `quality` | Sonnet |
| Mechanical code edits whose correctness the compiler and tests prove (lint attributes, moves, re-exports, one-for-one helper swaps) | `janitor` | Haiku |
| Measurements, tables from raw JSON, docs-only edits, link checks | `clerk` | Haiku |
| Read-only diff review against the brief and the hard rules | `reviewer` | Sonnet (fresh session) |

**Escalate to the architect (Opus)** when any of these is true. Pass the brief, the diff or the numbers, and the exact question.
1. The task changes freshness, a migration, ranking, packet text above the footer, hook output, an MCP result's shape, a default, or the
   public CLI surface (new or renamed commands or flags).
2. A premise check fails, and the fix is not a one-line brief correction.
3. The implementer and the reviewer disagree, or a reviewer finding cannot be confirmed in the code after one look.
4. A measured result lies within 1.5× of a decision rule's threshold (near-threshold), or the numbers contradict an earlier report.
5. Two bisect attempts have not found a regression's cause.

**Stop and ask the user** for:
- approving a task
- pushing, tagging, publishing a release, or triggering a workflow run
- changing a default
- deleting branches or data
- anything outward-facing, such as a plugin marketplace

## Parallel lanes and file ownership

- **Build lane:**
  - At most **three** implementer, quality or janitor agents at once, each in its own worktree and `CARGO_TARGET_DIR` under the session scratchpad.
  - Two tasks may run together only if their "Files owned" sets do not overlap.
  - `apps/barnhouse-cli/src/cli.rs` is the most contended file. Tasks that touch it (42U2, 42C1, 42C4, 42U3) run **one at a time**, in that order.
- **Timing lane (exclusive):** when the clerk times, nothing builds. Before any timing task, the orchestrator waits for every build agent to go idle.
- **Docs lane:** clerk docs-only edits may run alongside builds. Never edit a file that a running task owns.

## Tasks

The board holds status. "Brief" links to a full brief. Where it says "write from row", the orchestrator writes the brief from
[TEMPLATE.md](../TEMPLATE.md) and this row before assigning it. Briefs marked **(architect)** are written by the architect.

### Wave 1 — release, CI, dev loop (recommended first: low risk, and they speed up everything after)

| Task | Title | Agent / model | Size | Depends on | Files owned | Brief |
|---|---|---|---|---|---|---|
| 42R1 | Release workflow survives missing runners | implementer / Sonnet | S | — | `.github/workflows/release.yml` | [42R1](42R1-release-resilience.md) |
| 42R2 | CI: fix the stale skip filter, cache, changelog check, Node 24 actions | implementer / Sonnet | S | — | `.github/workflows/ci.yml` | [42R2](42R2-ci-hygiene.md) |
| 42U1 | `justfile` for the gate, concurrency loop, before-binary, schemas, fixtures | implementer / Sonnet | S | — | `justfile`, `CONTRIBUTING.md` (dev section) | [42U1](42U1-justfile.md) |
| 42D1 | Docs truth pass: performance index, upgrade guide, stale statements | clerk / Haiku | S | — | `docs/performance/README.md`, `docs/guides/upgrading.md`, `docs/architecture/IMPLEMENTATION_STATUS.md` | [42D1](42D1-docs-truth.md) |
| 42P0 | Timing harness hygiene (stale-stat normalisation, binary sha256, p95, `--runs`) | implementer / Sonnet | S | — | `scripts/scale-benchmark.py`, `scripts/phase40-compare-timed.py` | [42P0](42P0-harness-hygiene.md) |

### Wave 2 — correctness and code quality

| Task | Title | Agent / model | Size | Depends on | Files owned | Brief |
|---|---|---|---|---|---|---|
| 42Q1 | Content-search errors are not silently dropped | implementer / Sonnet | S | — | `application/src/context/candidates.rs` | [42Q1](42Q1-content-search-error.md) |
| 42Q2 | One `one_line`, one `truncate_chars` (safety guard first) | quality / Sonnet | S | — | new `barnhouse-shared/src/text.rs`; the call sites listed in the brief | [42Q2](42Q2-text-helpers.md) |
| 42Q3 | Windows home directory for `setup` and `doctor` | implementer / Sonnet | S | — | `apps/barnhouse-cli/src/setup_commands.rs` | [42Q3](42Q3-windows-home.md) |
| 42Q4 | One bounded subprocess runner (git, gh, cbm) | quality / Sonnet | M | 42P0 (for its timing check) | `repositories/src/{lib,gh}.rs`, `knowledge/src/cbm/transport.rs`, new `barnhouse-shared/src/process.rs` | [42Q4](42Q4-run-bounded.md) |
| 42Q5 | Mechanical sweep: `#[expect]`, duplicate dependency, hash and time helpers, test moves | janitor / Haiku | S | 42Q2 merged (shares `barnhouse-shared`) | listed per commit in the brief | [42Q5](42Q5-mechanical-sweep.md) |
| 42Q6 | Shared `atomic write` + `io_error` | quality / Sonnet | S | — | `application/src/{setup,memory_share,config_migrate}.rs`, `workspace/src/lib.rs` | write from row: one `write_atomic` in `barnhouse-workspace`; differential test that the file bytes and permissions are identical; keep each caller's error text |
| 42Q7 | `barnhouse-testkit` dev crate; replace the 13 copies of `git()` and the 11 copies of `workspace()` | quality / Sonnet, then janitor / Haiku | M | Wave 2 merged (touches every test file) | new `crates/barnhouse-testkit`, test files | write from row; run **alone** |

### Wave 3 — performance: measure first (timing lane; needs 42P0 merged)

| Task | Title | Agent / model | Size | Depends on | Files owned | Brief |
|---|---|---|---|---|---|---|
| 42P1 | Break down the Python/Go after-edit hook | implementer / Sonnet writes the timing patch; clerk / Haiku times | S | 42P0 | none (patch not committed to code) | [42P1](42P1-hook-breakdown.md) |
| 42P2 | Go graph reads only `go.mod` module rows | implementer / Sonnet | S | — | `knowledge/src/native/graph.rs`, `database/src/search_store.rs` (one query) | [42P2](42P2-go-module-rows.md) |
| 42P3 | Freshness labels without a full `inspect` | architect note, then implementer / Sonnet | S | — | `knowledge/src/native.rs` (`fn freshness`), `domain/src/ports.rs` (one default method) | write from row (**architect** note first: freshness) |
| 42P4 | Half-narrow Python/Go impact queries | **architect** design, implementer / Sonnet | M–L | 42P1 says so | `knowledge/src/native/{graph,traverse}.rs`, `native.rs` | (architect), only if 42P1's rule says go |
| 42P5 | Size of migration 0015's leftover tables; drop them if they pay (migration 0023) | clerk / Haiku measures; **architect** decides; implementer builds | S | — | `migrations/0023_*.sql` only if adopted | write from row; **user approval** (deletes data in upgraded databases) |
| 42P6 | SQLite page-cache sweep (env-gated knob, then 2/4/8/16 MiB) | implementer / Sonnet knob; clerk / Haiku sweep | S | 42P0 | `database/src/store.rs` | write from row; the default changes only with the user's OK |

### Wave 4 — agent connectors

| Task | Title | Agent / model | Size | Depends on | Files owned | Brief |
|---|---|---|---|---|---|---|
| 42C1 | `barnhouse setup opencode` | implementer / Sonnet | S | 42U2 if both approved (`cli.rs`) | `application/src/setup.rs` (OpenCode part), `setup_commands.rs`, `docs/integrations/opencode.md` | [42C1](42C1-setup-opencode.md) |
| 42C2 | Barnhouse skill (`SKILL.md`) installed by `setup --skill` | implementer / Sonnet; **architect** reviews the text | S | 42C1 | `crates/barnhouse-claude-code/assets/skill/`, `setup.rs` (skill part) | [42C2](42C2-skill.md) |
| 42C3 | MCP prompts (`recover`, `checkpoint`, `start-task`, `before-edit`) | implementer / Sonnet | M | — | `mcp/src/{server,prompts}.rs`, `docs/api/MCP_TOOLS.md` | [42C3](42C3-mcp-prompts.md) |
| 42C4 | User-scope setup finds the workspace from the working directory | **architect** premise note, implementer / Sonnet | S | 42C1 | `setup.rs` (scope part), `doctor` check | write from row: verify each client's server working directory first |
| 42C5 | `barnhouse_context_compile` `readOnlyHint` | **architect** decision, janitor / Haiku edit | S | — | `mcp/src/tools.rs` (annotation only) | write from row |
| 42C6 | Claude Code plugin packaging | **architect** design | M | 42C2, 42C4 | — | Later; publishing needs the user |
| 42C7 | Opt-in grep nudge (`PreToolUse` Grep → `barnhouse_trace` hint) | **architect** design | M | — | — | Later; benefit unmeasurable offline |

### Wave 5 — quality of life

| Task | Title | Agent / model | Size | Depends on | Files owned | Brief |
|---|---|---|---|---|---|---|
| 42U2 | `ValueEnum` flags, `barnhouse completions <shell>`, man pages in the release | implementer / Sonnet | S | 42R1 (release step) | `apps/barnhouse-cli/src/cli.rs`, `setup_commands.rs` | write from row: no flag renamed; the same values accepted (test every old spelling) |
| 42U3 | `doctor`: staleness and backlog, backup count and prune hint, Git ≥ 2.45, run outside a workspace | implementer / Sonnet | M | 42U2 | `application/src/repository.rs` (checks), `commands.rs` (`doctor`) | write from row; split into two commits |
| 42U4 | A fix hint per error kind (human output and the JSON `hint` field) | implementer / Sonnet | M | — | `apps/barnhouse-cli/src/output.rs`, `barnhouse-application/src/error.rs` | write from row: JSON gains a field, no field removed |
| 42U5 | `#:schema` line in newly generated `config.toml`; `config path`, `config validate` | implementer / Sonnet | S | — | `barnhouse-config/src/lib.rs`, config commands | write from row: never rewrite an existing config |
| 42U6 | One-step first run (`init --repo … --index`) | **architect** design | M | — | — | Later |
| 42U7 | `cargo-binstall` metadata, build provenance attestation, install docs | implementer / Sonnet | S | 42R1 | `apps/barnhouse-cli/Cargo.toml`, `release.yml` (after 42R1), `docs/guides/getting-started.md` | write from row; signing and notarisation are the user's decision |

**Later, not briefed:**
- splitting `mcp::tools::dispatch` and `context::candidates::search_hits` (quality / Sonnet)
- resources, `resource_link`, `roots`, `outputSchema` (architect first)
- extending ADR 0069's untracked-scan skip to the hook and compile (architect plus the user: changes freshness)
- per-snapshot graph cache in the MCP server (architect)
- removing `one_pass_selection` / `early_stop` in config version 3 (architect)

## Recommended order (for the user's approval)

1. **Approve Wave 1 together.** R1, R2, U1 and P0 build in parallel, since their files don't overlap; the clerk runs D1 alongside them.
2. **Wave 2:** Q1, Q2 and Q3 in parallel. Then Q4, which needs a timing check. Then Q5 and Q6. Q7 runs last and alone.
3. **Wave 3:** P1 in the timing lane. Its decision rule picks P4 or drops it. P2 and P3 can build meanwhile; they are timed in the same lane slot as P1 when possible.
4. **Wave 4:** C1, then C2; C3 can run in parallel with C1. C4 and C5 follow the architect's notes.
5. **Wave 5:** U2, then U3; U4 and U5 run in parallel with them.

## What to report back (every task)

1. Branch, commits (id and one line), files touched.
2. Gate output: test count, failures, concurrency runs if required.
3. The decision rule written **before** measuring, the commands, the raw numbers, where the JSON is, and what was **not** measured.
4. Anything in the brief that was wrong against the code.
