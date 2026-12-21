# Upgrading from 0.1.0 to 0.2.0

This is the [CHANGELOG](../../CHANGELOG.md) upgrade notes in the order you
need them. Nothing here is new information: when this page and the
CHANGELOG disagree, the CHANGELOG is right. 0.2.0 was released 2026-12-18 (tag `v0.2.0`).

## Before you start

- Stop any agent that uses the workspace. The first command below migrates
  the database.
- Free disk space for one copy of the database: the automatic
  pre-migration backup (`VACUUM INTO`) is as large as the database
  (about 3 s for a 571 MB, 100,000-file database).
- Export your memories if you may want to roll back (see
  [Rolling back](#rolling-back)): `barnhouse memory export`.

## Steps

1. **Install the new binary and run `barnhouse index` once.** It backs up
   and migrates the database (migrations 0016–0022, automatic), then walks
   each repository so that queries no longer compare every file with the
   working tree. Until that index run, every file counts as unchecked, as
   it did in 0.1.0. What the migrations add: 0016 three indexes; 0017 which
   files a query must check itself; 0018 lets a refresh change the current
   file list in place; 0019 two lookup indexes; 0020 per-agent deliveries (a subagent is given what its parent already got); 0021 an index on `symbol_calls.callee` and a stored specifier stem on imports; 0022 restores the symbols index that 0021 dropped ([ADR 0064](../decisions/0064-foreign-key-child-indexes.md)). Details and timings:
   [database operations](../operations/database.md).
   Plan for disk: the upgraded database is about 10% larger than the 0.1.0 one (530.9 MB to 585.0 MB for the synthetic 100,000-file tree), and each migration or restore leaves a database-sized copy under `.barnhouse/state/backups/`. `barnhouse doctor` (`backups.size`) warns when the copies outgrow the database; once you no longer need to roll back, run `barnhouse db maintain --prune-backups` (add `--dry-run` to list them first), which keeps the newest two of each kind.
2. **Run `barnhouse setup claude-code` again** (with the same `--scope`)
   and accept the diff. Read, search and command hooks now run in the
   background (`async`). `barnhouse doctor` reports hooks that are out of
   date. Use Claude Code 2.1.119 or later (ADR 0042). See
   [Claude Code integration](../integrations/claude-code.md).
3. **Rename MCP tools in permission allowlists and scripts.** The 11 old
   tool names are gone and fail as unknown tools. Use
   `mcp__barnhouse__barnhouse_status`, `…_search`, `…_trace` and
   `…_task_update` (`start: true` replaces `task_start`). The mapping is in
   [MCP tools](../api/MCP_TOOLS.md#removed-names).
4. **Check package-scoped memories.** They now apply only to their package
   (a packet includes one only when matching code lies under its path) and
   are also given before editing a file they cover. Run
   `barnhouse memory search --scope package --json` and check each path (the text output does not show the package path); use
   repository scope for knowledge meant for the whole repository. A
   package path containing `*` is read as a glob.

5. **Optional: migrate `config.toml` to version 2** (ADR 0065).
   Nothing requires it: a version 1 file keeps loading (warnings appear only for keys set to a
   non-default value, while `config migrate` still lists the removed keys). `barnhouse config migrate --dry-run` shows the
   change; `barnhouse config migrate` asks (it needs `--yes` when it is not run in a terminal), backs the file up under
   `.barnhouse/backups/config/<time>/`, and writes. Version 2 drops
   `[orchestration]`, `indexing.incremental`, `indexing.watch_files`,
   `context.include_provenance` and the keys removed in ADR 0063
   (`similar_commits`, `similar_commits_gate`, `test_links`,
   `centred_snippets`, `ranking.agent_access`, `ranking.change_frequency`);
   everything else, including comments and order, stays. A 0.1.0 binary
   refuses a version 2 file, so migrate after you no longer need to roll
   back, or restore the backup.

## What changes without you doing anything

**Context packets are shorter and ordered differently.** Two settings are on
by default: `[context] one_pass_selection` (files and symbols chosen in one
ranked pass, ADR 0036) and `[context] early_stop` (a packet ends below 70%
of the top score, ADR 0059). Your configuration file is not rewritten. To
keep 0.1.0's packets, set both to `false` under `[context]`; see the
[configuration reference](configuration.md).

## Rolling back

A 0.1.0 binary refuses the upgraded database and any configuration that
sets a key added in 0.2.0 (the keys are listed in the CHANGELOG's
"Configuration compatibility" note; Barnhouse never writes them itself, so
this concerns only keys you added, including the two opt-outs above).

1. Remove those keys from `.barnhouse/config.toml`. If you ran
   `barnhouse config migrate`, also restore the old file from
   `.barnhouse/backups/config/<time>/config.toml` (or set `version = 1`):
   a 0.1.0 binary refuses `version = 2`.
2. With the **0.1.0** binary, restore the backup the migration made:
   `barnhouse db restore .barnhouse/state/backups/pre-migration-v15-to-v22-<UTC>.db --yes`.
   `db restore` takes any path to a usable backup; a mistyped name fails with "is not a usable backup".
   Restoring with 0.2.0 would migrate the copy again.
3. Re-run `barnhouse setup claude-code` with the 0.1.0 binary (or restore
   `.barnhouse/backups/setup/<time>/`): `.claude/settings.json` and `.mcp.json` still point at the 0.2.0 binary, and the 0.1.0 `doctor` reports
   "hooks out of date" until then.
4. Everything recorded since the upgrade (memories, tasks, packets,
   activity) is lost. Import the memories you exported with
   `barnhouse memory import`; they return as proposals to approve.
