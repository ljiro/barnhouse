# Phase 42 — Harden, connect, measure the unexplained: task briefs

**Proposed 2026-12-19; every approved task is done and merged to local `main` (2026-12-21).** The status of each task is in [BOARD.md](../BOARD.md); outcomes are in [ROADMAP_HISTORY.md](../../architecture/ROADMAP_HISTORY.md#phase-42--harden-connect-measure-the-unexplained). 42U8, 42P9 and 42C8 (a and b) were approved and merged to local `main` on 2026-12-24; not scheduled: 42C6, 42C7, 42U6.

The evidence is in [findings-2026-12-19.md](findings-2026-12-19.md), including the addendum from the Haiku scouts. **Every task below has a
full brief.** The architect wrote the missing ones on 2026-12-19 from quoted scout facts, so the orchestrator never has to design.

**Who runs this phase:** a **Sonnet orchestrator** (`.opencode/agents/orchestrator.md`, or `/next-task` in OpenCode). Opus is called as the
`architect` subagent only at the gates listed below. This file is meant to be followed literally. If a step needs a judgement that is not
written here, the orchestrator does not improvise: it asks the architect or the user.

**How to work:** [TEMPLATE.md](../TEMPLATE.md) (roles, brief template, working rules, merging).

**Numbers**, pre-assigned so that parallel tasks cannot collide:
- ADR **0072** → 42C3 (MCP prompts); ADR **0073** → 42C4 (workspace from the working directory); 0074 went to 42P4; the next ADR is 0075.
- Migration **0023** → 42P5, only if its rule says so.
- Schema version 22, config version 2.

## Goals, in priority order

1. **Release and CI that do not need a human to rescue them.**
   - Done: 42R1, 42R2.
   - Left: 42R3 (prove the release workflow without releasing) and 42S1 (dependency advisories and licences).
2. **Correctness and safety debts**, including two promises in `docs/security/threat-model.md` that the code does not fully keep:
   - control characters in stored text (42Q2);
   - the reap after a `gh` timeout (42Q4).

   Also: swallowed content-search errors (42Q1), Windows `setup` (42Q3), three atomic-write copies (42Q6).
3. **Explain the Python/Go after-edit hook.** About 250 ms of Django's ~295 ms is unexplained (42P1, which decides 42P4). Smaller certain
   wins: 42P2, 42P3.
4. **Connect to the agents the user runs:**
   - OpenCode (42C1);
   - a skill (42C2);
   - MCP prompts (42C3);
   - per-project workspaces in user-scope installs (42C4).
5. **Quality of life:** completions (42U2), `doctor` (42U3), error hints (42U4), config schema in editors (42U5), install path (42U7).
6. **Code structure:** shared helpers and a test kit (42Q5, 42Q7). These never change behaviour.

Offline numbers do not measure agent task success. Every connector task's benefit is **unmeasured** until the live A/B runs (on hold).

## Model routing (who does what)

| Work | Agent (`.opencode/agents/`) | Model |
|---|---|---|
| Plan, assign, launch, review diffs against briefs, merge, update the board | `orchestrator` | Sonnet |
| Design notes, decision rules, premise rulings, borderline verdicts, review of agent-facing text | `architect` | **Opus** |
| Read-only facts with quotes: premise checks (`/premise <brief>`), inventories, "who calls X" | `scout` | Haiku |
| Features and fixes to a brief, with tests | `implementer` | Sonnet |
| Behaviour-neutral refactors (de-duplication, shared helpers, test kit) | `quality` | Sonnet |
| Mechanical code edits that the compiler and tests prove (lint attributes, moves, re-exports, one-for-one swaps) | `janitor` | Haiku |
| Timing benchmarks in the timing lane, tables from raw JSON, docs-only edits, link checks | `clerk` | Haiku |
| Retrieval and token evaluations (ADR 0033 method, compare-evals verdicts) | `evaluator` | Haiku |
| Read-only diff review against the brief and the hard rules | `reviewer` | Sonnet (fresh) |
| Read-only threat-model review: hooks, MCP, packets, `setup`, subprocesses, SQL, paths | `security` | Sonnet (fresh) |
| CI and release-run reports: test totals per OS, failures, cache, annotations (`/ci`) | `ci-watcher` | Haiku |
| First bad commit for a test or timing regression (predicate written first) | `bisector` | Sonnet |
| Release preparation and asset verification (tagging and publishing stay with the user) | `release` | Sonnet |

**A `security` review is required, in addition to the `reviewer`,** for: 42Q2, 42Q4, 42C1, 42C2, 42C3, 42C4, 42S1, 42U5, and any diff touching
hook output, MCP text, packets, `setup`, subprocesses, SQL built from text, or path handling.

**Escalate to the architect (Opus)** when any of these is true. Pass the brief, the diff or the numbers, and the exact question.
1. The task changes freshness, a migration, ranking, packet text above the footer, hook output, an MCP result's shape, a default, or the
   public CLI surface, **beyond what its brief's design section already decides**.
2. A premise check fails, and the fix is not a one-line brief correction.
3. The implementer and the reviewer disagree, or a reviewer finding cannot be confirmed in the code after one look.
4. A measured result lies within 1.5× of a decision rule's threshold, or the numbers contradict an earlier report.
5. Two bisect attempts have not found a regression's cause.
6. The `security` reviewer reports a blocker.

**Stop and ask the user** for:
- approving a task;
- pushing, tagging, publishing a release, or triggering or rerunning a workflow;
- changing a default;
- deleting branches or data, including migrations that drop tables;
- anything outward-facing, such as Dependabot PRs, a plugin marketplace or the Homebrew tap.

## Parallel lanes and file ownership

- **Build lane:**
  - At most **three** implementer, quality, janitor or bisector agents at once, each in its own worktree and `CARGO_TARGET_DIR` under the
    session scratchpad.
  - Two tasks may run together only if their "Files owned" sets do not overlap.
  - **Chains** (one at a time, in this order; a task not approved is skipped, not waited for):
    - `cli.rs` and command files: **42U2 → 42C1 → 42C4 → 42U3**;
    - `release.yml`: **42R3 → 42U2** (packaging line) **→ 42U7**;
    - `ci.yml`: 42S1 only.
- **Timing lane (exclusive):** when the clerk, the evaluator or the bisector times, nothing builds. Before any timing task, the orchestrator
  waits for every build agent to go idle.
- **Read lane:** scouts, reviewers, the security reviewer and the ci-watcher may run at any time. They never build.
- **Docs lane:** clerk docs-only edits may run alongside builds. Never edit a file that a running task owns.

## Tasks

The board holds status. Every task links its brief.

### Wave 1 — release, CI, dev loop (approved 2026-12-19)

| Task | Title | Agent / model | Size | Status | Brief |
|---|---|---|---|---|---|
| 42R1 | Release workflow survives missing runners | implementer / Sonnet | S | done | [42R1](42R1-release-resilience.md) |
| 42R2 | CI: target-split tests (fixes the stale skip filter), cache, changelog check, Node 24 | implementer / Sonnet | S | done | [42R2](42R2-ci-hygiene.md) |
| 42U1 | `justfile` | implementer / Sonnet | S | done | [42U1](42U1-justfile.md) |
| 42D1 | Docs truth pass | clerk / Haiku | S | done | [42D1](42D1-docs-truth.md) |
| 42P0 | Timing harness hygiene (`--git-state`, binary sha256, p95, n runs, a stale header) | implementer / Sonnet | S | done | [42P0](42P0-harness-hygiene.md) |

### Wave 1b — follow-ups found 2026-12-19 (need the user's go)

| Task | Title | Agent / model | Size | Depends on | Files owned | Brief |
|---|---|---|---|---|---|---|
| 42D2 | Docs after the 0.2.0 release: stale "development build", ADR statuses, doctor reference, test count, links, `scripts/README.md` | clerk / Haiku | S | — | docs listed in the brief | [42D2](42D2-docs-after-release.md) |
| 42S1 | `cargo-deny` (advisories, licences, sources) in CI and a weekly grouped `dependabot.yml` | implementer / Sonnet | S | — | `deny.toml`, `.github/workflows/ci.yml`, `.github/dependabot.yml` | [42S1](42S1-supply-chain.md) |
| 42R3 | Release dry run (`workflow_dispatch` `dry_run`) and one real dry run of v0.2.0 (**run needs the user's OK**) | implementer / Sonnet; ci-watcher / Haiku | S | 42R1 | `.github/workflows/release.yml`, `docs/operations/releasing.md` | [42R3](42R3-release-dry-run.md) |

### Wave 2 — correctness and code quality

| Task | Title | Agent / model | Size | Depends on | Files owned | Brief |
|---|---|---|---|---|---|---|
| 42Q1 | Content-search errors are not silently dropped | implementer / Sonnet | S | — | `application/src/context/candidates.rs` | [42Q1](42Q1-content-search-error.md) |
| 42Q2 | One `one_line` (a threat-model promise), one `truncate_chars` | quality / Sonnet; **security** review | S | — | new `barnhouse-shared/src/text.rs`; call sites in the brief | [42Q2](42Q2-text-helpers.md) |
| 42Q3 | Windows home directory for `setup` and `doctor` | implementer / Sonnet | S | — | `apps/barnhouse-cli/src/setup_commands.rs` | [42Q3](42Q3-windows-home.md) |
| 42Q6 | One `write_atomic` and one `io_error` (keeps permissions; directory fsync) | quality / Sonnet | S | — | `application/src/{setup,memory_share,config_migrate}.rs`, `workspace/src/lib.rs` | [42Q6](42Q6-write-atomic.md) |
| 42Q4 | One bounded subprocess runner (git, gh, cbm); bounded reap after a kill | quality / Sonnet; **security** review; clerk times | M | 42P0 | `repositories/src/{lib,gh}.rs`, `knowledge/src/cbm/transport.rs`, new `barnhouse-shared/src/process.rs` | [42Q4](42Q4-run-bounded.md) |
| 42Q5 | Mechanical sweep: `#[expect]`, duplicate dependency, helpers, test moves, `ports.rs` split | janitor / Haiku | S | 42Q2 | per commit in the brief | [42Q5](42Q5-mechanical-sweep.md) |
| 42Q7 | `barnhouse-testkit`: one `git()` for 12 copies | quality / Sonnet, then janitor / Haiku | M | Wave 2 merged; runs **alone** | new crate, test files | [42Q7](42Q7-testkit.md) |

### Wave 3 — performance (measure first; timing lane; needs 42P0)

| Task | Title | Agent / model | Size | Depends on | Files owned | Brief |
|---|---|---|---|---|---|---|
| 42P1 | Break down the Python/Go after-edit hook (its rule opens or drops 42P4) | implementer / Sonnet patch; clerk / Haiku times | S | 42P0 | none (patch is a result file) | [42P1](42P1-hook-breakdown.md) |
| 42P2 | Go graph reads only `go.mod` module rows | implementer / Sonnet | S | — | `knowledge/src/native/graph.rs`, one store query | [42P2](42P2-go-module-rows.md) |
| 42P3 | Freshness labels from `working_state` (one Git process instead of three) | implementer / Sonnet | S | — | `knowledge/src/native.rs` (`fn freshness`), `domain/src/index.rs` (classify) | [42P3](42P3-freshness-working-state.md) |
| 42P4 | Half-narrow Python impact queries (Go: measure after 42P2 first) | **architect** design, implementer / Sonnet; reviewer; clerk times | M | 42P1's rule (fired) | `knowledge/src/native/traverse.rs`, `native.rs`, `native_tests.rs` | [42P4](42P4-half-narrow.md) |
| 42P5 | Migration 0015's leftover tables: measure; drop now or bundle with the next migration | clerk / Haiku; implementer / Sonnet if adopted; **user approval** | S | — | `migrations/0023_*.sql` only if adopted | [42P5](42P5-history-tables.md) |
| 42P6 | SQLite page cache and `synchronous` sweep (temporary knob) | implementer / Sonnet; clerk / Haiku sweep | S | 42P0 | `database/src/store.rs` | [42P6](42P6-sqlite-settings.md) |

### Wave 4 — agent connectors (benefits unmeasured offline)

| Task | Title | Agent / model | Size | Depends on | Files owned | Brief |
|---|---|---|---|---|---|---|
| 42C1 | `barnhouse setup opencode` | implementer / Sonnet; **security** review | S | 42U2 if approved (`cli.rs` chain) | `setup.rs` (OpenCode part), `setup_commands.rs`, `docs/integrations/opencode.md` | [42C1](42C1-setup-opencode.md) |
| 42C2 | Barnhouse skill via `setup --skill` | implementer / Sonnet; **architect** reviews the text; **security** review | S | 42C1 | skill asset, `setup.rs` (skill part) | [42C2](42C2-skill.md) |
| 42C3 | MCP prompts (`recover`, `checkpoint`, `start-task`, `before-edit`), ADR 0072 | implementer / Sonnet; **security** review | M | — | `mcp/src/{server,prompts}.rs`, `docs/api/MCP_TOOLS.md` | [42C3](42C3-mcp-prompts.md) |
| 42C4 | User-scope installs find each project's workspace; silent hooks outside one (ADR 0073) | implementer / Sonnet; **security** review | S–M | 42C1 | `setup.rs` (scope part), `setup_commands.rs`, `agent_commands.rs` (`run_hook`), doctor check | [42C4](42C4-workspace-from-cwd.md) |
| 42C5 | `readOnlyHint` on `context_compile`: scout the clients, apply the written rule | scout / Haiku; janitor / Haiku if adopted | S | — | `mcp/src/tools.rs` (annotation), `MCP_TOOLS.md` | [42C5](42C5-compile-readonly-hint.md) |

### Wave 5 — quality of life

| Task | Title | Agent / model | Size | Depends on | Files owned | Brief |
|---|---|---|---|---|---|---|
| 42U2 | Typed flag values (`ValueEnum`), `completions`, man pages in `docs/man/` | implementer / Sonnet | M | 42R3 if approved (`release.yml` chain) | `cli.rs`, `*_commands.rs`, `docs/man/`, one `release.yml` line | [42U2](42U2-typed-flags-completions.md) |
| 42U3 | `doctor`: `index.freshness`, `backups.size`, Git ≥ 2.45; `db maintain --prune-backups` | implementer / Sonnet | M | 42U2, 42C4 (chain); 42P3 helps | `repository.rs` (checks), `commands.rs`, maintenance | [42U3](42U3-doctor-gaps.md) |
| 42U4 | A fix hint with every error (human and `error.hint`) | implementer / Sonnet | S–M | — | `output.rs`, `application/src/error.rs` | [42U4](42U4-error-hints.md) |
| 42U5 | `#:schema` + local schema file for new configs; `config path`, `config validate` | implementer / Sonnet; **security** review | S | — | `barnhouse-config/src/lib.rs`, config commands | [42U5](42U5-config-schema-validate.md) |
| 42U7 | Install path: `repository` metadata, binstall, build provenance, install docs | implementer / Sonnet | S | 42U2 if approved (`release.yml` chain) | `Cargo.toml` metadata, `release.yml`, install docs | [42U7](42U7-install-path.md) |

### Later (architect first; not briefed)
- 42C6: Claude Code plugin packaging (needs 42C2 and 42C4; publishing needs the user).
- 42C7: an opt-in grep nudge (its benefit cannot be measured offline).
- 42U6: one-step first run.
- Config version 3 cleanup:
  - remove the `one_pass_selection` and `early_stop` escape hatches;
  - remove `include_provenance` (`false` is unsupported);
  - remove `watch_files` (unimplemented; warns);
  - drop the version 1 deprecated keys.
- `setup`'s multi-file apply is not atomic across files: a failure part-way leaves earlier files written, though backups exist. Consider a
  rollback from the backups.
- `doctor` outside a workspace: run the workspace-independent checks.
- Split `mcp::tools::dispatch` (314 lines) and `context::candidates::search_hits` (315 lines) (quality / Sonnet).
- MCP resources, `resource_link`, `roots`, `outputSchema`.
- Extend ADR 0069's untracked-scan skip to the hook and compile (changes freshness: architect and user).
- A per-snapshot graph cache in the MCP server.

## Recommended order (sessions, for the user's approvals)

1. **Next session:**
   - 42D2 in the docs lane;
   - 42S1 and 42R3 if approved (42R3's run needs a separate OK).
2. **Wave 2a** (parallel):
   - 42Q1, 42Q2, 42Q3;
   - then 42Q6.

   42Q2 first if only one slot is free: it keeps a documented security promise.
3. **Wave 3 + 42Q4:**
   - one timing-lane slot for 42P1, 42Q4's git-port check, 42P2 and 42P3 (build them first);
   - 42P5's measurement can run any time (not timing);
   - 42P6 later, in its own slot.
4. **Wave 4:**
   - 42C3 and 42C5 any time;
   - 42C1 after 42U2, then 42C2 and 42C4.
5. **Wave 5:**
   - 42U2 early (it heads two chains);
   - 42U4 and 42U5 in parallel with anything;
   - 42U3 after 42C4;
   - 42U7 last on `release.yml`.
6. **Last:**
   - 42Q5 (after 42Q2);
   - 42Q7 alone, when nothing else touches tests.

## What to report back (every task)

1. Branch, commits (id and one line), files touched.
2. Gate output: test count, failures, concurrency runs if required.
3. The decision rule written **before** measuring, the commands, the raw numbers, where the JSON is, and what was **not** measured.
4. Anything in the brief that was wrong against the code.
