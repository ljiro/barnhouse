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

## Scout report (2026-12-21, Haiku `scout`; decisive claims checked against the code by the orchestrator)
| Client | Documents a `readOnlyHint` behaviour? | Source |
|---|---|---|
| Claude Code | **Yes:** "`readOnlyHint`: the tool changes nothing. Claude Code also runs the tool's calls in parallel with other read-only calls." No permission-prompt behaviour documented | https://code.claude.com/docs/en/mcp |
| Gemini CLI | A user-written policy rule can match it (`toolAnnotations = { readOnlyHint = true }`); nothing automatic | https://geminicli.com/docs/reference/policy-engine/ |
| Codex | `default_tools_approval_mode = "writes"` "prompts for tools that aren't marked read-only"; the annotation is not named | https://developers.openai.com/codex/mcp |
| Cursor (page titled Grok Build), OpenCode, VS Code / Copilot | not documented | cursor.com/docs/context/mcp, opencode.ai/docs/mcp-servers, code.visualstudio.com/docs/copilot/customization/mcp-servers |
| MCP spec | `readOnlyHint`: "If true, the tool does not modify its environment"; `destructiveHint` is meaningful only when `readOnlyHint == false`; clients MUST treat annotations as untrusted unless from trusted servers | modelcontextprotocol.io/specification/2025-06-18 |

Outcome: the rule's second branch applies on Claude Code's parallel-call sentence alone (one client suffices). Compile stores a packet row; the
server handles requests one at a time per process, ids are UUIDv7, each persist is one IMMEDIATE transaction, so parallel calls are safe.
Prompt-skipping by Gemini policies or Codex's `writes` mode is the user's choice and is not claimed as a benefit. Agent benefit: unmeasured.
