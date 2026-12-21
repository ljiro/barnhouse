---
name: barnhouse
description: Barnhouse code index across repositories plus human-approved memory. Use when starting a task in an unfamiliar area, before editing a file, finding callers or impact of a change, or recovering after compaction. Benefit for agents is unmeasured.
---
<!-- barnhouse:skill -->
# Barnhouse

Barnhouse indexes the Git repositories of one workspace (symbols, imports and calls across all of them) and keeps engineering
memory that humans approved. Its benefit for agents is unmeasured: use it where it fits, not by reflex, and plain search is still fine.
Prefer the MCP tools below. If the server is not connected, the CLI line under each tool does the same.
Nothing here modifies source files, Git state or configuration.

## Starting a task or entering an unfamiliar area
`barnhouse_context_compile` returns ranked code, related files and approved memories within a token budget.
- Call: `{"task": "add retry to the webhook sender", "token_budget": 4000}`
- CLI: `{{cli}} context compile "add retry to the webhook sender" --budget 4000`

## Before editing a file
`barnhouse_file_context` lists the approved decisions and constraints citing the file and what depends on it.
- Call: `{"path": "api:src/webhooks/sender.py"}`
- CLI: `{{cli}} context file api:src/webhooks/sender.py`

## Who calls or imports X, or what changes if X changes
`barnhouse_trace` follows the call and import graph across repositories (comments and strings do not count); `"direction": "incoming"` gives direct callers and importers, `"impact"` everything that depends on X.
- Call: `{"targets": ["api:src/webhooks/sender.py#send"], "direction": "impact"}`
- CLI: `{{cli}} impact api:src/webhooks/sender.py#send`

## Where a symbol or path is defined
`barnhouse_search` finds symbols, files and exact qualified names.
- Call: `{"query": "WebhookSender"}`
- CLI: `{{cli}} search WebhookSender`

## Recovering after compaction or a restart
`barnhouse_task_recover` returns the latest checkpoint, files changed since, and Git drift. It and `barnhouse_task_checkpoint` act on the focused task; with none, pass `task_id` or start a task first.
- Call: `{}`
- CLI: `{{cli}} task recover`

## Recording progress
`barnhouse_task_checkpoint` saves progress and next steps. Use `barnhouse_memory_propose` only for a durable decision, constraint or bug you can cite sources for.
Only a human approves a memory: never run `memory approve` or `--approve` yourself.
- Call: `{"summary": "sender retries done", "next_steps": ["add tests"]}`
- CLI: `{{cli}} task checkpoint --summary "sender retries done" --next "add tests"`

Results come from the last index and can be stale or incomplete: read the files before relying on one.
