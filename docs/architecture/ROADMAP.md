# Roadmap

Where Barnhouse is going next. Kept short on purpose: **read this first, then [docs/tasks/BOARD.md](../tasks/BOARD.md)** for the status of
every task. The full record of Phases 10–41 (what was proposed, decided and measured) is in [ROADMAP_HISTORY.md](ROADMAP_HISTORY.md).
Last revised 2026-12-18.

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

Nothing is running. Phase 41 finished and 0.2.0 was released 2026-12-18.

| Task | What | Status |
|---|---|---|
| 41a | Attribute-limited freshness | done, kept (ADR 0066) |
| 41b | Restricted discovery | Part 2 done and kept; Part 1 (parallel walk) dropped by its rule |
| 41c | Time 39g, 41a, 41b | measured: 39g dropped |
| 41l | Is 0.2.0 better than 0.1.0? | measured: **"not better as written"**: retrieval, hot paths and upgrade hold; the cost list was wrong ([report](../performance/release-0.2.0-vs-0.1.0-2026-12-15.md)) |

## Next

Nothing is queued. 0.2.0 was released 2026-12-18 with 41e (C1, C2), 41f (ADR 0068) and the compact path set (ADR 0070). Candidates, none approved:
41h is **paused, unmerged**: branch `phase-41h` (`1b609ca`) has the opt-in `grouped_estimate` flag; the pooled eval shows no gain (recall@10 −0.003 at 2,000 tokens, identical at 8,000), so by ADR 0063 it is a removal candidate, not a merge. To finish: write the result into ADR 0071 (status "not adopted"), `changelog.d/41h.md` only if merged, the single-repository note. 41d for Go only (`build_graph` is 40% of the Terraform hook; dropped by its rule), the open decisions below.

## Later

- 41h, grouping-aware packet estimates, opt-in. Sonnet.
- Evidence of use: a `barnhouse usage` report, then the live A/B (on hold by the user's choice; needs a budget decision).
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
