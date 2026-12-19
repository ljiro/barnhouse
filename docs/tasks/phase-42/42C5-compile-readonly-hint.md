# 42C5 — Should `barnhouse_context_compile` be `readOnlyHint: true`?

Models:
- **Haiku** (`scout`) gathers the facts.
- The decision is fixed below.
- **Haiku** (`janitor`) makes the edit only if the rule says so.

Size S. Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why
`barnhouse_context_compile` is the tool the server instructions advertise as the entry point. It is declared `Record`
(`crates/barnhouse-mcp/src/tools.rs`, `tool!("barnhouse_context_compile", …, Record, …)`), so it carries `readOnlyHint: false`,
`destructiveHint: false` and `idempotentHint: false`. It stores the packet, so that `context_expand`, `explain` and `feedback` can refer to
it by id.

`docs/api/MCP_TOOLS.md` draws the line as follows:
- "**record** adds records to the Barnhouse database (proposals, packets, feedback) and never changes repositories, configuration or
  approved memories";
- "Read-only tools keep `readOnlyHint: true`: the timeline entry is Barnhouse's own audit record".

The MCP spec describes `readOnlyHint` as "the tool does not modify its environment". A client that auto-approves, plan-mode-enables or
parallelises read-only tools would treat the advertised entry point as a write.

## Step 1 — facts (scout)
For each of these clients:
- Claude Code
- Cursor
- Codex
- Gemini CLI
- OpenCode
- VS Code / Copilot

read the current docs (URL and date) and answer: does the client change any behaviour based on `readOnlyHint`? Examples: permission prompts,
auto-approval, availability in plan or read-only modes, parallel execution. Quote the docs. "Not documented" is a valid answer.

## Decision rule (architect, written 2026-12-19, before the facts)
- **If no client documents a behaviour that depends on `readOnlyHint`:**
  - **drop the task**;
  - add one sentence to `docs/api/MCP_TOOLS.md` saying why compile is a record tool (the packet is stored for expand, explain and feedback);
  - board: `dropped`.
- **If at least one client does:**
  1. Change compile to `readOnlyHint: true` (keep `idempotentHint: false`). Two ways are acceptable:
     - a new access kind, e.g. `Access::ReadStoring`, whose annotations say read-only;
     - a per-tool override.

     Leave the other record tools (memory propose and update, feedback, task create, update and checkpoint) as they are: they record a
     user's or agent's input.
  2. Update `MCP_TOOLS.md`'s definition: packets join the timeline as Barnhouse's own records.
  3. Update the test in `crates/barnhouse-mcp/src/tests.rs` that asserts `readOnlyHint == (access == Read)`. Change it deliberately, and keep
     it asserting every other tool.
  4. Write `changelog.d/42C5.md` (Changed).

## Done when
The scout's table with sources is in the report, the rule's outcome is applied, and the board row is set (`done` or `dropped`).
