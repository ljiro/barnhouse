# ADR 0010: Tasks, checkpoints, agent sessions and Claude Code hooks

- Status: accepted
- Date: 2026-11-30

## Context

Agent work is lost across context compaction, restarts and tool switches.
Barnhouse should make it resumable without hosting a model, reading
transcripts or depending on one agent. Hooks must stay optional and work
without the MCP server, and the core must not learn agent-specific formats.

## Decision

1. **Records** (migration 0007, additive): `tasks` (+ `task_repositories`),
   `task_focus` (at most one focused task per workspace), `checkpoints`,
   `agent_sessions`, `file_changes`. `agent_clients` and `task_dependencies`
   from the migration plan were not added: the client is two columns of a
   session, and nothing uses dependencies yet.
2. **Focus attributes work.** `task start` (CLI or MCP) marks a task in
   progress and focuses it. Sessions and reported file changes are
   attributed to the task focused *when the work is reported*. Closing the
   focused task clears the focus. Work reported with no focus is still
   recorded, without a task.
3. **Checkpoints are written, not generated**: a summary and next steps from
   a human or agent, plus the Git state (branch, HEAD, change counts) of the
   task's repositories captured at that moment. No model, no transcript.
4. **Recovery briefs** are assembled deterministically: latest checkpoint
   and next steps, files reported changed since it, HEAD movement and
   working-tree state now, and memories scoped to the task (`scope task`
   with the task id). Rendered Markdown is bounded in size.
5. **Agent-agnostic events.** Adapters translate client formats into
   versioned `AgentEvent`s (`SESSION_STARTED`, `FILES_MODIFIED`,
   `SESSION_ENDED`; `docs/api/agent-events.md`). Any agent can send them
   with `barnhouse events ingest`. Unknown fields, types and versions are
   rejected; payloads are labels and paths only. Paths are mapped to
   registered repositories; anything outside them or inside `.git` is
   ignored.
6. **Claude Code adapter** (`barnhouse-claude-code`) is the only code that
   knows the hook format, verified against the official hooks reference on
   2026-11-30. It uses `SessionStart` (records the session; injects the
   recovery brief as `additionalContext`, kept under Claude Code's
   10,000-character cap), `PostToolUse` for `Write|Edit|MultiEdit|NotebookEdit`
   (records the file path) and `SessionEnd`. It never reads prompts,
   transcripts, tool output or file contents beyond deserialization, and
   stores none of them.
7. **Fail open.** `barnhouse hooks claude-code run` always exits 0; problems
   go to stderr. It never blocks a tool call or a prompt.
8. **No automatic configuration.** `barnhouse hooks claude-code settings`
   prints settings to merge (exec form `command` + `args`, no shell);
   Barnhouse never writes Claude Code settings files.
9. **MCP** gains task tools (list, get, create, start, update, checkpoint,
   recover). Sessions are reported only by hooks or `events ingest`: MCP
   has no access to the client's session id.

## Consequences

- One focused task per workspace: parallel agents in one workspace working
  on different tasks will share the focus; they should pass task ids
  explicitly to checkpoints. Per-session focus can be added later.
- File changes are what the agent reported through its tools, not a Git
  diff; edits made by shell commands are not seen. Git state in briefs
  covers the rest.
- Hook latency was about 10 ms per invocation in a release build on a small
  local workspace (one observation, not a benchmark).
