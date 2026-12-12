# ADR 0060: Deliveries are remembered per agent (migration 0020)

- Status: implemented; migration 0020
- Date: 2026-12-12
- Phase: 39 (39b)

## Context

Barnhouse gives edit-time context once per session unless it changed
(ADR 0016). Claude Code's hook input carries `agent_id` and `agent_type`
inside a subagent, with the parent's `session_id` (hooks docs, read
2026-12-11). A subagent has its own conversation, so what its parent was
given is not in its context; keyed on the session alone, Barnhouse gave a
subagent nothing that its parent had received.

## Decision

1. `context_deliveries` is keyed by `(session_id, agent_id, item_key)`.
   `agent_id` is `''` for the main agent and Claude Code's `agent_id` for a
   subagent. **Migration 0020** rebuilds the table (the primary key changes);
   every existing row becomes the main agent's. Hook input without
   `agent_id`, or with an empty one, is the main agent.
2. `AgentStore::delivered`, `count_delivered` and `record_delivered` take the
   agent; `HookWrites` carries it; `DeliveryRequest` has `agent:
   Option<String>`; the Claude Code translation passes `agent_id` for
   `PreToolUse` and for edit events (`PostToolUse`). Prompt and Stop
   deliveries are the main agent's (neither runs in a subagent).
3. The per-session limit on full dependents lists (12) applies per agent.
4. Compaction concerns the main agent only: `forget_delivered` (after
   `PreCompact`) and the notes' `delivered_keys` read and delete rows with
   `agent_id = ''`, because a parent's compaction does not change a
   subagent's conversation. Access-prior replay takes the earliest delivery
   of a file over all agents.
5. Memory usage counts (`memory_usage`) count delivery rows, so a memory
   given to a parent and two subagents counts three deliveries in one
   session.

## Consequences

- A subagent session costs more context tokens, by design: bounded per
  subagent by the existing caps (2,500 characters before an edit, 3,000 per
  file after, at most 12 full dependents lists).
- Measured: no change in hook, query or index time or in database size at
  10,000 and 100,000 files; migration plus its automatic backup adds about
  3.1 s once on a 553 MB database
  ([report](../performance/phase39b-subagent-deliveries-2026-12-12.md)).
- 0.2.0 databases cannot be opened by 0.1.0 (as with earlier migrations);
  the rollback in the CHANGELOG now names `pre-migration-v15-to-v20`.

## Not done

Activity rows do not record the agent: the timeline shows deliveries as
before. It would need a nullable column on `activity` and a display change;
it adds nothing to the delivery behaviour and was left out. Not observed in a
live Claude Code session.
