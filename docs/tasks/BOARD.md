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
| 41a | Attribute-limited freshness (decision 6) | Sonnet, Opus review | done | `main` `7464e3c`, `980173b`, `ba7c58f`, `6d6e3cb` | — | `barnhouse-repositories`, `application/src/index.rs`, `ports.rs` | Timed in 41c: filter workload search −24..−50%, after-edit −25..−41%; costs on that workload: noop index +8..13%, first search +9..12%, cold RSS +27% at 100k. Kept (the control clause failed only on small improvements) |
| 41b | Restricted discovery (40m Part 2); parallel walk (Part 1) | Sonnet | done (Part 2); Part 1 dropped | `main` `cbc1854`; Part 1 reverted `7434f67`, `c3c4eed` | — | `barnhouse-indexer/src/discovery*` | Part 2 kept: synthetic after-edit −13..−28%, django flat. Part 1 dropped by its rule: cold index at 100k +2.4%, cold RSS +93% (gains: noop index −23%, first search −22%) |
| 41c | Time 39g, 41a, 41b | Haiku | measured | `main` `d467f3a` (raw JSON in `docs/performance/results/phase-41-timed/`) | 41a, 41b committed | none | Decisions: 39g dropped, 41a kept, 41b Part 2 kept, 41b Part 1 dropped (see 41a, 41b rows) |
| 41l | Is 0.2.0 better than 0.1.0? | Haiku, Sonnet, Opus | measured | `main` (report `release-0.2.0-vs-0.1.0-2026-12-15.md`; raw in `results/release-0.2.0/`) | 41c decided | none | Verdict by the rule: **not better as written** (unlisted costs: database +6–13%, cold-index memory +28%, unexplained). Rules 1–3 hold. User decides |
| 41e-C1 | `doctor` hint: Git's untracked cache + one `git status` (41e candidate C1) | Sonnet | committed | `phase-41e-c1` | 41e | `barnhouse-application/src/repository.rs`, `barnhouse-repositories/src/lib.rs`, `ports.rs`, `docs/guides/getting-started.md` | Warn-only check `git.untracked_cache`: off and ≥1,500 directories; detects config and the index's `UNTR` extension; stale index stat data not detected (hint text only). Not timed. Orchestrator merges |

## Next

| Task | Title | Model | Status | Branch / commit | Depends on | Files owned | Next action |
|---|---|---|---|---|---|---|---|
| rel-0.2.0 | Release 0.2.0 | Opus | done | — | The user accepts the corrected costs in the 41l report | `CHANGELOG.md`, tag | Released 2026-12-18 (tag `v0.2.0`); changelog folded
| 41d | Narrow graphs for Python and Go edits | Sonnet | measured; **dropped** by its rule | `phase-41d-measure` (report `phase41d-build-graph-share-2026-12-18.md`) | — | none | `build_graph` is 4.5% of the Django after-edit hook (13 of 285 ms) and 40% of Terraform's (70 of 173 ms), both under the 0.5 rule; premise wrong, nothing implemented. Go alone has a ceiling of ~70 ms; the user decides whether that is worth a design |
| 41e-C2 | `search` skips the untracked scan (ADR 0069) | Sonnet | measured | `phase-41e-c2` | 41e | `barnhouse-repositories/src/lib.rs`, `ports.rs`, `application/src/knowledge.rs` | Gate and concurrency 5× green. Timed (`phase-41e-c2-timed`): rule says keep. `search` p50 Django 190 → 138 ms stale-stat copy, 77 → 29 ms after one `git status`; Terraform 179 → 137 / 63 → 23 ms; synthetic 10,000 31.6 → 27.2 ms (no regression). Result bytes identical; recall for untracked files not measured. User decides keep/revert; orchestrator merges |
| 41e | Profile real-repository `search` | Sonnet | measured | `main` `7d7aa5d` | — | none | Cause: `git status` (stale index stat data + untracked scan of many directories), 90% of Django's 154 ms; no code change. Two candidates (C1 doctor/docs hint, C2 `-uno` sync, needs design note) await the user. Orchestrator merges |

## Later

| Task | Title | Model | Status | Branch / commit | Depends on | Next action |
|---|---|---|---|---|---|---|
| 39g | 32 MiB page cache on index connections | Sonnet (built), Haiku (timing) | dropped | `phase-39g` `6ac2af1` | — | Timed in 41c: cold index −16..−19% but noop-index RSS +13..65%, cold RSS +168..188% |
| 41f | Cold-index cost of migration 0021 | Sonnet | done | `main` `b2b80dc`..`daf6e4d` (ADR 0068) | 41c | Option 2 adopted (cold index −18% at 100,000 files, nothing else moves); option 3 rejected (after-edit +6.4%); memory +8.8 MB = `verifiable` path set (ADR 0068). Orchestrator merges, adds the ADR row, updates roadmap/report |
| 41f-mem | Compact freshness path set (cold-index memory) | Sonnet | committed | `phase-41f-mem` (ADR 0070) | 41f | Cold RSS at 100,000 files 39.3 → 35.4 MB (v0.1.0 30.6); freshness result identical (differential test). Orchestrator merges, adds the ADR row |
| 41g | `index_jobs.snapshot_id` foreign key | Haiku | done | `main` `47d3b58` | — | Measured: pruning 0.126 ms at 1,000 rows (< 1 ms rule), no index; allowlist reason updated. Orchestrator merges |
| 41h | Grouping-aware packet estimates (opt-in) | Sonnet | paused (stopped by the user) | `phase-41h` `1b609ca` | — | Pooled eval: no gain (recall@10 −0.003 at 2,000, identical at 8,000). Recommend not merging; finish ADR 0071 as "not adopted" or delete the branch
| 41i | Frozen sets for Phase 40 | Haiku | dropped | — | — | Superseded by 41l, which runs the frozen sets 0.1.0 vs `main` |
| 41j | Docs debt | Haiku | committed | `main` ("Document Phase 41 leftovers: ADR 0067, status and history rows") | 41a–41c decided | Done 2026-12-18: ADR 0067, ADR 0066 status, status and history rows, performance README |
| 41k | Cleanup | Haiku | done except `phase-39g` | — | — | Disk space reclaimed 2026-12-14; merged branches pruned only where `git cherry` shows nothing left |
| usage | `barnhouse usage` report | Opus design, Sonnet | on hold | — | user | On hold by the user's choice (2026-12-14) |

## Recently done

- **Phase 41 so far** (2026-12-15): 41a and 41b Part 2 kept, 39g and 41b Part 1 dropped by their written rules (41c); the 0.2.0 vs 0.1.0
  comparison and upgrade test done (41l); upgrade-guide errors fixed. 2026-12-18: 41e (cause: `git status`), 41f (option 2 adopted, ADR 0068), 41g (no index), 41j done; 41d dropped by its rule (`build_graph` is 5% of the hook on Django, 40% on Terraform). 41h is untouched.

- **Phase 40** (2026-12-14): 40a–l, 40n–r, and decisions 1–5 and 7. See [the report](../performance/phase40-results-2026-12-14.md) and
  ADRs 0063–0065. The 40j foreign-key index mistake was fixed by migration 0022 (ADR 0064).
