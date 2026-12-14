# 41j — Documentation debt from Phase 40

Agent: **Haiku**. Size S. Docs only. Do it after 41a–41c are decided, so the status lines are final. Read [README](README.md) first.

## Items

1. **`docs/architecture/ROADMAP.md`**
   - Summary rows 39 and 40 still say "39g open" and "40a–r in progress". Set them to done, with links:
     - the report, written in `ROADMAP.md` as `[report](../performance/phase40-results-2026-12-14.md)`
     - ADRs 0063–0066
     - the 39g, 40m and 41 outcomes
   - Rows 15–20 still show the original "Needs a decision" text, though their sections say done. Replace it with "— (**done**: ADR n)", taking
     each ADR number from its section.
   - In the Phase 40 section, mark every item done, or say what happened to it.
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
4. **`docs/performance/README.md`:** add the Phase 40 report (and Phase 41 reports when they exist).
5. **`CLAUDE.md` "Working practices"** gets three short lines (keep the existing style):
   - cherry-pick one commit at a time
   - check binary `shasum` before timing
   - a foreign-key child index is needed for deletes (ADR 0064)

## Check

- Every link resolves. Check with
  `grep -o "](\.\./[^)]*)" FILE | sed 's/](\(.*\))/\1/'` and `test -f` relative to the file.
- No claim without a measurement link. No code changes.
