# ADR 0022: Graph view and session attribution

- Status: accepted
- Date: 2026-12-03

## Context

Traces were lists; there was no way to look around a symbol and move from
it to its neighbours. MCP tool calls were recorded with the agent's name
only, so the timeline could not say which Claude Code session made them,
while hooks knew the session. The user chose a terminal-only graph view (no
local web server: Barnhouse still opens no network listener) and session
attribution; the status line and activity filters were not chosen.

## Decision

1. **Graph** (`barnhouse-application::graph`): the neighbourhood of a file
   or symbol is its outgoing and incoming traces (`depth` 1–3 each way, at
   most 200 edges per direction) as nodes and edges; without a target, the
   repository graph from the workspace map. Rendered as text (two trees:
   "Used by" and "Uses", each step under the node it continues from), JSON
   or Graphviz DOT (inferred edges dashed, the centre bold).
   - `barnhouse graph [TARGET] [--depth N] [--dot]`.
   - `barnhouse ui` view `8` Graph: `g` on an Explore result centres it;
     the list holds the direct neighbours, `Enter` re-centres on one,
     `Backspace` goes back; without a centre it shows the repository graph.
2. **Session attribution**: Claude Code starts hooks and stdio MCP servers
   as its own child processes. When a session starts, the hook records its
   parent process id, and that process's parent (for hooks run through a
   shell), against the session (migration 0013,
   `agent_session_processes`). The MCP server looks up the open session
   whose recorded processes include its own parent, on every tool call (so
   `/clear` moves later calls to the new session). Matched calls carry the
   session on the activity timeline, and proposals carry the client's
   session id as their author's session. Nothing but process ids is stored;
   ended sessions are never matched. Unix only.

## Consequences

- Tool calls, file reads and edits, and context deliveries of one session
  now appear together on the timeline.
- Verified with processes started by the test harness the same way a
  client starts them; **not yet run inside a live Claude Code session**. If
  a client starts hooks or the MCP server through extra intermediate
  processes, calls stay unattributed (as before), never misattributed to
  another live session of a different client process.
- A manually started `barnhouse mcp serve` in the terminal that also runs a
  Claude Code session could match that session through the shell's process
  id (the hook's grandparent).
