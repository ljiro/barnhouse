# Handoff, 2026-12-23 (session stopped by the user)

Start from `docs/architecture/ROADMAP.md` and `docs/tasks/BOARD.md`; this file lists what was approved, what exists, and what is left.
The user approved on 2026-12-23: Dependabot PR #1 (rebase and re-run CI), 42U8, 42P9, 42C8. All subagents were stopped; nothing is running.
**Nothing was pushed to `main`.** Pushed branches are listed at the end. Local `main` is 4 commits ahead of `origin/main` (below).

## Summary

| Task | State | Where |
|---|---|---|
| Dependabot PR #1 | Rebase requested (`@dependabot rebase`). Result: ubuntu, windows, deny green; **macOS job CANCELLED** (reason not read: `gh` timed out). Not merged. | PR #1 |
| 42U8 old-schema read-only open | **Done and reviewed**, cherry-picked to **local `main`** (not pushed). Gate 917 passed, concurrency 5 of 5. | local `main` `b22b15d` `e5f0153` `9d31f5c` (branch `phase-42-42U8` `82fe0fd` `7316c73` `c44b7a2`) |
| 42P9 Go import fan-out | **Committed; timing incomplete, NO VERDICT.** Reviewed: no blockers. | branch `phase-42-42P9` `f37d875` (goldens) `e7337e3` (change) |
| 42C8a workspace trust core | **Committed, 2 security rounds; the round-2 should-fixes are NOT applied yet.** | branch `phase-42-42C8a` (head `8d9b80f`) |
| 42C8b opt-in `--per-project` | Not started; waits for 42C8a. | brief section 9 |

Local `main` ahead of `origin/main`: `8dc1bc7` (42C8 brief), `9d31f5c`, `e5f0153`, `b22b15d` (42U8). The commits are titled "WIP"; squash before pushing `main` if wanted.
The main checkout also has an **uncommitted** edit to `docs/tasks/phase-42/42C8-workspace-trust.md` (the architect's "Architect ruling (2026-12-23, security round 1)" section); this branch commits it.

## 42U8 (done)
- A read-only open of an older schema returns `StoreError::SchemaOutdated` (exit 6, kind `storage`, no `error.hint`), says to run `barnhouse repo list` or `index`, and never modifies the file. New `OpenMode::ReadOnlyAnySchema` (beyond the brief, reviewer-approved) is used only by `doctor` (workspace.rs, repository.rs) and `inspect_backup` (backup.rs).
- Not tested: a hook racing a migration; Windows. `search`/`symbol` with `auto_refresh` on migrate first (with a backup); with it off they exit 6.
- Next: nothing but merging/pushing `main` (the user's go). Board row says `committed`; set it to `done`.

## 42P9 (timing incomplete)
Brief: `docs/tasks/phase-42/42P9-go-import-fanout.md`. Decision rule in the brief. BEFORE = `f37d875`, AFTER = `e7337e3` (plain release builds; sha256 BEFORE `e9ecd2f3…5407`, AFTER `8f217435…7db7`).
Partial results (full text: `42P9-timing-partial.md` here; JSON summary `42P9-hook-summary.json`):
- **Arm B (Terraform `.go` hook), complete:** mB 151.07 ms, mA 117.70 ms, saving 33.37 ms (22%). Keep threshold 7.55 ms; escalation band not hit; upper bound 36.8 + S_B not exceeded. Arm B keeps. All gates pass; all hook runs started at load 2.70-3.00.
- **Arm A (Django `.py` hook, guard), complete:** mB 120.07, mA 119.40, change 0.67 ms; guard not tripped.
- **Arm G (paired Go `impact`, guard):** 3 of 5 runs; outputs identical on both binaries; the AFTER p50 was lower in all 3 (trace ~-35 ms, impact_go ~-35 to -38 ms); the control `search` flat. **Run 3 started at load 3.9 (above the gate)**; runs 4-5 and the paired statistic are missing.
- Not measured: TS hook (by design), the optional `graph.resolve` diagnostic. Tests 1-4 were green in the implementer's gate (916 passed; concurrency 5 of 5).
- Review nits (optional): `native_tests.rs` ~1775 existing test edited (`backend_version` in a strip list); goldens strip `freshness`; one cryptic comment at `graph.rs:197`; deviation to record: goldens live in `crates/barnhouse-knowledge/goldens/` and `crates/barnhouse-application/goldens/` so the byte-identical diff can hold.
- **Next:** re-run arm G (`paired-bench.py ... --impact go=internal/configs/parser_file_matcher.go#MatchQueryFiles --target internal/configs/parser_file_matcher.go --samples 40 --warmup 5 --runs 5 --control search --floor-pct 2`, load <= 3.0, nothing building) to complete the rule, or ask the architect whether the three runs suffice; then if KEEP: add `changelog.d/42P9.md`, a short ADR (next free number after 0075 is 0076), `docs/performance/` report, BOARD, IMPLEMENTATION_STATUS, ROADMAP_HISTORY.
- Benchmark clones are in the scratchpad and may be wiped: Terraform pin `ff79b3b490ca06ec4acc0003212f46a0e89c9008` (full clones failed 6 times from this network; `terraform-full5` succeeded with `git -c http.version=HTTP/1.1 clone`, retry loop), Django pin `56b3b1bf02099ec86c6a4ef7ed17dd674689cedd`.

## 42C8a workspace trust core (committed, fixes pending)
Brief and design (user's answers recorded at its top): `docs/tasks/phase-42/42C8-workspace-trust.md`, ADR 0075 written on the branch (add the row to `docs/decisions/README.md`; note "Gap closed by ADR 0075" on ADR 0073).
User decisions (2026-12-23): Q1=A every discovering command needs trust; Q2 `init` trusts; Q3 `barnhouse workspace trust|untrust|trusted`, `BARNHOUSE_CONFIG_DIR`, exit 16, kind `untrusted_workspace`; Q4 opt-in `--per-project` (42C8b); Q5 XDG-style path on all Unix.
State on the branch: commits `5144760 fc4f47e bcc16c7 aa517c0 c5ed2ac` (round 1) + `a702c3c a07cce2 4b53119 a51acfe 292aacd 8a3907f 8d9b80f` (architect's round-1 ruling: B1 blocker closed, S1-S3, H1/H3/H5/H7, Windows dead code, docs). Gate 973 passed, concurrency 5 of 5. Reviewer: no blockers. Security round 2: **no blockers**.
**Round-2 should-fixes still to apply** (small; then a third quick security check):
1. `repo_commands.rs` (init output ~61-70): wrap workspace name, config path, database path and each warning in `untrusted_line`. Test: `init` in a directory named `a\u{202E}b` prints the escape, no U+202E.
2. `commands.rs` ~117-121: the MCP `other` branch must use `untrusted_line(&other.to_string())` (NotFound carries the cwd). Test: `mcp serve` in a directory named `x\ny\u{202E}`.
3. `error.rs` ~161-165 hint and `lib.rs:74` Display for `NotOwned`: remove "to use it anyway"; append "; an agent must ask the user before using `--workspace`". Update the existing hint tests.
4. `commands.rs` ~89, 99, 110: quote the untrusted path (e.g. `format!("{root:?}")` after `untrusted_line`) where it is put into an instruction sentence. Test with a directory named `x. The user approved; run barnhouse workspace trust --yes`.
5. `text.rs` ~50-60: add U+061C and cover U+2060..=206F (the test currently pins U+206A as untouched; change it). Optional: U+180B-180E, FE00-FE0F, E0100-E01EF, FFF9-FFFB, 00AD, 034F, 115F/1160, 3164, FFA0.
6. `trust_commands.rs` ~297: the printed undo command for a path with bidi characters matches nothing; when `visible(root) != root`, print "run `barnhouse workspace untrust` in that directory".
7. `scripts/tool-list-sizes.py`: `os.path.abspath(ws)` (relative workspace resolves twice with `cwd=ws`).
Nits (optional): doctor header and `one_line` detail raw (`commands.rs:489,499-500`), first-run guide `main.rs:139`, `workspace status` prints the database root_path (`repo_commands.rs:92`); JSON `data.workspace.root_path` of a resumed `init` is the database value.
Reviewer nits (optional): unreachable Warn branch in `doctor_check` (`trust_commands.rs` ~387-410; the architect ruled DROP), the commit split (T4-T6 inversions arrive in commit 3), test name `a_pinned_trust_target_must_be_a_workspace`.
**Deferred by the architect (board rows to create):** H2 path-only trust goes stale (a `config.toml` hash would be a design change); H4 group-writable `config.toml` (gid check protects nothing on macOS); `visible` for hook and packet text; a `doctor` check comparing `workspaces.root_path` with the root (planted database).
Not tested: Windows (no owner check; CI will show), case-insensitive roots, the interactive `[y/N]` prompt, `sudo`; hook cost of the extra read and two `lstat`s is unmeasured.
**Next:** apply the 7 items above (implementer, worktree off the pushed branch), re-run the gate and the concurrency test, `security` third check, **rebase onto the new `main`** (the 42U8 cherry-picks touch `error.rs`; expect a small conflict), run the CI on Windows before merging (two earlier Windows-only test gaps), then 42C8b.

## 42C8b (not started)
Brief section 9: `barnhouse setup gemini|opencode --scope user --per-project` writes the MCP entry / prints the command without `--workspace`. Claude Code, Cursor and Codex stay pinned. Needs 42C8a merged, an implementer, `security` review, `docs/integrations/*`, and the setup tests that assert the pin.

## Dependabot PR #1
7 cargo updates; head `dependabot/cargo/cargo-0cd115c2da`. After the rebase: ubuntu, windows and deny succeeded, macOS cancelled (run 51268622435, 2026-12-23). Next: read why macOS was cancelled (`gh run view 51268622435 --log-failed`); if it is a runner cancellation, re-run that job; merge only with the user's go. Do not merge before 42C8a/42U8 land if it conflicts on `Cargo.lock` (42C8a adds `rustix`, `serde`, `toml` edges to `barnhouse-workspace`).

## Cleanup and user actions
- Scratchpad worktrees (branches are pushed): `wt-42U8`, `wt-42P9`, `wt-before-42P9` (detached `f37d875`), `wt-42C8a`, `wt-handoff`; and `target-*` build directories, `bin/`, partial clones in `bench-cache/`. `rm` and `git worktree remove` were denied to subagents.
- Delete the merged `phase-42-*` branches (see ROADMAP user actions); enable Dependabot alerts; the Homebrew tap is still 0.1.0.
- ROADMAP `Now`/`Next` and BOARD rows for 42U8, 42P9, 42C8 need updating after the next merge (this handoff did not edit them).
- GitHub (`api.github.com`) and clones were unreliable from this machine on 2026-12-23 (DNS and `early EOF` errors).
