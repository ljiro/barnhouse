# ADR 0067: MCP instructions, session orientation and rules-file instructions

- Status: implemented (0.2.0, unreleased); effect on agent behaviour **not measured**
- Date: 2026-12-18 (records decisions taken 2026-12-14)
- Phase: 40 (roadmap decisions 1, 2, 3 and 7, approved 2026-12-14)

## Context

The Phase 27 live-agent pilots ran 36 sessions (two pilots, three arms each).
All 36 passed, and in the two arms that had Barnhouse (`mcp`, `mcp+hooks`)
the agents made **no Barnhouse tool calls**: they found the code with `grep`
straight away ([report](../performance/live-ab-2026-12-05.md)). The pilots hit
a ceiling on well-known projects, so they say nothing on whether better
instructions change that; they show only that an agent with the tools
available does not necessarily use them. Phase 40 therefore made the tools
easier to notice and gave agents a short statement of when to use them, at a
token cost that can be measured offline.

## Decision

1. **Server instructions (decision 1).** The MCP `instructions` text and the
   four upfront tool descriptions are written as triggers ("who calls X →
   `barnhouse_trace`, not grep"). The instructions are capped at **1,200
   characters** (ADR 0030 had 700); the test in
   `crates/barnhouse-mcp/src/tests.rs` (lines 776–790) enforces it. That is
   well under Claude Code's 4,096-character cut for upfront descriptions and
   instructions, and every tool description is held to the same cut. Four
   tools carry `_meta["anthropic/alwaysLoad"]: true` and load upfront; the
   test asserts exactly four.
2. **Session orientation (decision 2).** `SessionStart`, with no focused task,
   prints a short orientation: the registered repositories (id and whether
   indexed) and the lookup tool names. It lists **at most 12 repository ids**
   and then "and N more" (`ORIENTATION_IDS` in
   `crates/barnhouse-application/src/agent.rs`); each id goes through
   `one_line`, since ids are configuration text. `[context] session_orientation`
   defaults to **true**; `false` restores the old output.
3. **`setup --instructions` (decision 3).** `barnhouse setup <agent>
   --instructions` writes a short block into the agent's rules file
   (`CLAUDE.md`, `AGENTS.md`, `GEMINI.md`) after showing a diff and asking.
   **Off by default**: plain `setup` does not touch rules files. The block sits
   between marker lines (`<!-- barnhouse:begin … -->` and an end marker), so
   setup adds, replaces or removes only its own block (`--remove`) and refuses
   a file whose markers are damaged. For Cursor it writes
   `.cursor/rules/barnhouse.mdc` with `alwaysApply: true` front matter. This is
   a new kind of write to user files, which is why it is explicit and
   diff-confirmed.
4. **Short task references (decision 7).** The recovery brief prints short
   task ids, so every place that takes a task reference accepts one: a
   fragment of **at least 6 hex characters**, matched as a suffix of the id
   (`find_task_ids` in `barnhouse-database/src/agent_store.rs`; the error text
   says "at least its last 6 characters"). Resolution happens before memories
   are scoped to the task (`resolve_task_ref`, called from
   `application/src/context.rs:353` and used in `application/src/agent.rs:407`),
   because an unresolved reference would silently drop task-scoped memories.
   An ambiguous fragment is an error that lists the candidates; a fragment
   shorter than 6 characters never matches.

## Measured

Token costs offline, `o200k_base` (Claude's tokenizer counts more), from
[phase40-results-2026-12-14.md](../performance/phase40-results-2026-12-14.md)
(output-size table, lines 94–96):

| Change | Measure | Result |
|---|---|---|
| Decision 1 instructions | `tools/list` plus instructions | 3,155 → 3,234 tokens (+79) |
| Decision 2 orientation | tokens added per session without a focused task | +58 |
| Decision 7 recovery brief | tokens, one synthetic brief | 184 → 148 (−36) |

The `setup --instructions` block is paid once per session by an agent that
reads the rules file; its size was not part of that table.

## Not measured

- **Whether agents call Barnhouse more often** because of the instructions,
  the orientation or the rules block. This cannot be measured offline; it
  needs the live A/B (Phase 27's harness), which has been blocked on API
  access, and a task set where `grep` does not already solve the task.
- Packets are unchanged: none of this touches packet text.

## Open

- Cursor's `.mdc` format (front matter with `alwaysApply: true`) was verified
  only against Cursor's web documentation, part of which had been rebranded;
  not against a real Cursor install.
- The Codex (`AGENTS.md`) and Gemini (`GEMINI.md`) placements were not checked
  against installed copies of those tools.

## Consequences

- A workspace that does nothing sees only the instructions text and the
  orientation line; `session_orientation = false` removes the latter.
- Rules files change only on an explicit `setup --instructions`, after a diff,
  and only between the markers.
- If the live A/B shows no effect, the cheapest removal is the orientation
  (config key) and the rules block (`setup --instructions --remove`); the
  instructions cap stays as a guard against crossing Claude Code's cut.
