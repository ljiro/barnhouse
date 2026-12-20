# 42C3 — MCP prompts

Model: **Sonnet** (`implementer`). Size M. Migration: none. ADR: **0072** (pre-assigned in the README) because it adds a
protocol capability. Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why
The server advertises only `tools` (`crates/barnhouse-mcp/src/server.rs`: `"capabilities": { "tools": { "listChanged": false } }`), and
requests for prompts get "method not found". MCP prompts are **user-triggered**:
- Claude Code shows them as `/mcp__barnhouse__<name>` slash commands.
- OpenCode exposes MCP prompts too (docs, MCP servers, read 2026-12-19).

A prompt gives the *user* a one-keystroke way to bring Barnhouse in, which does not depend on the agent deciding to call a tool (the
Phase 27 failure).

## Premise check (first)
1. Read the MCP specification's prompts section for the protocol versions the server supports, both handshake versions
   (2024-11-05 … 2025-11-25) and the 2026-07-28 `server/discover` path in `server.rs`. Confirm the shapes:
   - `prompts/list` → `{prompts: [{name, title?, description, arguments: [{name, description, required}]}]}`
   - `prompts/get` → `{description, messages: [{role, content: {type: "text", text}}]}`

   Write the spec version and the date you read it.
2. Read how `barnhouse_task_recover`, `barnhouse_task_checkpoint`, `barnhouse_context_compile` and `barnhouse_file_context` produce their
   text (`crates/barnhouse-mcp/src/tools.rs`, `terse.rs`).

## Facts already checked (scout 2026-12-19)
- **Two capability blocks** in `crates/barnhouse-mcp/src/server.rs`:
  - `initialize`: `"capabilities": { "tools": { "listChanged": false } }`;
  - `server/discover`: `"capabilities": { "tools": {} }`.
- **Handled methods:** `initialize`, `ping`, `server/discover` (only with `_meta`), `tools/list`, `tools/call`, `notifications/cancelled`.
  Unknown methods get `-32601` with "method `<m>` is not supported".
- **Tests to change deliberately.** `crates/barnhouse-mcp/src/tests.rs` asserts that `resources/list` and `prompts/list` return `-32601`.
  Change only the prompts assertion.
- **Docs to update.** `docs/api/MCP_TOOLS.md` says "Capabilities: `tools` only (`listChanged: false`). No resources, prompts".

## Task
1. Advertise `"prompts": { "listChanged": false }` in both capability paths.
2. Four prompts, in a new `crates/barnhouse-mcp/src/prompts.rs`. Each returns **one user message** that tells the agent what to do. They are
   instructions, not data dumps; keep each under 600 characters plus arguments.
   - `recover`: no arguments; "Call `barnhouse_task_recover` and continue from its brief."
   - `checkpoint`: argument `note` (optional); "Call `barnhouse_task_checkpoint` with …"
   - `start-task`: argument `task` (required); "Call `barnhouse_context_compile` with task=…, then read the packet before editing."
   - `before-edit`: argument `path` (required); "Call `barnhouse_file_context` for path=… and respect its memories."
3. **Untrusted arguments** go into the message through `one_line` and are length-capped (CLAUDE.md: untrusted text is single-line).
4. Unknown prompt name → JSON-RPC error `-32602`. Missing required argument → `-32602` with the argument's name.
5. Document the prompts in `docs/api/MCP_TOOLS.md` (a "Prompts" section) and in the Claude Code and OpenCode integration docs.

## Correctness bar
- Tests for `initialize`, for both protocol eras, showing the capability.
- `prompts/list` exact JSON.
- `prompts/get` for each prompt.
- Argument errors.
- An argument with `\n` and `\x1b` is flattened.
- Tool tests unchanged.

## Done when
Gate green; `changelog.d/42C3.md` (Added: "MCP prompts: recover, checkpoint, start-task, before-edit"); board row `committed`. The
orchestrator writes the ADR. The benefit is unmeasured offline; say so.

## Architect review (2026-12-20)
Accepted with one wording change. Tool names exist (`tools.rs` `tool!("barnhouse_task_recover"…)`, `…task_checkpoint`,
`…context_compile`, `…file_context`). Argument names `summary` (required), `task` and `path` are right. The checkpoint texts said "the next
steps" in prose, but the field is `next_steps` (`args.rs` `TaskCheckpointArgs`: `pub next_steps: Vec<String>`). Name it so the agent fills
the field rather than folding the steps into `summary`.

Change (`crates/barnhouse-mcp/src/prompts.rs` and the expected strings in `tests.rs`, ADR 0072, `MCP_TOOLS.md`):
- `Call \`barnhouse_task_checkpoint\` with a summary of what is done and what is next.`
  -> `Call \`barnhouse_task_checkpoint\` with a summary of what is done and next_steps for what is next.`
- `Call \`barnhouse_task_checkpoint\` with summary={note} and the next steps.`
  -> `Call \`barnhouse_task_checkpoint\` with summary={note} and next_steps.`

Kept as implemented:
- Other texts, titles, descriptions and `LISTED`. All are under 80 characters and match the tool descriptions.
- Injection handling: `one_line`, the cap and JSON quoting. The arguments are typed by the user who triggers the prompt, so the author is
  the one who receives the instruction. Framing `task` as "data" would contradict its purpose. One line plus quoting is enough to stop
  forged extra lines or early-ended quotes.
- Length: keep the texts short. `prompts/get` output is an uncached user turn, and the tools' descriptions already carry the detail.
- Caps of 1,000 and 500 characters (below the checkpoint's 4,000-character `summary` limit), unknown-argument rejection (`-32602`, which
  matches `deny_unknown_fields` on tools) and `-32600` before `initialize` (consistent with the tools path).
