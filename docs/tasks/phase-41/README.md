# Phase 41 — Finish, verify, narrow: task briefs

**Proposed 2026-12-14, not approved.** Do not start a task until the user approves Phase 41 (or the task). Roadmap:
[ROADMAP.md § Phase 41](../../architecture/ROADMAP.md#phase-41--finish-verify-narrow).

Each brief is self-contained and written for a **Sonnet or Haiku** agent. The orchestrator (main agent) assigns tasks, reviews each diff
against the brief **and the code**, merges by cherry-pick one commit at a time, runs the full gate once on the combined result, writes ADRs
and reports, and pushes after the previous push's CI is green.

Line numbers drift: **find code by the quoted text (`grep -n`)**. Every gain in a brief is an estimate unless it cites a measurement.

## Shared rules

The rules of [Phase 40's README](../phase-40/README.md#how-to-work-every-task) apply unchanged (own worktree, branch and `CARGO_TARGET_DIR`
under the session scratchpad; never push, force or touch the main checkout; gate before reporting; CHANGELOG for anything visible; migrations
only as new numbered files — next is **0023**; next ADR is **0067**, 0066 is reserved for 41a). In addition:

- **Timing is a separate, exclusive step.** An agent that builds must not time. Timed runs happen with nothing else building, under
  `caffeinate -is`, order before, after, after, before, and are compared with
  `python3 -I -B scripts/phase40-compare-timed.py DIR NAME` (files `NAME-before1.json`, `NAME-before2.json`, `NAME-after1.json`,
  `NAME-after2.json`). A change counts only beyond both arms' run-to-run spread **and** 2%.
- **Check binaries before timing them**: in a shared `CARGO_TARGET_DIR` cargo can say "Finished" without rebuilding after a worktree switch.
  Compare `shasum -a 256` of before and after binaries; if equal, `touch` the sources and rebuild.
- **Merging:** cherry-pick one commit at a time; at a conflict stop, resolve by hand, `git add`, `GIT_EDITOR=true git cherry-pick --continue`.
  `CHANGELOG.md` and `docs/decisions/README.md` conflicts are "keep both"; code conflicts need reading.
- **Windows:** CI runs Windows. A bare `/x` is not an absolute path there; imports used only under `#[cfg(unix)]` must be gated too.
- zsh does not word-split `$var`: pass arguments explicitly.

## Tasks

| Task | Title | Agent | Depends on | Files it owns |
|---|---|---|---|---|
| [41a](41a-attribute-limited-freshness.md) | Finish decision 6: attribute-limited freshness (review, commit, ADR 0066, time) | Sonnet | — | `wt-dec6` worktree: `barnhouse-repositories`, `application/src/index.rs`, `ports.rs` |
| [41b](41b-discovery.md) | Finish 40m: restricted discovery (Part 2), then parallel full walk (Part 1) | Sonnet | — | `barnhouse-indexer/src/discovery*` |
| [41c](41c-time-candidates.md) | Time 39g and the finished 41a/41b candidates; adopt or drop | Haiku | 41a, 41b committed | none (measurement only) |
| [41d](41d-narrow-python-go.md) | Narrow import graphs for Python and Go edits | Sonnet | 41c (exclusive timing) | `barnhouse-knowledge/src/native/{graph,traverse}.rs`, `resolve.rs` |
| [41e](41e-profile-real-search.md) | Profile `search` on real repositories (measure first) | Sonnet | — | none until the profile says what |
| [41f](41f-cold-index-cost.md) | Cold-index cost of migration 0021's indexes | Sonnet | 41c | `index_store*`, `migrations/` only if adopted |
| [41g](41g-index-jobs-fk.md) | `index_jobs.snapshot_id` foreign key: measure, index if it pays | Haiku | — | `migrations/` (0023 if adopted) |
| [41h](41h-estimate-grouping.md) | Packet item estimates that know the grouping (opt-in) | Sonnet | — | `application/src/context*`, `barnhouse-context/src/render.rs` |
| [41i](41i-frozen-sets.md) | Phase 40 frozen-set retrieval check (orchestrator) | Sonnet | — | none (measurement only) |
| [41j](41j-docs.md) | Documentation debt from Phase 40 | Haiku | 41a–41c decided | docs only |
| [41k](41k-cleanup.md) | Branch, worktree and scratchpad cleanup (**ask the user first**) | Haiku | everything merged | none in the repository |

## Order

- **Wave 1 (parallel builds, no timing):** 41a, 41b, 41e (profile build only), 41g (code reading + test), 41h.
- **Exclusive timing slot:** 41c (39g, 41a, 41b candidates), then 41e's profile runs, then 41g's measurement.
- **Wave 2:** 41d and 41f (each then its own exclusive timing slot). 41i any time nothing else needs the CPU for long (it is CPU-heavy but deterministic).
- **Last:** 41j, then 41k (after the user says yes).

## What to report back (every task)

1. Branch, commits (id + one line), files touched.
2. Gate output: test count, failures, concurrency runs if required.
3. The decision rule written **before** measuring, the commands, the raw numbers and where the JSON is, and what was **not** measured.
4. Anything in the brief that was wrong against the code.
