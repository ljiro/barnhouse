# Task board

**The single source of task status.** Direction and priorities: [ROADMAP.md](../architecture/ROADMAP.md). How to write and run a task:
[TEMPLATE.md](TEMPLATE.md). Current phase: [phase-42/README.md](phase-42/README.md).

## Rules

- Each agent updates **only its own row**, and only in the same commit as its work. The orchestrator updates the rest.
- **Status values:**
  - `proposed`: needs the user's approval.
  - `approved`: may start.
  - `in progress`: a branch exists.
  - `committed`: on its branch, gate green.
  - `measured`: timed or evaluated.
  - `done`: merged to `main`.
  - `dropped`: say why in Next action.
- **Agent / model:** the agent file in `.opencode/agents/` and the model it sets.
  - `orchestrator`, `implementer`, `quality` and `reviewer` use Sonnet.
  - `architect` uses Opus.
  - `janitor` and `clerk` use Haiku.
- **Branch / commit:** branches live in the repository (`phase-42-<task>`); worktrees and target directories go under the session scratchpad. WIP commits stay on the branch.
- **Numbers:** next free ADR **0072**, next migration **0023**. The orchestrator assigns them at approval and records them in the row.

Phase 42 was proposed 2026-12-19 after a repository review ([findings](phase-42/findings-2026-12-19.md)). **Wave 1 (42R1, 42R2, 42U1, 42P0, 42D1) was approved by the user on 2026-12-19**; every other task still needs its own go.

## Now — Phase 42, Wave 1 (release, CI, dev loop)

| Task | Title | Agent / model | Status | Branch / commit | Depends on | Files owned | Next action |
|---|---|---|---|---|---|---|---|
| 42R1 | Release workflow survives missing runners | implementer / Sonnet | done | `main` (3 commits) | — | `.github/workflows/release.yml` | Review; untested on GitHub |
| 42R2 | CI: stale skip filter, cache, changelog check, Node 24 | implementer / Sonnet | done | `main` | — | `.github/workflows/ci.yml` | A real bug: one concurrency test escapes the serial step |
| 42U1 | `justfile` for repeated flows | implementer / Sonnet | done | `main` (2 commits) | — | `justfile`, `CONTRIBUTING.md` | Orchestrator starts it |
| 42P0 | Timing harness hygiene | implementer / Sonnet | approved | — | — | `scripts/scale-benchmark.py`, `scripts/phase40-compare-timed.py` | Blocks every Wave 3 timing |
| 42D1 | Docs truth pass | clerk / Haiku | done | `main` (docs truth pass) | — | `docs/performance/README.md`, `docs/guides/upgrading.md`, `IMPLEMENTATION_STATUS.md` | Orchestrator starts it |

## Next — Phase 42, Waves 2–5

| Task | Title | Agent / model | Status | Depends on | Next action |
|---|---|---|---|---|---|
| 42Q1 | Content-search errors not dropped | implementer / Sonnet | proposed | — | Premise check may close it (if `.ok()` is deliberate) |
| 42Q2 | One `one_line`, one `truncate_chars` | quality / Sonnet | proposed | — | Safety fix if the copies reach hook, packet or MCP output |
| 42Q3 | Windows home for `setup` and `doctor` | implementer / Sonnet | proposed | — | — |
| 42Q4 | One bounded subprocess runner | quality / Sonnet; clerk times | proposed | 42P0 | Git port kept only if hook and search p50 hold |
| 42Q5 | Mechanical sweep | janitor / Haiku | proposed | 42Q2 | — |
| 42Q6 | Shared atomic write | quality / Sonnet | proposed | — | Brief from the README row |
| 42Q7 | `barnhouse-testkit` | quality / Sonnet, then janitor / Haiku | proposed | Wave 2 merged | Runs alone |
| 42P1 | Python/Go hook breakdown | implementer / Sonnet patch; clerk / Haiku times | proposed | 42P0 | Its rule opens or drops 42P4 |
| 42P2 | Go module rows only | implementer / Sonnet | proposed | — | Kept only if timed faster |
| 42P3 | Freshness labels without full `inspect` | architect note, then implementer / Sonnet | proposed | — | Freshness: architect first |
| 42P4 | Half-narrow Python/Go impact | architect design, implementer / Sonnet | proposed (conditional) | 42P1 | Only if 42P1's rule says so |
| 42P5 | Migration 0015 leftover tables | clerk / Haiku, architect, implementer / Sonnet | proposed | — | Deletes data: user approval |
| 42P6 | SQLite page-cache sweep | implementer / Sonnet knob; clerk / Haiku sweep | proposed | 42P0 | A default changes only with the user's OK |
| 42C1 | `setup opencode` | implementer / Sonnet | proposed | 42U2 if approved | — |
| 42C2 | Barnhouse skill (`setup --skill`) | implementer / Sonnet; architect reviews text | proposed | 42C1 | Benefit unmeasured |
| 42C3 | MCP prompts | implementer / Sonnet | proposed | — | The orchestrator assigns the ADR |
| 42C4 | Workspace from the working directory (user scope) | architect note, implementer / Sonnet | proposed | 42C1 | — |
| 42C5 | `readOnlyHint` on `context_compile` | architect decision, janitor / Haiku | proposed | — | — |
| 42U2 | `ValueEnum` flags, completions, man pages | implementer / Sonnet | proposed | 42R1 | First of the `cli.rs` chain |
| 42U3 | `doctor` gaps | implementer / Sonnet | proposed | 42U2 | — |
| 42U4 | Error hints per kind | implementer / Sonnet | proposed | — | — |
| 42U5 | `#:schema` in new configs; `config path` / `validate` | implementer / Sonnet | proposed | — | Never rewrite an existing config |
| 42U7 | binstall metadata, provenance, install docs | implementer / Sonnet | proposed | 42R1 | Signing is the user's decision |

## Later

| Task | Title | Agent / model | Status | Next action |
|---|---|---|---|---|
| 42C6 | Claude Code plugin packaging | architect | later | Needs 42C2 and 42C4; publishing needs the user |
| 42C7 | Opt-in grep nudge | architect | later | Benefit unmeasurable offline |
| 42U6 | One-step first run | architect | later | — |
| usage | `barnhouse usage` report | architect, implementer | on hold | On hold by the user's choice (2026-12-14) |

## Recently done

- **Phase 41** (closed 2026-12-19). Released as 0.2.0: tag `v0.2.0` on 2026-12-18, GitHub release published 2026-12-19 with all six assets.
  - **Kept:**
    - 41a (ADR 0066)
    - 41b Part 2
    - 41e-C1 (`doctor` hint for Git's untracked cache)
    - 41e-C2 (ADR 0069)
    - 41f (ADR 0068)
    - 41f-mem (ADR 0070)
    - 41g (no index needed)
    - 41j, 41k
  - **Dropped by their written rules:**
    - 39g
    - 41b Part 1
    - 41d (`build_graph` is 5% of Django's hook and 40% of Terraform's; superseded by 42P1)
    - 41h (no gain, ADR 0071)
    - 41i (superseded by 41l)
  - **41l verdict:** "not better as written". The user accepted the corrected costs and released.
  - Details: [phase-41/README.md](phase-41/README.md), [release report](../performance/release-0.2.0-vs-0.1.0-2026-12-15.md).
- **Phase 40** (2026-12-14): see [the report](../performance/phase40-results-2026-12-14.md) and ADRs 0063–0065.
