# Roadmap

Where Barnhouse is going next. It is short on purpose: **read this first, then [docs/tasks/BOARD.md](../tasks/BOARD.md)** for the status of
every task. The full record of Phases 10–41 (proposals, decisions, measurements) is in [ROADMAP_HISTORY.md](ROADMAP_HISTORY.md).
Last revised 2026-12-19.

## Direction

0.2.0 is released: tag `v0.2.0` on 2026-12-18, and the GitHub release was published 2026-12-19 with all six assets.
Offline, Barnhouse is fast and lean:
- After-edit hook p50: 39 ms at 10,000 files (0.1.0: 310) and 145 ms at 100,000 (0.1.0: 2,880).
- `search` p50 on real repositories: 23–29 ms once Git's index is refreshed.
- Frozen-set recall@10 beats grep in TypeScript, Python and Go.
- Sources: [release report](../performance/release-0.2.0-vs-0.1.0-2026-12-15.md), [ADR 0069](../decisions/0069-search-skips-the-untracked-scan.md).

What is **not** shown is whether agents use it and whether it helps them. A repository review on 2026-12-19
([findings](../tasks/phase-42/findings-2026-12-19.md)) found a sound core, with the weak spots around it:
- release and CI plumbing
- Windows `setup`
- duplicated subprocess and text-safety code
- no OpenCode connector
- a Python/Go hook cost (about 250 ms on Django) that was never broken down

**Phase 42, "harden, connect, measure the unexplained"**, addresses these, in this order:
1. **Release and CI that need no rescue.**
2. **Correctness and safety debts.**
3. **Explain the Python/Go hook** (measure, then design).
4. **Connect to the agents the user runs** (OpenCode first).
5. **Quality of life.**
6. **Code structure, behaviour-neutral.**

**Priority order when nothing else decides:**
1. Correctness and freshness.
2. What blocks a release.
3. Latency on real repositories.
4. Tokens.
5. Agent connectors.
6. Code structure.

## Now

Phase 42 ([README](../tasks/phase-42/README.md)): **Wave 1 is approved (2026-12-19)** and four of its five tasks are merged (42R1, 42R2, 42U1, 42D1;
not yet pushed or run on GitHub). **42P0 is next**, and it gates every Wave 3 timing. A Sonnet orchestrator runs it.
Every later task still needs the user's go.

| Task | What | Agent / model |
|---|---|---|
| 42R1 | Release workflow survives missing runners (no fail-fast, pinned labels, manual rerun by tag, Node 24 actions): **done, untested on GitHub** | implementer / Sonnet |
| 42R2 | CI: fix the stale concurrency skip filter (a real bug), cache, changelog check: **done, untested on GitHub** | implementer / Sonnet |
| 42U1 | `justfile`: gate, concurrency loop, before-binary, `same-binary` guard, schemas, fixtures: **done** (`just` 1.59.0 installed) | implementer / Sonnet |
| 42P0 | Timing harness: normalise Git's stale stat data, record the binary sha256, p95, n runs per arm: **approved, not started** | implementer / Sonnet |
| 42D1 | Docs truth pass (performance index, upgrade guide, links): **done** | clerk / Haiku |

## Next (Phase 42, waves 2–4; briefs in [phase-42/](../tasks/phase-42/README.md))

- **Wave 2, correctness and quality:**
  - 42Q1 content-search errors are not dropped
  - 42Q2 one `one_line` (the copies let ESC through)
  - 42Q3 Windows home directory
  - 42Q4 one bounded subprocess runner (timed)
  - 42Q5 mechanical sweep (Haiku)
  - 42Q6 atomic write
  - 42Q7 test kit (alone)
- **Wave 3, performance; measure first:**
  - 42P1 breaks down the Python/Go hook; its decision rule opens or drops 42P4 (half-narrow impact, architect design)
  - 42P2 Go module rows
  - 42P3 freshness labels without a full `inspect`
  - 42P5 migration 0015's leftover tables (user approval)
  - 42P6 page-cache sweep
- **Wave 4, connectors (benefits unmeasured offline):**
  - 42C1 `setup opencode`
  - 42C2 a skill for Claude Code and OpenCode
  - 42C3 MCP prompts as slash commands
  - 42C4 workspace from the working directory
  - 42C5 `readOnlyHint` on compile
- **Wave 5, quality of life:**
  - 42U2 completions and `ValueEnum`
  - 42U3 `doctor` gaps
  - 42U4 error hints
  - 42U5 config schema in editors
  - 42U7 install path

## Later

- Claude Code plugin packaging (42C6) and an opt-in grep nudge (42C7); both need an architect design, and publishing needs the user.
- One-step first run (42U6).
- MCP resources, `roots` and `outputSchema`.
- Extending ADR 0069's untracked-scan skip to the hook and compile. This changes freshness, so it needs the architect and the user.
- A per-snapshot graph cache in the MCP server.
- Removing the `one_pass_selection` and `early_stop` escape hatches in config version 3.
- Evidence of use: a `barnhouse usage` report, then the live A/B. Both are on hold by the user's choice and need a budget decision.
- From the history, not scheduled: background watcher, SCIP backend, contracts as records, local embeddings, more languages
  ([Phase 32](ROADMAP_HISTORY.md#phase-32--later)).

## Open decisions (the user's)

1. Approve Phase 42 tasks after Wave 1 (Wave 2 is the recommended next block).
2. Check `setup --instructions`' Cursor `.mdc` output against a real Cursor install.
3. Still open since Phase 39:
   - an after-edit hook without the repository-wide sync (ADR 0041)
   - Codex hooks
   - 37e via `updatedToolOutput`
4. A budget for the live A/B: an API key, or headless Claude Code under a subscription with a cap.
5. Go-only narrowing of `build_graph` (41d): superseded by 42P1's breakdown.

## How work is done (summary; details in [TEMPLATE.md](../tasks/TEMPLATE.md))

- **Approval:** a task starts only once approved. Status lives in [BOARD.md](../tasks/BOARD.md), and each agent updates only its own row.
- **Who orchestrates:** a **Sonnet** orchestrator runs approved tasks by the phase README, literally. **Opus** is the `architect`,
  called only at written gates:
  - design notes for freshness, migrations, ranking, packet or hook or MCP text, defaults, CLI surface
  - failed premises
  - reviewer disagreements
  - near-threshold numbers
  - bisects that failed twice
- **Models by work:**
  - Sonnet `implementer` (features to a brief)
  - Sonnet `quality` (behaviour-neutral refactors)
  - Haiku `janitor` (mechanical code edits that the compiler proves)
  - Haiku `clerk` (measurement, docs)
  - fresh Sonnet `reviewer` (read-only)
  - Agent files: `.opencode/agents/` (local). The model is set explicitly on every subagent.
- **Lanes:** at most three build agents at once, with disjoint files. One exclusive timing lane. Docs edits may run alongside.
- **Definition of done:**
  - a premise check
  - a code commit with tests
  - the full gate (`just gate` once 42U1 lands)
  - a changelog fragment in `changelog.d/` if user-visible
  - WIP commits at every green test run
- **Measurement:** a decision rule written first, one timing lane, nothing else building, and the binary's sha256 recorded.
