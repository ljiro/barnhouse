# Task brief template and working rules

Every brief in `docs/tasks/phase-*/` follows this template, and every agent follows these rules. A brief is written for the model named in it
and must be self-contained: the agent reads `CLAUDE.md`, this file and its brief, and nothing else is required. `CLAUDE.md` is git-ignored (local),
so it is **not** in a worktree: read it from the main checkout, `/Users/liammorales/Projects/barnhouse/CLAUDE.md`.

## Roles and models (set `model` explicitly on every subagent)

Agent files live in `.opencode/agents/` (local, git-ignored). Since Phase 42 a **Sonnet** orchestrator runs the phase literally from its README,
and **Opus** is a subagent (`architect`) called at written gates.

| Role (agent file) | Model | Does | Never does |
|---|---|---|---|
| Orchestrator (`orchestrator`) | Sonnet | Picks approved tasks; verifies premises against the code; assigns ADR and migration numbers; launches agents; reviews diffs against briefs; schedules the timing lane; merges one commit at a time; updates the board, ADR rows and the handoff; asks the user | Design decisions (→ architect), large implementations, timing while builds run |
| Architect (`architect`) | **Opus** | Design notes for freshness, migrations, ranking, packet/hook/MCP text, defaults, CLI surface; rules on failed premises, reviewer disagreements, near-threshold or contradictory numbers, failed bisects; reviews agent-facing text; writes ADR drafts | Code, builds, benchmarks, merging, loosening a decision rule |
| Implementer (`implementer`) | Sonnet | Code and tests to a brief, including differential tests against the old code | Changing defaults, timing while others build, pushing |
| Quality (`quality`) | Sonnet | Behaviour-neutral refactors: de-duplication, shared helpers, splits, test kits, with a semantics table and differential tests | Changing behaviour or output text; merging copies that differ |
| Janitor (`janitor`) | Haiku | Mechanical code edits from a numbered list, one commit each, proven by the compiler and existing tests | Design choices, changing assertions or signatures, improvising after two failed attempts |
| Clerk (`clerk`) | Haiku | Runs measurement scripts, recomputes tables from raw JSON, link and doc checks, docs-only edits, inventories | Code changes, judgement calls, deleting anything without approval |
| Reviewer (`reviewer`) | Sonnet (a fresh agent) | Read-only check of a diff against its brief and the code, using the brief's checklist | Editing |

**Routing:**
- **Haiku** gets a task only when it is mechanical, its output can be checked, and it involves no design choice. Code edits go to the
  `janitor`; measurement and docs go to the `clerk`.
- **Sonnet** gets a task whose brief has a testable correctness bar. New behaviour goes to the `implementer`; refactors that keep behaviour
  go to `quality`.
- **Opus** (`architect`) writes the design note first for freshness, migrations, ranking, agent-facing text, defaults and CLI surface. It
  also settles anything the orchestrator cannot decide from the written plan.
- **Escalation triggers** (the orchestrator calls the architect):
  - a design gate
  - a premise that is false beyond a one-line fix
  - an implementer and a reviewer who disagree
  - a result within 1.5× of a decision rule's threshold, or one that contradicts an earlier report
  - two failed bisect attempts

## Brief template

```markdown
# <id> — <title>

Model: **Sonnet | Haiku** (agent: implementer | quality | janitor | clerk). Size S/M/L. Migration: none | `00NN` (assigned). ADR: none | `00NN` (assigned).
Read docs/tasks/TEMPLATE.md first.

## Why
What is wrong or missing, with the measurement or file that shows it (quote the code; line numbers drift, grep the text).

## Premise check (first step, before any change)
The claim this task rests on, and how to verify it against the code. Examples: a schema with its foreign keys, every caller of a function,
a pathspec's behaviour in this Git. If the premise is false: stop and report. Do not improvise a bigger change.

## Task
Numbered steps. The files the task owns: no one else edits them in parallel.

## Correctness bar
The tests that must exist: differential tests against the old code, real Git and not mocks where Git is involved, both MCP eras where
results change, and fresh == incremental where indexing changes.

## Decision rule (only if something is measured)
Written before measuring. Example: "adopt only if X improves beyond both arms' spread and 2%, and nothing else worsens beyond noise."

## Done when
- Code commit(s) and tests on the branch; the full gate green; the concurrency test N× if storage, hooks or indexing changed.
- A changelog fragment `changelog.d/<id>.md` if anything is user-visible.
- Your row in docs/tasks/BOARD.md set to `committed`.
- A report: commits, gate output, what was NOT measured, anything wrong in this brief.
```

## Working rules (every agent)

1. **Isolation.** Work in your own Git worktree and branch under the session scratchpad, with your own `CARGO_TARGET_DIR`. Never touch the main
   checkout, never push, never force.
2. **Commit early.** Make a WIP commit on your branch at every green test run. A usage limit or a stop must not lose work. The orchestrator
   squashes or reorders at merge time.
3. **The gate:**
   `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace`
   (with `PATH=/opt/homebrew/opt/rustup/bin:$PATH`; or `just gate`). When storage, hooks or indexing change, also run
   `cargo test -p barnhouse-cli --locked --test concurrency -- --test-threads=1` the number of times the brief says. One failure is a real bug.
4. **Shared files are not edited directly:**
   - `CHANGELOG.md`: write `changelog.d/<id>.md` instead (format: `changelog.d/README.md`).
   - `docs/decisions/README.md`: the orchestrator adds the row for the ADR number it assigned.
   - Migrations and ADR numbers: use only the number your brief assigns.
5. **Timing is a separate step, in one lane.** Nothing else may build. Run under `caffeinate -is`, order before, after, after, before, and compare
   with `scripts/phase40-compare-timed.py`. Before timing, compare `shasum -a 256` of the binaries: a shared target directory can say "Finished"
   without rebuilding. If they are equal, `touch` the sources and rebuild.
6. **Hard rules from `CLAUDE.md`:**
   - Never modify the source files of registered repositories; Git stays read-only.
   - Packet text above the footer stays byte-identical.
   - Hook text goes through `one_line`.
   - Per-edit work stays O(1).
   - Read snapshot data at the snapshot's commit.
   - New ranking features ship opt-in.
   - Never edit an applied migration.
   - Every foreign-key child column needs an index (ADR 0064).
7. **Portability:**
   - Windows CI: a bare `/x` is not an absolute path; imports used only under `#[cfg(unix)]` must be gated the same way.
   - zsh does not word-split `$var`: pass arguments explicitly.
   - Scripts run as `python3 -I -B`. Use the scratchpad, never `/tmp`.

## Merging (orchestrator)

- Cherry-pick **one commit at a time**. At a conflict, stop and resolve it by hand. Then `git add` and
  `GIT_EDITOR=true git cherry-pick --continue`.
- After resolving any conflict, run clippy before the next pick: a "clean" merge can still break the build.
- Run the full gate once on the combined result. Push only after the previous push's CI is green.
- Update `docs/tasks/BOARD.md` (`done`), and the ADR row and report links.
