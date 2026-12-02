# ADR 0016: Edit-time and prompt-time context

- Status: accepted
- Date: 2026-12-02

## Context

Barnhouse gave agents context only when asked (MCP tools, `context compile`)
or at session start (recovery brief). The moments where team knowledge
matters most are just before a file is changed (decisions, constraints and
known bugs about it) and just after (what else may now break). Claude Code
hooks can add text to the conversation at both moments
(`hookSpecificOutput.additionalContext` on `PreToolUse` and `PostToolUse`,
capped at 10,000 characters per string; checked against the hooks reference
on 2026-12-02). Prompt-time context needs the prompt, which Barnhouse had
never read; the user decided it is offered but off by default.

## Decision

1. **Before an edit** (`PreToolUse` for Write, Edit, MultiEdit,
   NotebookEdit): approved memories with a source citing the file, or naming
   one of its symbols without a path; at most 8, 2,500 characters. No
   permission decision is ever set, so Claude Code's permission flow is
   unchanged.
2. **After an edit** (`PostToolUse`, after the event is recorded and the file
   re-indexed): what depends on the file — importers, callers of the symbols
   whose definition changed since the previous index (a member's change is
   not also reported as its class's), and HTTP clients of routes it defines
   (workspace map); at most 40, 3,000 characters.
3. **Prompt** (`UserPromptSubmit`), only with `context.prompt_time = true`:
   a context packet compiled for the prompt with a 1,500-token budget and
   **never persisted**; 4,000 characters. The hook input's prompt is parsed
   only when enabled, kept in memory, and never stored or logged. The
   settings generator adds this hook only when the workspace enables it.
4. **Once per session** (migration 0012, `context_deliveries`): each item —
   `memory:<lineage>` (fingerprint: version), `dependents:<repo>:<path>`
   (fingerprint: hash of the list), code locations from prompts — is given to
   a session only if it is new or changed. Items cut by the size cap are not
   recorded as given.
5. **Visible**: each delivery adds one `context_injected` entry to the
   activity timeline (moment, files, counts; never the prompt).
6. **Without hooks**: `barnhouse context file <PATH>` and the
   `barnhouse_file_context` MCP tool return the same facts (stateless).
7. `context.edit_time` (default on) turns the edit hooks' context off.

## Consequences

- Offline on the Phase 10 tasks
  ([report](../performance/edit-context-2026-12-02.md)): after-edit
  dependents name 15% (TypeScript) and 37% (Python) of the other files
  changed in the same commit; most misses are dependencies or siblings of the
  edited file, which a dependents list does not cover. The `PostToolUse` hook
  takes about 60 ms longer. Effects on agent tool calls, tokens and
  correctness are not measured (no live A/B runs).
- Repeated edits of a file in one session add nothing unless its dependents
  or the cited memories changed.
- Turning prompt context on means every prompt passes through Barnhouse's
  process; it is still never written anywhere.
