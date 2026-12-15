# 0.2.0 upgrade test (task 41l, step 5)

Binaries: v0.1.0 (`d5bc06c`, sha256 a602b8e6…) and main `ead5e99` (sha256 df158ae5…), prebuilt, not rebuilt.
Workspace: 100,000 synthetic TypeScript files from `scripts/scale-benchmark.py`'s generator (`gen.py`), isolated
directory and `HOME` under the scratchpad, real 0.1.0 `init` (config `version = 1`), indexed by 0.1.0.
Machine: macOS, APFS. Logs: `log-steps-1-4.txt` (steps 1–4), `log-step-5-guide.txt` (guide, literally), `log-extra.txt`.

## Rule 3 (upgrade path)

| Item | Result |
|---|---|
| Every migration applies | PASS. schema 15 → 22; 0016 prune_indexes, 0017 unverified_files, 0018 snapshot_membership, 0019 lookup_indexes, 0020 delivery_agents, 0021 hook_query_indexes, 0022 restore_symbols_snapshot_index (7 of 7; repeated on 5 fresh copies) |
| Pre-migration backup exists | PASS. `.barnhouse/state/backups/pre-migration-v15-to-v22-<UTC>.db`, 517,873,664 B (database 530,874,368 B; `VACUUM INTO` compacts), opens, schema 15, 100,000 files, integrity ok |
| Queries answer afterwards | PASS. `search loadUser5`: 20 items, same set and order as 0.1.0. `context compile`: same 18 code files in the same order; packet is shorter (1,296 vs 1,797 est. tokens; 8 related files vs 30), the documented one-pass/early-stop change. `search` of an absent symbol: "No results." MCP: new tools answer, all 11 old names → `-32602 unknown tool` |
| `config migrate --dry-run` shows v2 change; v1 file loads first | PASS. Dry run: `Removes: indexing.incremental, indexing.watch_files`, `version = 1 → 2`. Before migrating, main ran `config show`, `doctor`, `index`, `search`, `compile` on the v1 file; the file's sha256 was unchanged by all of them and by `--dry-run`. `--yes` wrote v2, backup at `.barnhouse/backups/config/<time>/config.toml` (identical to the original); a second `--dry-run` says "already version 2". 0.1.0 then refuses the v2 file (exit 3) |
| Migration wall time and backup size reported | PASS. See below |

Numbers:
- First `barnhouse index` with main on the 0.1.0 workspace: 11.3 s wall (9.2 s on the guide run); the indexer reports 7.3 s, "0 parsed, 100000 reused"; peak RSS 192 MB. A second index: 2.2 s.
- Migration alone (3 fresh copies, `repo status app`, timestamps from `schema_migrations.applied_at`): backup + 0016 ≈ 2.9–3.1 s from the backup's timestamp to 0016 recorded; 0017–0022 ≈ 1.0 s (1.015, 1.011, 1.000); about 4 s in all. (`repo status` itself took 9.2 s wall because it also checks the working tree of the 100,000 files.)
- Database: 530,874,368 B → 584,966,144 B (**+10.2%**; 1 snapshot, so not extra snapshot data). A fresh main cold index of the same repository: 584,790,016 B (upgraded is +0.03% over fresh). The "+2.3%" known cost does not hold for this synthetic 100,000-file workload.
- `PRAGMA integrity_check`: ok (v0.1.0 db, upgraded db, backup, fresh main db). `PRAGMA foreign_key_check`: no rows (v0.1.0 and upgraded db; fresh main db). `barnhouse doctor` on the upgraded db: Healthy, schema 22, 585.0 MB.
- Rollback: with 0.1.0, `db restore <backup> --yes` works (5.2 s); `doctor` Healthy, schema 15, memories intact. Restoring the same backup with main re-migrates it to 22 (confirmed; leaves another pre-migration backup).

## docs/guides/upgrading.md followed literally: wrong, missing or misleading

Wrong:
1. Step 1 and "Rolling back": "migrations 0016–0020" and the file name `pre-migration-v15-to-v20-<UTC>.db`. Real: 0016–0022 and `pre-migration-v15-to-v22-<UTC>.db`. The literal command fails: `not a usable backup: database not found`. Same stale `v15-to-v20` in CHANGELOG.md (Rolling back bullet) and "0016–0020" in docs/operations/database.md line 18; step 1 does not describe 0021/0022.
2. "a copy the size of the database": the backup is 2.4% smaller (compacted); the database itself grows 10.2% on upgrade.

Missing:
3. Disk: the upgrade needs room for the backup plus the ~10% growth (≈ 1.1 GB for a 531 MB database). Backups are never cleaned: every migration, every `db restore` (`pre-restore-*.db`, 566 MB here) leaves a database-sized file in `.barnhouse/state/backups/`. Two restores gave 4 files, 2.1 GB. No word on deleting them.
4. Rolling back does not undo step 2: `.claude/settings.json` and `.mcp.json` still point at the 0.2.0 binary with the new hooks, and 0.1.0 `doctor` warns "hooks are out of date; run `barnhouse setup claude-code` again". Missing step: re-run `barnhouse setup claude-code` with the 0.1.0 binary, or restore from `.barnhouse/backups/setup/<time>/`.
5. Step 4: `barnhouse memory search --scope package` prints only id, status, type and title, not the package path the step tells you to check; the path is in `--json` (`scope.path`) only.
6. Step 5/`config migrate` prompts; non-interactive use needs `--yes` (guide does not say; the prompt was not tested).

Misleading:
7. Step 5: "a version 1 file keeps loading, with warnings for keys that do nothing". The 0.1.0 default file has `incremental = true`, `watch_files = false` (default values), which give no warning (`doctor` says "no deprecated or unused settings"), yet `config migrate` lists them as removed. Warnings appear only for non-default values.
8. A 0.1.0 binary reading the upgraded database says "schema version 16 is newer than this build supports (15)", not 22 (it reports the first unknown version). Harmless, but the number looks wrong.

Verified correct: Before-you-start export/import commands; step 2 (hooks reported out of date by `doctor`, one `async` hook group `Read|Grep|Glob|Bash` after setup, `doctor` clean afterwards); step 3 (11 old names); config backup location; "restoring with 0.2.0 would migrate the copy again"; "about 3 s" backup time (3.0 s here at 531 MB).

## Not tested
- Claude Code itself (2.1.119+, async behaviour), the interactive `config migrate` / `setup` prompts, `barnhouse memory import` of memories that were really lost (the backup already held them, so import reported "unchanged").
- Step 1's claim that files count as unchecked until the first index run (no timing of queries before it).
- `task_update` with `start: true` and `trace` over MCP with the new argument names (names only checked as known/unknown).
- Windows/Linux; databases with real memories/activity at scale; any workspace other than the synthetic one.
- Cold-index time: an extra fresh main index of the same repo took 539.7 s wall but only 28 s CPU and 25.7 s by the indexer's own clock, so the machine slept during it (not run under `caffeinate`); that wall time is not a measurement and is not used. The 0.1.0 cold index of the same tree took 19.9 s wall (single run, not a timing lane).
