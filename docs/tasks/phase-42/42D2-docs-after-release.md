# 42D2 — Docs after the 0.2.0 release

Model: **Haiku** (`clerk`). Size S. Docs only. Read [TEMPLATE.md](../TEMPLATE.md) first. You make no judgement calls. If a statement's truth is
not settled by the sources named here, list it in the report instead of editing it.

Every item below was found by the scouts on 2026-12-19. Re-check each one with `grep -n` before editing it: line numbers drift.

## Items (one commit for all, or one per file)
1. **README `## Performance` heading.** `README.md`: `## Performance (0.2.0 development build against 0.1.0)` →
   `## Performance (0.2.0 against 0.1.0)`. Do not change the numbers.
2. **README Operations line.** In `README.md`, the Operations bullet links only `docs/operations/database.md`. Add a second link on the same
   line, to `docs/operations/releasing.md` with the text "Releasing". That file is linked from nowhere today.
3. **Getting started install step.** `docs/guides/getting-started.md` §1: "from the repository's GitHub releases (once published)" →
   "from the [GitHub releases](https://github.com/ljiro/barnhouse/releases)". Only the words "once published" go. If 42U7 is already
   merged, skip this item.
4. **CI guide checkout version.** `docs/guides/ci.md`: `actions/checkout@v4` → `actions/checkout@v7`. v7.0.1 is the current major, checked
   2026-12-19.
5. **ADR status lines.** ADR files `docs/decisions/0063-*.md` to `0070-*.md`: each `Status:` line that says `(0.2.0, unreleased)` becomes
   `(0.2.0)`. Change nothing else.
   - The index rows in `docs/decisions/README.md` quote these status lines, but you **may not** edit that file. List the rows that need
     the same change, so the orchestrator can apply them.
6. **Doctor reference.** `docs/api/cli.md`: the `doctor` description lists only some checks. Replace the list with every check id and a
   short phrase for each, taken from this table (scout, 2026-12-19):
   - `config.valid`, `config.deprecations`
   - `layout.directories`, `layout.contained`
   - `database.open`, `database.schema`, `database.integrity`, `database.foreign_keys`, `database.fts5`, `database.size`
   - `workspace.record`
   - `git.available`, `git.untracked_cache`
   - `repositories.paths`, `repositories.overlap`, `repositories.records`
   - `index.coverage`
   - `integrations.agents`
   - `mcp.handshake`
   - `backend.codebase_memory` (only when that backend is configured)

   If 42U3 is merged first, also include its new checks.
7. **Implementation status test count.** `docs/architecture/IMPLEMENTATION_STATUS.md` line 7 says "test count last recorded 2026-12-18:
   774". Replace it with "test count 2026-12-19: 746 passed, 2 ignored (CI run 50469254850, Linux)". Keep the rest of the line.
8. **New `scripts/README.md`.** One row per file in `scripts/`:
   - its purpose, taken from the script's own header comment or docstring (quote it, shortened);
   - the main doc that uses it (grep `docs/`);
   - how to run it (`python3 -I -B scripts/<name> --help`, or the `.sh` usage line).

   Mark `seed-agent-workspace.sh` as "not referenced by any doc". Do not delete anything.

   `scripts/` is outside your edit permissions. Write the file in your worktree's `docs/` as `docs/scripts-README.draft.md`. The orchestrator
   moves it to `scripts/README.md` at merge.

## Done when
One branch with the edits, your board row `committed`, and a report with:
- the lines changed;
- the `docs/decisions/README.md` rows to update;
- anything you did not change, and why.
