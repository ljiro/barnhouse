# Phase 41 — Finish, verify, narrow: task briefs

**Proposed 2026-12-14.** The user approved the strategy, the roadmap restructure and the changelog fragments. Each task below starts
only on the user's go, and its status lives in [BOARD.md](../BOARD.md). Direction and Now/Next/Later: [ROADMAP.md](../../architecture/ROADMAP.md).
The original proposal text: [ROADMAP_HISTORY.md § Phase 41](../../architecture/ROADMAP_HISTORY.md#phase-41--finish-verify-narrow).

**How to work: [TEMPLATE.md](../TEMPLATE.md)** (roles and models, brief template, working rules, merging). It replaces the per-phase rules.
The essentials:
- Set `model` explicitly on every subagent (the Model column below). **Opus** orchestrates, **Sonnet** implements, **Haiku** measures and edits docs.
- Each brief starts with a premise check. Make WIP commits at every green test run.
- No direct `CHANGELOG.md` edits: write `changelog.d/<task>.md`.
- One timing lane, with nothing else building.
- Numbers assigned here: next migration **0023**; ADR **0066** for 41a; next free ADR **0067**. If 41f and 41g both adopt a migration, they share 0023.

Line numbers drift: **find code by the quoted text (`grep -n`)**. Every gain in a brief is an estimate unless it cites a measurement.

## Tasks

| Task | Title | Model | Depends on | Files it owns |
|---|---|---|---|---|
| [41a](41a-attribute-limited-freshness.md) | Finish decision 6: attribute-limited freshness (review, commit, ADR 0066, time) | Sonnet | — | `wt-dec6` worktree: `barnhouse-repositories`, `application/src/index.rs`, `ports.rs` |
| [41b](41b-discovery.md) | Finish 40m: restricted discovery (Part 2), then parallel full walk (Part 1) | Sonnet | — | `barnhouse-indexer/src/discovery*` |
| [41c](41c-time-candidates.md) | Time 39g and the finished 41a/41b candidates; adopt or drop | Haiku | 41a, 41b committed | none (measurement only) |
| [41d](41d-narrow-python-go.md) | Narrow import graphs for Python and Go edits | Sonnet | 41c (exclusive timing) | `barnhouse-knowledge/src/native/{graph,traverse}.rs`, `resolve.rs` |
| [41e](41e-profile-real-search.md) | Profile `search` on real repositories (measure first) | Sonnet | — | none until the profile says what |
| [41f](41f-cold-index-cost.md) | Cold-index cost of migration 0021's indexes | Sonnet | 41c | `index_store*`, `migrations/` only if adopted |
| [41g](41g-index-jobs-fk.md) | `index_jobs.snapshot_id` foreign key: measure, index if it pays | Haiku | — | `migrations/` (0023 if adopted) |
| [41h](41h-estimate-grouping.md) | Packet item estimates that know the grouping (opt-in) | Sonnet | — | `application/src/context*`, `barnhouse-context/src/render.rs` |
| [41i](41i-frozen-sets.md) | ~~Phase 40 frozen-set retrieval check~~ **dropped**: superseded by 41l | — | — | — |
| [41l](41l-release-comparison.md) | Is 0.2.0 better than 0.1.0? Measured verdict before release | Haiku runs, Sonnet upgrade test, Opus verdict | 41c | none (results and report only) |
| [41j](41j-docs.md) | Documentation debt from Phase 40 | Haiku | 41a–41c decided | docs only |
| [41k](41k-cleanup.md) | Branch, worktree and scratchpad cleanup (**ask the user first**) | Haiku | everything merged | none in the repository |

## Order

- **Now:** 41a and 41b in parallel (builds only), then **41c** in the timing lane, then **41l** (frozen sets, timing lane, upgrade test). The
  41l verdict decides the 0.2.0 release (the user's OK is still required).
- **Next:** 41d and 41e, each with its own timing slot.
- **Later:** 41f, 41g, 41h, 41j and 41k (disk space was already reclaimed on 2026-12-14; only branch pruning is left).

## What to report back (every task)

1. Branch, commits (id + one line), files touched.
2. Gate output: test count, failures, concurrency runs if required.
3. The decision rule written **before** measuring, the commands, the raw numbers and where the JSON is, and what was **not** measured.
4. Anything in the brief that was wrong against the code.
