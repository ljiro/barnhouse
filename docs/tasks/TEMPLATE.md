# Task brief template and working rules

Every brief in `docs/tasks/phase-*/` follows this template, and every agent follows these rules. A brief is written for the model named in it
and must be self-contained: the agent reads `CLAUDE.md`, this file and its brief, and nothing else is required. `CLAUDE.md` is git-ignored (local),
so it is **not** in a worktree: read it from the main checkout, `/Users/liammorales/Projects/barnhouse/CLAUDE.md`.

## Roles and models (set `model` explicitly on every subagent)

| Role | Model | Does | Never does |
|---|---|---|---|
| Orchestrator | Opus | Checks a brief's premises before assigning it; writes design notes for anything touching freshness, migrations or ranking; assigns ADR and migration numbers; reviews diffs; merges; bisects regressions; writes ADRs and reports; asks the user | Large implementations itself |
| Implementer | Sonnet | Code and tests to a brief, including differential tests against the old code | Changing defaults, timing while others build, pushing |
| Clerk | Haiku | Runs measurement scripts, recomputes tables from raw JSON, link and doc checks, docs-only edits, inventories | Code changes, judgement calls, deleting anything without approval |
| Reviewer | Sonnet (a fresh agent) | Read-only check of a diff against its brief and the code, using the brief's checklist | Editing |

**Routing:**
- **Haiku** gets a task only when it is mechanical, its output can be checked, and it involves no design choice.
- **Sonnet** gets a task whose brief has a testable correctness bar.
- **Opus** writes the design note first for freshness, migrations or ranking.

## Brief template

```markdown
# <id> — <title>

Model: **Sonnet | Haiku**. Size S/M/L. Migration: none | `00NN` (assigned). ADR: none | `00NN` (assigned).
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
   (with `PATH=/opt/homebrew/opt/rustup/bin:$PATH`). When storage, hooks or indexing change, also run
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
