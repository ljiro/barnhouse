# Roadmap

Where Barnhouse is going next. Kept short on purpose: **read this first, then [docs/tasks/BOARD.md](../tasks/BOARD.md)** for the status of
every task. The full record of Phases 10–41 (what was proposed, decided and measured) is in [ROADMAP_HISTORY.md](ROADMAP_HISTORY.md).
Last revised 2026-12-14.

## Direction

Barnhouse is fast and lean on every offline measure:
- [Phase 40 report](../performance/phase40-results-2026-12-14.md): Django after-edit hook 3,587 → 434 ms; 100,000-file `context compile` −21%.
- Terse MCP text about −40%.

What is **not** shown is whether agents use it and whether it helps them. The Phase 27 pilot saw no tool calls, and the live A/B is blocked
without an API key. Since then the work has optimised what could be measured offline. The next steps, in order:

1. **Decide whether 0.2.0 is better than 0.1.0, then release it.**
   - `main` is 258 commits ahead of `v0.1.0` (`d5bc06c`) and adds migrations 0016–0022, config version 2 and removed opt-in features.
   - Real use is the only evidence available without an API key.
   - The verdict comes from a measured comparison with a rule written beforehand: task 41l.
2. **Hot paths users feel on real repositories.** Python and Go after-edit hooks (41d) and real-repository `search` (41e). They affect every
   edit and query.
3. **Evidence of use: later, on hold by the user's choice (2026-12-14).** A local `barnhouse usage` report and the live A/B.

**Priority order when nothing else decides:**
1. Correctness and freshness.
2. What blocks the release.
3. Latency on real repositories.
4. Tokens.
5. Code structure.

## Now

| Task | What | Model | Brief |
|---|---|---|---|
| 41a | Finish attribute-limited freshness (decision 6): review checklist, commit, ADR 0066 | Sonnet, then Opus review | [41a](../tasks/phase-41/41a-attribute-limited-freshness.md) |
| 41b | Finish restricted discovery (40m Part 2); Part 1 (parallel walk) after | Sonnet | [41b](../tasks/phase-41/41b-discovery.md) |
| 41c | Time 39g, 41a, 41b against `main`; adopt or drop | Haiku | [41c](../tasks/phase-41/41c-time-candidates.md) |
| 41l | Is 0.2.0 better than 0.1.0? Measured comparison and verdict | Haiku runs, Sonnet upgrade test, Opus judges | [41l](../tasks/phase-41/41l-release-comparison.md) |

## Next

| Task | What | Model | Brief |
|---|---|---|---|
| Release 0.2.0 | Only if 41l's verdict is "better" (or "better with listed costs" and the user accepts them): fold `changelog.d/`, release notes, tag after the user's OK | Opus | — |
| 41d | Narrow import graphs for Python and Go edits | Sonnet | [41d](../tasks/phase-41/41d-narrow-python-go.md) |
| 41e | Profile `search` on real repositories (measure first) | Sonnet | [41e](../tasks/phase-41/41e-profile-real-search.md) |

## Later

- 41f, the cold-index cost of migration 0021. Sonnet.
- 41g, the `index_jobs.snapshot_id` foreign key. Haiku.
- 41h, grouping-aware packet estimates, opt-in. Sonnet.
- 41j, docs debt. Haiku.
- 41k, cleanup. Haiku: done for disk space on 2026-12-14; only branch pruning is left.
- Evidence of use: a `barnhouse usage` report, then the live A/B (needs the user's budget decision).
- From the history, not scheduled: background watcher, SCIP backend, contracts as records, local embeddings, more languages
  ([Phase 32](ROADMAP_HISTORY.md#phase-32--later)).

## Open decisions (the user's)

1. Accept the standing costs of Phase 40 if 41f finds nothing better: cold index +15–24%, database +2.3%.
2. Check `setup --instructions`' Cursor `.mdc` output against a real Cursor install.
3. Still open since Phase 39:
   - after-edit hook without the repository-wide sync (ADR 0041)
   - Codex hooks
   - Claude Code plugin packaging
   - 37e via `updatedToolOutput`
4. A budget for the live A/B: an API key, or headless Claude Code under a subscription with a cap.

## How work is done (summary; details in [docs/tasks/TEMPLATE.md](../tasks/TEMPLATE.md))

- **Approval:** a task starts only when it is approved. Status lives in [BOARD.md](../tasks/BOARD.md), and an agent updates only its own row.
- **Models:**
  - **Opus** orchestrates: premises, design notes for freshness, migrations or ranking, review, merge, ADRs.
  - **Sonnet** implements to a brief with tests.
  - **Haiku** runs measurements and does docs-only or mechanical work.
  - The model is set explicitly on every subagent.
- **Definition of done:**
  - a premise check
  - a code commit with tests
  - the full gate
  - a changelog fragment in `changelog.d/`
  - WIP commits on the branch at every green test run
- **Measurement is a separate step:** one timing lane, nothing else building, a decision rule written first.
