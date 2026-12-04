# ADR 0031: Compaction notes

- Status: accepted
- Date: 2026-12-04

## Context

When Claude Code compacts a conversation, earlier tool results are
summarised away. Barnhouse already re-gives memories after compaction
(ADR 0024) and its packets, memories and tasks can be fetched again by id,
but only if the summary keeps those ids. Claude Code's `PreCompact` hook
(manual and auto) uses the hook's stdout, when it exits 0, as instructions
for the compaction summary, capped at 10,000 characters (Claude Code hooks
reference, read 2026-12-04).

## Decision

1. The Claude Code hooks include `PreCompact` (`hooks claude-code settings`
   and `barnhouse setup claude-code`).
2. On `PreCompact`, Barnhouse prints plain text asking the summary to keep,
   by id only, the session's Barnhouse references:
   - its task (the session's, else the focused one) and how to restore it;
   - approved memories given in the session (at most 10, most recent first);
   - context packets its MCP calls produced (at most 5);
   - files it edited (at most 20, then a count).
   Each line names the tool that fetches the item again. A session with
   none of these, or one Barnhouse has not seen, gets no output. The hook
   reads only; it never blocks compaction and fails open like the others.
3. New store port: `AgentStore::delivered_keys` (keys given to a session,
   by prefix).

## Consequences

- Notes are short (a few hundred characters for a typical session).
- Whether the summary keeps the ids depends on Claude Code's summariser;
  not yet observed in a live session.
- Packets compiled through MCP count only when the call was attributed to
  the session (ADR 0022).
