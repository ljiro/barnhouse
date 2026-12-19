# 42P3 — Freshness labels from `working_state`, not a full `inspect`

Model: **Sonnet** (`implementer`). Size S. Migration: none. ADR: none (no behaviour change; the architect's note is below). Read
[TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why
Scout report 2026-12-19; the orchestrator checked the decisive lines.
- **`fn freshness` asks for more than it uses.** It is in `crates/barnhouse-knowledge/src/native.rs`:
  ```rust
  let live = self.git.inspect(&repository.root).ok();
  let (mut state, mut detail) =
      classify_index_freshness(current.as_ref(), live.as_ref(), &self.parser_version);
  ```
  `classify_index_freshness` (`crates/barnhouse-domain/src/index.rs`) reads only `g.head_commit` and `g.changes` (`.is_clean()`). It never
  reads `branch`, `upstream`, `default_branch` or `remotes`.
- **`inspect` costs three Git processes.** `GitCli::inspect` (`crates/barnhouse-repositories/src/lib.rs`) runs:
  1. `git status` (through `inspect_status`);
  2. `git symbolic-ref -q --short refs/remotes/origin/HEAD` (default branch);
  3. `git config --local --get-regexp ^remote\..*\.url$` (remotes).
- **`working_state` already returns just what is needed.** `GitCli::working_state` runs only `self.status(&root)` and returns
  `WorkingState { head_commit, changes, paths }` (`ports.rs`). The trait's default implementation calls `inspect`, so fakes keep working.

So every labelled query pays two extra Git processes per repository, about 0.7–1.6 ms each (39a profile), for fields nobody reads.

## Architect note (freshness)
The labels must be **identical**. `working_state` takes `head_commit` and `changes` from the same `self.status(&root)` call as
`inspect_status`:
- the same `--untracked-files` mode for the same inspector, including ADR 0069's `without_untracked_scan` copy;
- the same status reuse (`status_once` / `status_max_age`).

Nothing about when a label says Fresh, Stale or Dirty may change.

## Premise check (first)
1. `GitSnapshot::head_commit` and `WorkingState::head_commit` have the same type and the same meaning in every case:
   - detached HEAD;
   - unborn branch (no commits yet);
   - a normal branch.

   If they can differ in any case, stop and report.
2. `GitCli::working_state` and `inspect_status` both call the same `self.status(&root)`: quote both.
3. List the other non-test callers of `.inspect(`:
   - `application/src/index.rs` `status`;
   - `application/src/repository.rs` `observe` and `register`;
   - `application/src/agent.rs` `repository_state`.

   For each, list the fields of the result it reads. **Change none of them in this task.** Name in the report the ones that read only
   HEAD, changes or paths: those are follow-up candidates for the orchestrator.

## Task
1. Let `classify_index_freshness` take only what it reads: either `Option<&WorkingState>`, or a small struct holding `head_commit` and
   `changes`. Adapt every caller. Its outputs must not change.
2. `fn freshness` calls `self.git.working_state(&repository.root)` instead of `inspect`.

## Correctness bar
- **Differential test with real Git repositories.** For each of these states, the old path (`inspect` → classify) and the new path give the
  same `(IndexFreshness, detail)`:
  - clean;
  - a tracked file modified;
  - untracked files only;
  - staged changes;
  - detached HEAD;
  - unborn branch;
  - HEAD moved since indexing;
  - the `without_untracked_scan` inspector with only untracked changes.
- **A counting fake inspector:** `freshness` calls `working_state` once per repository per query and never calls `inspect`.
- The gate passes, plus `just concurrency 3` (labels are computed in hooks and searches).

## Timing (timing lane, after 42P0; together with 42P2 if possible)
`search` p50 on Django and Terraform with `--git-state refreshed`, before and after, 3 runs per arm.
- **Keep** unless `search` is slower beyond the before-runs' spread plus 2%. The change removes work and adds no code, so a neutral result is
  enough to keep it.
- **Report** the p50 difference either way.

## Done when
Gate green, timed, board row `measured`. No changelog fragment unless the timing shows a gain (then `changelog.d/42P3.md`, Changed: "fewer
Git processes per query").
