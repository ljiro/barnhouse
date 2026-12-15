# Task board

**The single source of task status.** Direction and priorities: [ROADMAP.md](../architecture/ROADMAP.md). How to write and run a task:
[TEMPLATE.md](TEMPLATE.md).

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
- **Model** is the model to set on the subagent: Opus, Sonnet or Haiku.
- **Branch / commit:** branches live in the repository, and worktrees under the session scratchpad. WIP commits are on the branch.

Phase 41 was proposed 2026-12-14. The user approved the strategy, the roadmap restructure and the changelog fragments. Each 41 task below still
needs its own go, unless marked `approved`.

## Now

| Task | Title | Model | Status | Branch / commit | Depends on | Files owned | Next action |
|---|---|---|---|---|---|---|---|
| 41a | Attribute-limited freshness (decision 6) | Sonnet, Opus review | committed | `phase-dec6` `035175a` (code), docs commit on top | — | `barnhouse-repositories`, `application/src/index.rs`, `ports.rs` | Orchestrator: review, add the ADR 0066 row to `docs/decisions/README.md`; 41c times it |
| 41b | Restricted discovery (40m Part 2), then parallel walk (Part 1) | Sonnet | committed | `main` `ce4abaf` + fix (`phase-41b-fix`) | — | `barnhouse-indexer/src/discovery*` | Split into clean commits; eval fresh == incremental; build Part 1 |
| 41c | Time 39g, 41a, 41b | Haiku | proposed | — | 41a, 41b committed | none | Timing lane only: run the plan in the brief |
| 41l | Is 0.2.0 better than 0.1.0? | Haiku, Sonnet, Opus | proposed | — | 41c decided | none (results and report only) | Decision rule is in the brief; replaces 41i |

## Next

| Task | Title | Model | Status | Branch / commit | Depends on | Files owned | Next action |
|---|---|---|---|---|---|---|---|
| rel-0.2.0 | Release 0.2.0 | Opus | proposed | — | 41l verdict, user's OK | `CHANGELOG.md`, tag | Fold `changelog.d/`, release notes |
| 41d | Narrow graphs for Python and Go edits | Sonnet | proposed | — | — | `knowledge/src/native/{graph,traverse}.rs`, `resolve.rs` | Measure `build_graph`'s share first |
| 41e | Profile real-repository `search` | Sonnet | proposed | — | — | none until a cause is known | Profile Django and Terraform |

## Later

| Task | Title | Model | Status | Branch / commit | Depends on | Next action |
|---|---|---|---|---|---|---|
| 39g | 32 MiB page cache on index connections | Sonnet (built), Haiku (timing) | committed | `phase-39g` `6ac2af1` | — | Timed in 41c |
| 41f | Cold-index cost of migration 0021 | Sonnet | proposed | — | 41c | Measure the options in the brief |
| 41g | `index_jobs.snapshot_id` foreign key | Haiku | proposed | — | — | Measure pruning at 1,000 rows |
| 41h | Grouping-aware packet estimates (opt-in) | Sonnet | proposed | — | — | Pooled eval, flag off vs on |
| 41i | Frozen sets for Phase 40 | Haiku | dropped | — | — | Superseded by 41l, which runs the frozen sets 0.1.0 vs `main` |
| 41j | Docs debt | Haiku | proposed | — | 41a–41c decided | Partly done by the restructure (roadmap split, board); see the brief |
| 41k | Cleanup | Haiku | in progress | — | — | Disk space reclaimed 2026-12-14; merged branches pruned only where `git cherry` shows nothing left |
| usage | `barnhouse usage` report | Opus design, Sonnet | on hold | — | user | On hold by the user's choice (2026-12-14) |

## Recently done

- **Phase 40** (2026-12-14): 40a–l, 40n–r, and decisions 1–5 and 7. See [the report](../performance/phase40-results-2026-12-14.md) and
  ADRs 0063–0065. The 40j foreign-key index mistake was fixed by migration 0022 (ADR 0064).
