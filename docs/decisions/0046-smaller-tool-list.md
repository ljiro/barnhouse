# ADR 0046: A smaller tool list

- Status: accepted
- Date: 2026-12-09
- Phase: 35 (35e)

## Context

Every session loads the `tools/list` descriptions and schemas of the four
`alwaysLoad` tools; Claude Code loads the others through tool search, and
cuts upfront descriptions and instructions at 4,096 characters
([ADR 0029](0029-lean-mcp-results.md), [ADR 0030](0030-merged-tools.md)).
ADR 0029 already trimmed the schemas, so little was left.

Measured with `scripts/tool-list-sizes.py` (name, description and
`inputSchema` as compact JSON; `title` and `annotations` are not counted;
`o200k_base`, which under-counts Claude's tokenizer):

| | before | after |
|---|---:|---:|
| 19 tools, characters | 14,083 | 13,734 |
| 19 tools, tokens | 3,093 | 3,021 |
| server instructions, characters / tokens | 632 / 123 | 632 / 123 |
| all, tokens | 3,216 | 3,144 |
| four `alwaysLoad` tools, tokens | 1,029 | 996 |

Per tool, tokens before → after: status 159 → 148, workspace_map 45,
search 279 → 272 (up front), trace 305 → 302 (up front), file_context
164 → 148 (up front), memory_search 253, memory_get 63, memory_propose
394 → 380, memory_update 149 → 146, context_compile 281 → 274 (up front),
context_expand 91, context_explain 75, task_list 102, task_get 71,
task_create 130 → 123, task_update 171 → 167, task_checkpoint 142,
task_recover 83, context_feedback 136. Characters per tool are in
`docs/performance/tool-list-sizes-2026-12-09.txt` (after) and `…-before.txt`.

## Decisions

1. **Trim restated wording only**: the tail of `barnhouse_status`'s
   description, a clause of `barnhouse_memory_propose`'s and of
   `barnhouse_task_create`'s, the `dependents` parameter text that repeated
   the tool description, a parameter note that said nothing
   (`agent_role`), a duplicated "never transcripts or credentials".
   Descriptions that say when to use a tool or what not to put in it stay.
2. **Schemas omit `"default": false`** on booleans (absent means false);
   `true` defaults stay.
3. **Two garbled descriptions fixed.** Moving a documented range into
   `minimum`/`maximum` left `"Page size, default 10)."` on `limit` and
   `"; omit rather than guess."` on `confidence`. A test now rejects such
   leftovers.
4. **Nothing else changed**: no tool, parameter, enum or validation was
   removed; `alwaysLoad` stays on the same four; instructions unchanged
   (632 characters, under ADR 0030's 700). Results, text and
   `structuredContent` are untouched, so both client eras (JSON text and
   terse text with `structuredContent`) behave as before; the tests of both
   pass. `tools/list` does not depend on the era.

## Consequences

- The saving is small: 72 tokens (2.2%) of 3,216, 33 of them upfront.
  Larger cuts would mean removing parameters or shortening the memory-type
  enum (about 370 characters in two schemas), which models need to choose a
  valid value; not done.
- Not measured: whether an agent picks tools or fills parameters differently
  with the shorter wording. The rewording keeps every fact, but only a live
  A/B (Phase 36) could show an effect either way. Claude counts more tokens
  than `o200k_base`, so the real saving is probably somewhat larger.
- `scripts/tool-list-sizes.py` reports the sizes per tool; rerun it when
  descriptions change.
