# 42P5 — Migration 0015 history tables: size measurement (2026-12-21)

Brief: `docs/tasks/phase-42/42P5-history-tables.md`, Step 1 (size only; no timing, no code change, no commit, board not edited).
Agent: clerk (Haiku). Other agents were building in parallel during this run; that does not change byte counts, but it was not a timing run.

## Outcome

**The rule says: add no migration for this alone.** Under the default 0.1.0 configuration the history objects take **0.050%** of the
upgraded Django database (threshold 5%) and **40,960 bytes** (threshold 10 MB). Even with `context.similar_commits = true` they take
**1.58%** and **1.25 MiB**, still below both thresholds. Nothing here needs the user's approval, and no migration 0023 is written.

Follow-ups for the orchestrator (not done by this agent; this report is the only file written):
- `docs/decisions/0063-remove-unadopted-features.md` "Data" section: add the numbers below.
- `docs/architecture/MIGRATION_PLAN.md`: add the line "drop the 0015 history objects in the next migration needed for any other reason".
- Board row 42P5: record the outcome.

## Binaries

| Name | Source | Commit | sha256 | Build log |
|---|---|---|---|---|
| v0.1.0 | `just before-binary v0.1.0` | `d5bc06c9a512816f4140c09f0ad34cf5b20dd6cf` | `6847059a55665c81aac49364f477f5b187d485ce0b3443f121e0ce358aa5b2c9` | `<scratchpad>/p5/build-v010.log` |
| main | `just before-binary main` | `38e5f33848b812ec5f355b36186a8f7c6413f967` | `9acd492ecf3e9ffe989902d91d234e76e5fa5f61c2b1931c15b76b5271895379` | `<scratchpad>/p5/build-main.log` |

Binary paths: `<scratchpad>/p5/bin/v0.1.0`, `<scratchpad>/p5/bin/main` (scratchpad = `/private/tmp/claude-501/-Users-liammorales-Projects-barnhouse/f970f893-e290-47cf-9e0a-865be8e6dd2b/scratchpad`).
Both builds exited 0. `main --version` reports `barnhouse 0.2.0` (the Cargo version string on main). The two hashes differ.
`bh-after` (e012767) was not used.

## Corpus and configuration

- Django at `56b3b1bf02099ec86c6a4ef7ed17dd674689cedd` (HEAD verified in the copy). **Copied** from the pinned clone in `<scratchpad>/bench-cache/django`, not a fresh GitHub clone (the clone is pinned to the same commit; the brief's step 2 asked for a GitHub clone).
- Default configuration. v0.1.0 reads commit history only when `[context] similar_commits = true`: `crates/barnhouse-config/src/model.rs:185` (`similar_commits: false`), test `similar_commits_defaults_off_and_parses` (`crates/barnhouse-config/src/tests.rs:258`), and `crates/barnhouse-application/src/index.rs:965` (`if !cfg.context.as_ref().is_some_and(|c| c.similar_commits) {`, return before reading history). So the brief's step-3 second workspace applies, and was made.
- Workspace `v010-default`: `v0.1.0 init`, `repo add <django> --id django`, `index -q` (exit 0). Index status: 7,035 files, 52,583 symbols, python 2,943 files parsed.
- Workspace `v010-sim`: same, plus `[context]\nsimilar_commits = true` appended to `.barnhouse/config.toml`. History read: 2,000 commits (`HISTORY_COMMITS` = 2,000, `index.rs:162`), 7,435 changed-file rows.
- `main-default`: `main init`, `repo add`, `index -q` on a fresh database (exit 0).

## Method

1. Workspace copied with `cp -R` (`v010-default-main`, `v010-sim-main`), then opened with `main` (`repo list` migrated them; see "Problem" below).
2. Sizes from `SELECT name, SUM(pgsize) FROM dbstat GROUP BY name` (`<scratchpad>/p5/dbsizes.py`, output `<scratchpad>/p5/dbsizes.json`). Totals: `SUM(pgsize)` over all objects and the file size.
3. Object list: every name containing `history` (tables, the `history_fts_*` shadow tables, both `sqlite_autoindex_history_*`, `idx_history_commit_files_path`). The contentless FTS table `history_fts` itself is virtual and has no pages of its own; its shadows are counted.

## Results (bytes; page size 4,096)

| Database | schema | history objects | of which `history_fts_*` | % of `dbstat` total | `dbstat` total | file bytes |
|---|---|---|---|---|---|---|
| v0.1.0 default, migrated by main (`v010-default-main`) | 22 | **40,960** (10 pages) | 16,384 | **0.050%** | 81,932,288 | 82,235,392 |
| v0.1.0 with `similar_commits` on, migrated (`v010-sim-main`) | 22 | 1,314,816 (321 pages) | 270,336 | 1.575% | 83,476,480 | 83,476,480 |
| fresh `main` database (`main-default`) | 22 | 40,960 (10 pages) | 16,384 | 0.050% | 82,468,864 | 82,468,864 |

Unmigrated v0.1.0 originals (schema 15, not copied, SELECT only) for reference: the default workspace's history objects total 28,672 bytes before migration; migration 0019 added the path index and the autoindex pages that the table above counts.

Row counts after migration: default `history_state` 0, `history_commits` 0, `history_commit_files` 0. Sim `history_state` 1, `history_commits` 2,000, `history_commit_files` 7,435. Fresh `main` 0/0/0.

Per-object, default migrated copy (each 4,096 bytes): `history_state`, `history_commits`, `history_commit_files`, `idx_history_commit_files_path`, `sqlite_autoindex_history_state_1`, `sqlite_autoindex_history_commits_1`, `history_fts_idx`, `history_fts_docsize`, `history_fts_data`, `history_fts_config`.

Per-object, sim migrated copy: `history_commit_files` 339,968; `idx_history_commit_files_path` 303,104; `history_commits` 266,240; `history_fts_data` 233,472; `sqlite_autoindex_history_commits_1` 126,976; `history_fts_docsize` 28,672; the other four 4,096 each.

## Arithmetic

- Default, upgraded: 40,960 / 81,932,288 = 0.0500%. Threshold 5% = 4,096,614 bytes. 40,960 is about 1/100 of it. 10 MB = 10,000,000 bytes; 40,960 is 0.4% of that.
- Sim, upgraded: 1,314,816 / 83,476,480 = 1.575%. 5% = 4,173,824 bytes (ratio 0.31). 1,314,816 bytes = 1.25 MiB, under 10 MB.
- Escalation check (TEMPLATE.md: "within 1.5× of a decision rule's threshold"): 1.5× below 5% is 3.33%. Default 0.050% and sim 1.575% are both outside that band, so the orchestrator need not call the architect on this result.
- Fresh `main` database: 40,960 / 82,468,864 = 0.0497%.

## Decision rule (written 2026-12-19 in the brief, applied literally)

"Write migration 0023 now if the history objects take ≥ 5% of the upgraded Django database with the default 0.1.0 configuration, or ≥ 10 MB."

- Default configuration: 0.050% and 40,960 bytes. Neither threshold is met.
- **Outcome: add no migration for this alone.** Record the numbers in ADR 0063 "Data"; add the MIGRATION_PLAN line (see Follow-ups).

The sim case is informational: 1.58% and 1.25 MiB, also below both thresholds, so the outcome would be the same.

## Cost of a migration (for the decision, measured)

`pre_migration_backup` wrote `.barnhouse/state/backups/pre-migration-v15-to-v22-20261221T072606606Z.db` at 69.4 MB (`ls -la` in the scratch workspace) for the default v0.1.0 workspace whose database was 75.5 MB before migration. So any migration costs a database-sized backup on every upgrading machine, for about 40 KB of history objects in the default configuration.

## Problem observed (not investigated further)

- Running `main -w <v0.1.0 copy> index status` on the schema-15 copy failed with exit 6: `error: storage error: no such column: membership_id in SELECT repository_id, membership_id, status FROM index_snapshots WHERE id = ?1`, hint: `run barnhouse doctor`. The database stayed at `user_version` 15 and no backup was written at that point. The `v010-sim-main` copy's `index status` also exited 6 (its log was not read).
- The next command, `main -w <copy> repo list`, migrated the copy (`user_version` 22, backup written). `index -q` also ran fine after that.
- So on this path the first command can fail before the migration runs, and `barnhouse doctor` was not tried. The brief assumed "any command migrates". This is a possible upgrade-path issue for whoever owns migrations; it does not change the size numbers.
- The brief's step 4 says any command migrates; I observed that `index status` does not (it fails first).

## Deviations from the brief

- Django copied from `<scratchpad>/bench-cache/django` (pinned, same commit), not a fresh GitHub clone.
- Two sqlite3 connections: the first attempt with `mode=ro` raised `unable to open database file` on migrated copies; I opened copies read-write and only ran SELECTs. The unmigrated `v010-default` and `v010-sim` originals were opened the same way for reference numbers (SELECT only; they may have gained `-wal`/`-shm` files; they were not migrated).
- The second workspace (`similar_commits = true`) was made because the brief asks for it when the setting matters; it is reported but not used for the rule.
- A throwaway worktree was created and removed by the `just before-binary` recipe for each build. `git worktree list` afterwards shows none of mine. The main checkout is clean before this report was written.

## Not measured

- Real user databases (one Django repository only). The history size scales with commit count (cap 2,000 commits per repository) and with the number of repositories with history on; a workspace with many large repositories and `similar_commits = true` would be bigger than this sample. The rule was applied to the default configuration, which stores no history.
- Timing of migrations, backup time, `db maintain` compaction effects, rollback (`barnhouse db restore`), and `main`'s behaviour with `doctor`.
- Other repositories' shapes; WAL size under load.
- No benchmark or timing run was done (size only, as the brief says).
