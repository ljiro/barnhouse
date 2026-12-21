# ADR 0012: Agent activity timeline

- Status: accepted
- Date: 2026-12-01

## Context

Users want to watch, as agents work, what the agents look at and what
Barnhouse hands them. Until now Barnhouse recorded outcomes — sessions,
edited files, proposals, stored packets — but not the flow: MCP tool calls
were only logged to stderr, and reads were not reported at all.

## Decision

1. **One additive table** (`activity`, migration 0008) of timeline entries:
   source (`mcp` or `hook`), kind (`session_started`, `session_ended`,
   `context_injected`, `tool_call`, `file_read`, `file_edit`, `tool_used`),
   actor, session, focused task, tool, target, short input summary, result
   count, packet id, duration and an error flag.
2. **What is stored**: labels, `repo:path` targets, counts and ids. Input
   summaries are the main high-level argument of an MCP call (query, task
   description, memory title), one line, at most 200 characters, replaced by
   `[withheld]` when credential-shaped. **Never** stored: file contents,
   prompts, transcripts, search patterns, shell command text, tool output.
   Paths outside registered repositories are dropped.
3. **MCP**: every tool call is recorded after it runs, attributed to the
   agent name and the focused task. Recording failures are logged and never
   affect the call. Read-only tools therefore write this one audit record;
   their `readOnlyHint` stays true because nothing the client acts on
   changes.
   *(42C5, 2026-12-21: `barnhouse_context_compile` also stores the packet
   it compiles, in Barnhouse's own database, and now advertises
   `readOnlyHint: true` as well; see `docs/api/MCP_TOOLS.md`.)*
4. **Hooks**: the Claude Code adapter additionally listens to `Read`
   (`FILES_READ`, path only), `Grep`/`Glob` (`TOOL_USED` with the directory
   searched, never the pattern) and `Bash` (`TOOL_USED`, no command text).
   These are new, additive agent-event types; `schema_version` stays 1.
   `SessionStart` records that a recovery brief was returned.
5. **Retention**: entries older than 14 days, and beyond 50,000 per
   workspace, are deleted on every write. Not configurable yet.
6. **Views**: a live Activity tab in `barnhouse ui` (polls once a second,
   `p` pauses; selecting a call that produced a packet shows every item the
   agent was given and why), recent packets in the Context tab, `/activity`,
   `/packets`, `/packet` in the shell, and `barnhouse activity [--follow]`.

## Consequences

- Existing Claude Code hook settings keep working but only report writes;
  re-merge `barnhouse hooks claude-code settings` to report reads and
  searches.
- MCP does not carry the client's session id, so MCP calls are attributed to
  the agent name and placed on the timeline by time; with several agents of
  the same name running at once, their MCP calls cannot be told apart
  (their hook-reported reads and edits can).
- Every hooked tool use starts a short `barnhouse` process and writes one
  row; no latency figures are claimed beyond the earlier single observation
  (ADR 0010).
