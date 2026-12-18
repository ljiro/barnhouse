# ADR 0069: `search` does not scan for untracked files before it answers

- Status: implemented (0.2.0, unreleased); timed 2026-12-18 and kept: clean-tree `search` p50 Django 190 → 138 ms (stale clone) and 77 → 29 ms (after one `git status`), Terraform 179 → 137 and 63 → 23 ms, synthetic 10,000 files 31.6 → 27.2 ms ([report](../performance/phase41e-c2-timed-2026-12-18.md))
- Date: 2026-12-18
- Phase: 41 (41e candidate C2, approved by the user)

## Context

[41e](../performance/phase41e-real-search-2026-12-18.md) found that `search` on Django and Terraform spends most of its time in the one
`git status --porcelain=v2 --branch -z --untracked-files=normal` of the pre-query freshness sync (ADR 0015, ADR 0048): 90% of Django's 154 ms and 81%
of Terraform's 76 ms. Part of that is the untracked-file scan, which visits every directory (Django 3,277, Terraform 2,659; the 10,000-file
synthetic tree 102): about 48 ms on Django and 42–52 ms on Terraform against 4.5 ms on the synthetic tree. With a refreshed index, `git status -uno` was
11.7 ms on Django and `-uall` 58.3 ms. The report's estimate for `search` was about 45 ms on Django and 35 ms on Terraform (from the Git call alone; not
measured as a `search` run).

## Decision

1. **What changes.** The pre-query sync and the freshness labels of **`search` only** (the `search` operation of `LocalKnowledgeService`, which the CLI
   `search` command and the MCP `search` tool call) use `--untracked-files=no`. A file Git does not track yet, created after the last index, is **not
   found by `search`** until `barnhouse index`, a hook refresh of that file, `barnhouse watch`, or a query that still scans (below). If HEAD moved or
   more than 256 files changed, the sync still does its incremental walk, and that walk indexes untracked files as any full run does; so a new
   untracked file may become searchable earlier than the rule promises, never later.
2. **What does not change.**
   - **Tracked files.** A modified, deleted, renamed or staged tracked file is still reported by the status, compared with the index by size and
     mtime, and re-indexed before the answer (ADR 0015); hidden changes still follow ADR 0066 (assume-unchanged, skip-worktree and the files
     conversion attributes reach are checked directly).
   - **Every other command.** `symbol`/`lookup`, `trace`, `impact`, `context file`, `context compile`/`expand`, `index`, `watch`, `index status`,
     `repo status` and the hooks keep `--untracked-files=normal`; the queries and `watch` still list, discover and index untracked files first.
   - **Output.** No text is added to or removed from any result, and no packet text above the footer is touched (`search` is not a packet). The
     `freshness` label of `search` evidence does not cover untracked files: it was `fresh` for a tree with untracked files that the sync had
     indexed, and is `fresh` now for the same tree whose untracked files it has not looked at. Because the label is per repository and was never
     per file, a footer note on every `search` would be noise and would change the output of the commonest query; this ADR, `docs/api/cli.md` and the changelog say it instead.
     A tree whose tracked files are clean but which has untracked files was labelled `dirty` (when the sync could not index them: more than
     1,000 of them, ADR 0015) and is now labelled `fresh`; the label means "the tracked content and the index agree".
3. **How, narrowly.** A new default method `GitInspector::without_untracked_scan(&self) -> Self` (default: a plain copy, so fakes and other
   implementations keep scanning). `GitCli` implements it with a `scan_untracked` field; `status()` passes `--untracked-files=no` instead of `normal`.
   The stored status of one query (ADR 0048) is keyed by root **and** scan mode, so a status taken without the scan can never answer a look that needs
   it, in either order. `with_backends_warned` takes an `UntrackedFiles::{Scan, Skip}` argument: `search` passes `Skip`, every other caller `Scan`.
   `GitInspector::untracked_paths` still lists untracked files (the sync only calls it when the status reported some, so it is not called in this mode).
   No configuration key, no migration, no change to a default for any other command.
4. **Why `-uno` is enough.** The sync decides from `WorkingState.changes.untracked == 0` that there is nothing to look for
   (`detect_changes`); `-uno` reports none, so the sync keeps its tracked-file checks and skips the listing. Snapshots a refresh or walk records in
   this query have `dirty` set from the tracked state only; a later query that scans sees the untracked files itself, so no label is lost.

## Consequences

- A user who creates a file and immediately runs `barnhouse search` (CLI or MCP) for a symbol in it does not find it. In an agent session the edit
  hook refreshes files the agent writes (they are re-indexed whether tracked or not, within 1.5 s), so the common case is unaffected; a file created
  by a shell command or a code generator is the case that changes. `barnhouse index`, `barnhouse watch`, or any of `symbol`, `trace`, `impact` or
  `context` finds it, and `git add` does not matter (it makes the file tracked, so `search` sees it as a tracked change).
- Costs and gains are Git's: on a tree with few directories (the synthetic one) the saving is small; on one with thousands of directories it is the
  untracked scan; on a stale index the `refresh` cost stays (41e section 4a).
- `fresh == incremental` (ADR 0034) is untouched: no indexing code changed, only which files a sync decides to look at; the walk and refresh are
  the same functions.

## Tests

- `GitCli` against real Git: tracked changes reported and untracked ones not, `untracked_paths` still lists them, a shared status never answers a look
  with the other scan mode.
- Application, real Git and a real workspace: a tracked edit is found and labelled `fresh` while a new untracked file made at the same time is not found
  by `search`; it is found after `index`. A fresh workspace with a new untracked file: `lookup` and `impact` find it without an index.

## To time (not done here)

`search` p50 on Django and Terraform with `scripts/scale-benchmark.py --repo` as in Phase 40/41e (before: `main`; after: this branch), same pinned clones
(Django `56b3b1bf`, Terraform `ff79b3b4`), order before/after/after/before. Caveat from the 41e report: fresh harness clones have stale index stat data
(Django 3,501 racy entries) whose `refresh` cost (about 80 ms) stays in both arms; run once more after one plain `git status` in each workspace to see the
untracked-scan part alone. Also confirm the synthetic 10,000-file `search` does not regress.
