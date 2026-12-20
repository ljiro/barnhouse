# ADR 0072: MCP prompts (`recover`, `checkpoint`, `start-task`, `before-edit`)

- Status: implemented (2026-12-20). Agent benefit not measured.
- Date: 2026-12-20
- Phase: 42 (task 42C3)

## Context

The server advertised only `tools`, and `prompts/*` got "method not found". Whether an agent calls a Barnhouse tool is the agent's choice; in Phase 27
it often did not. MCP prompts are user-controlled (spec 2025-11-25, "Prompts", read 2026-12-20): Claude Code lists them as
`/mcp__barnhouse__<name>` slash commands, and OpenCode exposes MCP prompts. A prompt gives the user a one-keystroke way to bring Barnhouse in.

## Decision

1. Advertise `prompts` in both capability blocks: `{ "listChanged": false }` after `initialize` (every handshake version), `{}` in
   `server/discover` (2026-07-28).
2. Four prompts in `crates/barnhouse-mcp/src/prompts.rs`. `prompts/get` returns one `user` text message that tells the agent which tool to call.
   Messages are instructions, not data: no workspace access, so they work in a directory without a workspace (the tool then explains itself).
3. Arguments are untrusted text typed by a user: `one_line`, then a character cap (`note`, `task` 1,000; `path` 500), then written as a JSON
   string, so a quote cannot end the value early and a newline cannot add a line. A blank required argument is missing.
4. Errors are `-32602` (spec): unknown prompt, missing required argument (named), non-string value, unknown argument, non-object `arguments`.
   Before `initialize`, `prompts/*` answer `-32600` like `tools/*`.
   Names echoed in an error (prompt, unknown argument) are flattened and cut to 64 characters.
   The checkpoint message names the tool's fields: `summary` (the note) and `next_steps` (architect review 2026-12-20).
5. No pagination, no `list_changed` notifications (the list is fixed). Modern-era results carry `resultType`, `ttlMs` and `cacheScope` like
   `tools/list`.

## Consequences

- The tool results are unchanged; only `prompts/list` and `prompts/get` are new, plus the capability.
- The message texts are agent-facing; changing them needs the architect's review.
- Not measured: whether the prompts make agents use Barnhouse more or complete tasks better. Offline tests check shapes and text only.

## Alternatives

- Resources, `roots`, completion of prompt arguments: later.
- Arguments inserted as raw text: rejected (injection through a pasted newline or quote).
