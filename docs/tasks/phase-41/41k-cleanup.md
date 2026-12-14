# 41k — Branch, worktree and scratchpad cleanup

Agent: **Haiku**. Size S. **Ask the user before deleting anything.** No changes to the repository's files.

## What exists (2026-12-14)

- About 25 local branches: `phase-40a` … `phase-40r`, `phase-dec3` … `phase-dec7`, `phase-dec12`, `phase-fkidx`, `phase-39g`, `phase-40m`, `phase-dec6`.
  Their work reached `main` by **cherry-pick**, so `git branch --merged` does **not** list them.
- About 20 worktrees under the session scratchpad (`git worktree list`).
- The scratchpad is about **98 GB**, mostly `target-*` build directories.
- `p28-lock` is parked by decision. **Keep it.**

## Steps

1. **List every branch:**
   - Use `git cherry -v main <branch>`, where `-` lines are already on `main`.
   - Also note whether the branch has a worktree with uncommitted changes (`git -C <worktree> status --short`).
   - Show the table to the user.
2. **After the user approves:**
   - Remove each approved worktree with `git worktree remove <path>`. Use `--force` only for those the user approved and only when needed.
   - Then delete the branches with `git branch -D <name>`, one by one.
   - Then run `git worktree prune`.
   - **Never** delete `main` or `p28-lock`.
   - **Never** delete a branch whose `git cherry` shows `+` lines, unless the user says so for that branch.
3. Delete scratchpad `target-*` directories that no remaining worktree needs.
   - Keep `clones/`, `bin/` and `venv/` until the user says otherwise, because Phase 41 timing needs them.
4. Report the space freed (`du -sh` before and after).
