# 41j — Documentation debt from Phase 40

Agent: **Haiku**. Size S. Docs only. Do it after 41a–41c are decided, so the status lines are final. Read [README](README.md) first.

## Items

1. **`docs/architecture/ROADMAP_HISTORY.md`** (the old roadmap, split off 2026-12-14; the short `ROADMAP.md` and `docs/tasks/BOARD.md` are
   already current)
   - Summary rows 39–41: record the 39g, 41a and 41b outcomes from 41c, and ADR 0066.
   - Rows 15–20 still show the original "Needs a decision" text, though their sections say done. Replace it with "— (**done**: ADR n)", taking
     each ADR number from its section.
2. **`docs/architecture/IMPLEMENTATION_STATUS.md`**
   - Update the "last updated" line: schema version 22, config version 2, ADR 0066 (or the latest), and the test count from the latest gate.
   - Rows for: `setup --instructions`, `config migrate`, SessionStart orientation, the removed features (ADR 0063), short task references, and the
     restricted-discovery or freshness changes that were adopted.
3. **ADR 0067:** "MCP instructions, session orientation and rules-file instructions". Cover decisions 1, 2, 3 and 7.
   - **Context:** the Phase 27 pilot saw no tool calls.
   - **Decision:** the texts, the caps and the defaults.
   - **Measured:** token costs. From the report: `tools/list` +79 tokens, orientation +58, recovery brief −36.
   - **Not measured:** agent behaviour. It needs the live A/B.
   - **Open:** Cursor's `.mdc` format was verified only against its web docs.
   - Add the row to `docs/decisions/README.md` and set its next number.
4. **`docs/performance/README.md`:** add the Phase 41 reports when they exist (the Phase 40 report was added 2026-12-14).

Done 2026-12-14 by the orchestrator, no longer part of this task: the roadmap split, the board, the template, the changelog fragments, the
Phase 40 entry in the performance README, and the `CLAUDE.md` pointer and practice lines.

## Check

- Every link resolves. Check with
  `grep -o "](\.\./[^)]*)" FILE | sed 's/](\(.*\))/\1/'` and `test -f` relative to the file.
- No claim without a measurement link. No code changes.
