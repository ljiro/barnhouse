# 42U3 — `doctor`: a stale index, a refresh backlog, backups, the Git version

Model: **Sonnet** (`implementer`). Size M; at least two commits. Migration: none. ADR: none (the architect's design is below). Depends on
42U2 and 42C4 (`cli.rs` chain) and, for the freshness check, on 42P3 if it is merged. Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md)
first.

## Why (scout report 2026-12-19)
`doctor` assembles 20 checks:
- in `crates/barnhouse-application/src/doctor.rs`, from `workspace.validate` and `repositories.checks`, plus `backend.codebase_memory`;
- in the CLI (`apps/barnhouse-cli/src/commands.rs`): `integrations.agents`, `mcp.handshake`, `database.size`.

Gaps:
1. **Staleness is not checked.** `index.coverage` (`repository.rs`) flags only repositories that were **never** indexed. A repository whose
   snapshot lags `HEAD`, or that has edits deferred in the refresh queue, passes.
2. **Backups pile up.** Each kind is written by one place:
   - pre-migration backups `backups/pre-migration-v<from>-to-v<to>-<timestamp>.db`, each the size of the database (`backup.rs`);
   - pre-restore backups (`backup.rs`);
   - setup backups `backups/setup/<timestamp>/` (`setup.rs`);
   - config backups `backups/config/` (`config_migrate.rs`).

   No code lists, counts or deletes them. `docs/guides/upgrading.md` tells users to delete them by hand. Whether `database.size` counts them
   is not known.
3. **The Git version is shown but never compared.** `git.available` prints `git --version`. Git 2.45 is needed for `GIT_NO_LAZY_FETCH`
   (`docs/security/threat-model.md`).
4. **The reference is incomplete.** `docs/api/cli.md` lists only some of the checks.

## Design (architect, 2026-12-19)
- **`doctor` stays strictly read-only** (SECURITY.md).
- **`index.freshness`** (new, Pass or Warn). It warns when:
  - a repository's current snapshot commit is not its `HEAD`, using the same classification as the freshness labels (one `git status` per
    repository through `working_state`, no new Git calls); or
  - the refresh queue holds deferred edits older than 10 minutes.

  The detail names the repositories and the fix (`barnhouse index <repo>`, or `barnhouse db maintain` for the backlog).
- **`backups.size`** (new). Pass shows the count and total bytes per kind. It warns when the total is larger than the database, or larger
  than 1 GiB. The fix line names the new flag below.
- **`barnhouse db maintain --prune-backups[=N]`** (new flag, default N = 2): deletes Barnhouse's **automatic** backups beyond the newest N
  of each kind (pre-migration, pre-restore, setup, config).
  - It never touches files written by `db backup <dest>`, and never the newest backup of a kind.
  - `--dry-run` (which `maintain` already has) lists what would go.
  - Without the flag, `maintain` behaves exactly as today.
- **`git.available`** warns when Git is older than 2.45. Parse versions such as `git version 2.39.5 (Apple Git-154)`. Barnhouse still works,
  but lazy-fetch protection is off; say so in the detail. It never fails on the version.
- **Not in this task:** running `doctor` outside a workspace (today exit 4 with a fix hint, which is acceptable).

## Premise check (first)
1. Quote where each backup kind is written, and its file or directory pattern.
2. Read `LocalDatabaseService::size` (or whatever `database.size` uses): does it include `backups/`?
3. Find the refresh queue's table and where deferred edits get a timestamp (search for `defer`); quote them.

## Task
1. `index.freshness`, with tests on real repositories: fresh, `HEAD` moved, a deferred edit older than the limit, a deferred edit newer than
   the limit.
2. `backups.size` and `--prune-backups`, with tests:
   - several backups per kind; N = 2 keeps the newest two;
   - `--dry-run` deletes nothing;
   - a manual backup elsewhere is untouched;
   - JSON output lists the deleted files.
3. The Git version warning, with tests on parsed strings (Apple Git, Linux, Windows `.windows.1`).
4. `docs/api/cli.md`: list every check id with one line each; document `--prune-backups`. Update `upgrading.md`'s "delete by hand" advice.

## Correctness bar
- The gate passes, plus `just concurrency 3`: `index.freshness` reads the refresh queue while hooks write it, so it must use a read-only
  connection and never take the index lock.
- An existing `doctor --json` consumer's fields are unchanged (new checks are added entries).

## Done when
Gate green. `changelog.d/42U3.md` (Added: `doctor` checks `index.freshness`, `backups.size`, the Git version warning;
`db maintain --prune-backups`). Board row `committed`.
