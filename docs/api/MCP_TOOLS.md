# MCP server and tool catalogue

`barnhouse mcp serve` serves one workspace over stdio (newline-delimited
JSON-RPC 2.0). It opens no network listener. The workspace is `--workspace`,
`BARNHOUSE_WORKSPACE`, or the nearest workspace above the current directory
(used only if the user owns and has trusted it, `barnhouse workspace trust`,
[ADR 0075](../decisions/0075-workspace-trust.md)), fixed for the life of the
process. With no usable workspace the server still answers the handshake and
every tool call fails with kind `not_a_workspace` (none found) or
`untrusted_workspace` (found, not trusted or not owned; the text tells the
agent to ask the user and not to run the trust command itself). Logs go to stderr; stdout carries only
protocol messages.

```json
{
  "mcpServers": {
    "barnhouse": {
      "command": "barnhouse",
      "args": ["mcp", "serve", "--workspace", "/path/to/workspace"]
    }
  }
}
```

`--agent NAME` sets the agent name recorded on proposals and feedback;
otherwise the client's reported `clientInfo.name` is used (lowercased,
limited to `[a-z0-9._-]`, 64 characters; default `mcp-client`). Names are
labels for attribution, not authentication.

`barnhouse_search`, `barnhouse_trace`, `barnhouse_file_context`,
`barnhouse_context_compile` and `barnhouse_context_expand` first re-index
files that changed on disk (`indexing.auto_refresh`, within 2 s; see
[ADR 0015](../decisions/0015-always-fresh-index.md)), so results reflect the
working tree. Only files Git reports or hides, and files indexed while Git
could not vouch for them, are compared with the working tree (every file
where Git attributes can hide a change; [ADR 0040](../decisions/0040-scale-and-robustness.md)).
An item without `freshness` was verified fresh; otherwise `freshness` says
why it may not match. With `auto_refresh = false` these tools never write.

## Protocol

| Mode | Versions | Notes |
|---|---|---|
| `initialize` handshake | `2025-11-25`, `2025-06-18`, `2025-03-26`, `2024-11-05` | The requested version is echoed if supported, else `2025-11-25`. `ping` is answered. `structuredContent` is included from `2025-06-18` |
| Per-request `_meta` | `2026-07-28` | `server/discover`; `io.modelcontextprotocol/protocolVersion` and `…/clientCapabilities` required; results carry `resultType: "complete"`; `tools/list` and `server/discover` carry `ttlMs` and `cacheScope: "private"`; unknown versions → `-32022` with `data.supported` |

- Capabilities: `tools` and `prompts` (`listChanged: false` for both in the
  handshake; empty objects in `server/discover`). No resources, sampling,
  logging or tasks.
- `notifications/cancelled` stops the running request at its next
  cancellation point and suppresses its response; cancelling a queued
  request drops it.
- Messages over 1 MiB, batches, and non-object messages are refused.
- Errors: unknown method `-32601`; malformed `tools/call` (missing `name`,
  unknown tool, non-object `arguments`) and malformed `prompts/get` (see
  [Prompts](#prompts)) `-32602`; tool argument and service
  errors are results with `isError: true`, text `"<kind>: <message>"` and
  `structuredContent.error.kind` — the stable kinds of the CLI
  (`invalid_input`, `not_found`, `already_exists`, `backend`, …) plus
  `invalid_arguments` and `result_too_large`. A server without a usable
  workspace fails every call with `not_a_workspace` or `untrusted_workspace`
  (era-independent: `structuredContent.error.kind` for 2025-06-18 and later,
  the `"<kind>: <message>"` text for older clients).
- Results: clients that receive `structuredContent` (2025-06-18 and later)
  get the JSON result there and terse text content; older clients get the
  JSON result (compact) as text content (see [Text content](#text-content)).
  Context packets' text is the Markdown packet for every client. Results
  over 512 KiB are
  refused with advice to narrow the request rather than cut.

Interoperability: checked by hand on 2026-11-30 with the official
TypeScript SDK client (1.32.2, handshake) and Python SDK client (2.3.0,
negotiated `2025-11-25`), and in a headless Claude Code 2.1.331 session
(search, checkpoint, memory proposal, recovery). Per-request `2026-07-28` mode is covered by
Barnhouse's own tests only.

## Prompts

User-triggered shortcuts (Claude Code lists them as
`/mcp__barnhouse__<name>`; OpenCode exposes MCP prompts too). `prompts/list`
returns four prompts; `prompts/get` returns one `user` text message that
tells the agent which tool to call. They carry instructions, not data, and
need no workspace. [ADR 0072](../decisions/0072-mcp-prompts.md).

| Prompt | Argument | Message |
|---|---|---|
| `recover` | — | Call `barnhouse_task_recover` and continue from its brief. |
| `checkpoint` | `note` (optional) | Call `barnhouse_task_checkpoint` with summary=`"<note>"` and next_steps. Without a note: … with a summary of what is done and next_steps for what is next. |
| `start-task` | `task` (required) | Call `barnhouse_context_compile` with task=`"<task>"`, then read the packet before editing. |
| `before-edit` | `path` (required) | Call `barnhouse_file_context` for path=`"<path>"` and respect its memories. |

Arguments are typed by the user, so they are untrusted: each is flattened to
one line (control characters become one space), capped (`note` and `task`
1,000 characters, `path` 500, ending in `…` when cut) and written as a JSON
string. A blank required argument counts as missing.

Errors are `-32602`: unknown prompt, a missing or blank required argument
(the message names it), an argument that is not a string, an unknown
argument, and non-object `arguments`. Before `initialize` (handshake mode),
`prompts/*` answer `-32600` like `tools/*`. No pagination or
`notifications/prompts/list_changed`: the list is fixed.

## Activity

Every tool call is added to the workspace's
[activity timeline](../decisions/0012-agent-activity.md) after it runs: the
agent name, tool, the main input in one line (query, task description or
memory title; at most 200 characters, `[withheld]` if credential-shaped), the
target, the number of results, the context packet handed over, timing and
whether it failed. Nothing else from arguments or results is kept, and entries
are deleted after 14 days or beyond 50,000 entries (configurable with
`[activity] retention_days` and `max_entries`). Recording never affects the call. Read-only tools
keep `readOnlyHint: true`: the timeline entry is Barnhouse's own audit record. So does
`barnhouse_context_compile`: the packet it stores joins the timeline as Barnhouse's own record (clients such as Claude Code run
read-only calls in parallel and Gemini CLI policies can match on the hint).

## Tools

Arguments are JSON objects; unknown fields are rejected. The input schemas
returned by `tools/list` are generated from the same types that parse the
arguments. *Access*: **read** reads workspace state; **read + stores**
(`barnhouse_context_compile` only) reads workspace state and stores the packet
as Barnhouse's own record, so `context_expand`, `explain` and
`context_feedback` can refer to it by id, and advertises `readOnlyHint: true`
(with `idempotentHint: false`); **record** adds records to the Barnhouse
database (proposals, packet expansions, feedback) and never changes
repositories, configuration or approved memories.

| Tool | Access | Arguments (required in bold) | Result |
|---|---|---|---|
| `barnhouse_status` | read | about (`workspace`, `repositories`, `index`, `backends`), repository, repositories | workspace: id, name, repository count, schema `current/latest`, warnings; repositories: as `repo list --json`, or one as `repo status --json` with `repository`; index: as `index status --json`; backends: as `backends --json`. `repository` is refused except with `repositories`, `repositories` except with `index` |
| `barnhouse_workspace_map` | read | — | repositories and inferred links (package imports, HTTP calls) with evidence |
| `barnhouse_search` | read | **query**, files, exact, repositories, kinds, languages, path_prefix, limit (10), cursor, max_tokens | evidence page: symbols (default, routed per repository, ADR 0008), file paths with `files`, or an exact qualified-name lookup with `exact` (at most one repository; `files`, `kinds`, `languages`, `path_prefix`, `limit` and `cursor` are refused with it) |
| `barnhouse_trace` | read | **targets**, direction (`outgoing`, `incoming`, `both`, `impact`), depth (2), limit (20), max_tokens, tests (false), since | trace report; one target unless `impact` (what depends on the targets, transitively). With `tests`, the affected tests of the working tree's changes or "run everything" (targets are repository ids; never trimmed) |
| `barnhouse_file_context` | read | **path** (`repo:path` or absolute), dependents (true), max_tokens | approved memories citing the file or its symbols; importers, callers of symbols changed since the previous index, HTTP clients of its routes, and inferred users of definitions removed or renamed |
| `barnhouse_memory_search` | read | query, statuses (`approved`), types, categories, scopes, repositories, limit (10), cursor | memory page (projection). Every word must match; when a several-word query matches nothing that way, the first page holds memories matching any word (BM25 order) and `note` says so ([ADR 0054](../decisions/0054-memory-search-any-word-and-ranked-packet-memories.md)) |
| `barnhouse_memory_get` | read | **id** | memory with sources and history |
| `barnhouse_memory_propose` | record | **memory_type**, **title**, **content**, category (`learned`), scope, repository, package_path, task, session, sources, note, confidence, supersedes | the new **proposed** memory, authored by the agent |
| `barnhouse_memory_update` | record | **id**, title, content, category, confidence, clear_confidence, sources | a new **proposed** version; the approved version stays in force |
| `barnhouse_context_compile` | read + stores | **task**, repositories, token_budget, seeds, include_code / include_memories / include_dependencies (true), task_ref, session_ref, agent_role | Markdown packet; `structuredContent`: packet id, tokens, item keys, warnings |
| `barnhouse_context_expand` | record | **packet_id**, extra_tokens | expanded packet (as compile) plus `added` keys |
| `barnhouse_context_explain` | read | **packet_id** | scores, reasons, exclusions, feedback |
| `barnhouse_task_list` | read | statuses (open, in_progress, blocked), limit (20) | `{items, focused_task_id}` |
| `barnhouse_task_get` | read | task_id (focused) | task with checkpoints, sessions, changed files |
| `barnhouse_task_create` | record | **title**, description, repositories, start | the task, authored by the agent |
| `barnhouse_task_update` | record | **task_id**, title, description, status, outcome, start | the task; `start` marks it in progress and focuses it after the other changes apply (`status: open` with `start` reopens a closed task; other statuses with `start` are refused) |
| `barnhouse_task_checkpoint` | record | task_id (focused), **summary**, next_steps | the checkpoint with current Git state |
| `barnhouse_task_recover` | read | task_id (focused) | Markdown recovery brief; `structuredContent`: the full brief |
| `barnhouse_context_feedback` | record | **packet_id**, **item_key**, **rating** (`useful`, `irrelevant`, `missing`), note | the feedback record, attributed to the agent |

Targets and seeds use the CLI syntax (`repo:path`, `repo:path#Symbol`,
`repo#Symbol`, `Symbol`); paths must be repository-relative without `..`.
Memory sources use the `memory propose --source` syntax.

`barnhouse_search`, `barnhouse_trace`, `barnhouse_file_context` and
`barnhouse_context_compile` carry `_meta["anthropic/alwaysLoad"]: true`, so
Claude Code (2.1.285 and later) loads them upfront; the others are found
through tool search.

### Removed names

Merged in [ADR 0030](../decisions/0030-merged-tools.md) and kept as unlisted
aliases in 0.1.0; removed in 0.2.0. Calling one now fails like any unknown
tool (JSON-RPC error `-32602`, ``unknown tool `name` ``). Update client
permission allowlists (`mcp__barnhouse__…`) and scripts to the new names.

| Old name | Use |
|---|---|
| `barnhouse_workspace_overview`, `barnhouse_repository_list`, `barnhouse_repository_status`, `barnhouse_index_status`, `barnhouse_backend_status` | `barnhouse_status` |
| `barnhouse_search_symbols`, `barnhouse_search_files`, `barnhouse_lookup_symbol` | `barnhouse_search` |
| `barnhouse_dependency_trace`, `barnhouse_impact_analysis` | `barnhouse_trace` |
| `barnhouse_task_start` | `barnhouse_task_update` with `start: true` |

### Evidence results (search, lookup, trace, impact)

Leaner than the CLI's `--json` ([ADR 0029](../decisions/0029-lean-mcp-results.md)):

- `provenance` maps each repository to the `backend`, `backend_version` and
  `source_state` (snapshot, commit) of its items; items carry these fields
  themselves only when they differ (another backend).
- Fields that are null, empty lists and `freshness: "fresh"` are left out:
  an item without `freshness` is fresh.
- In trace steps, the evidence omits `repository_id` and `path` when they
  equal the step's `from`.
- `notes` (what traces can resolve) appear only when a trace found nothing
  or a step is inferred.

### Text content

Clients that receive `structuredContent` (2025-06-18 and later) get terse
text: one line per result (`ref L3-9 summary`, `from -> to IMPORTS d1 L2`),
a count, the cursor for more, warnings; `file_context` gives the edit
hooks' text; memory search one line per memory. Older clients get the JSON
as text. `memory_search` returns a projection (id, type, status, title,
content, sources as references; lineage, verification and confidence when
informative) and its `note`, if any; `memory_get` the full record.
`barnhouse_status` with `about: workspace` returns id, name, repository
count, schema `current/latest` and warnings.

Defaults are small for first calls (search and memory 10, traces depth 2
and 20 steps, tasks 20); a page with more results gives its cursor, and a
trace that stops at its limit says how to widen it. Input schemas give
ranges as `minimum`/`maximum` and do not offer `null`.

### Token budgets

`max_tokens` on `barnhouse_search`, `barnhouse_trace` and
`barnhouse_file_context` (no default;
without it results are unchanged) keeps the
leading results that fit, costed at `ceil(chars / 3.5)` of the text content
the client receives: terse lines with `structuredContent`, JSON for older
clients. `structuredContent` holds the same results (it is larger than the
terse text and is not what is measured). Whole results are dropped, never
cut; warnings and freshness always stay, so a very small budget returns no
results. The result adds `budget: {shown, total}`; `total` is `null` when
unknown (there are at least `shown`). A cut search page's `next_cursor`
starts at the first result left out (none when nothing is shown: raise
`max_tokens`). Trace steps are in traversal order, so the nearest stay. File context keeps memories before dependents.

### Ambiguous names

A bare name defined in several places is an `invalid_input` error listing up
to 10 exact ids (`repo:path#Name`) to retry with, ranked: exported, outside
tests, most direct incoming steps, then path. "Exported" follows language
convention (Go capital, no leading `_` in Python, otherwise a definition
line starting with `export`), so members and re-exports can rank as not
exported. At most 50 candidates are examined.

### Path evidence

Each trace and impact step has `path_evidence`: the weakest evidence class
(observed, then contract, derived, inferred) on the path from the start
through that step, taking the strongest path when several reach it at the
same depth. MCP results include it only when it differs from the step's own
class; terse text then adds `(path inferred)` (or `contract`).

## Deliberately not exposed

Agent sessions (reported by hooks or `barnhouse events ingest`; MCP has
no access to the client's session id). Repository registration and removal, indexing, memory approval and
rejection, memory verification, database backup and restore, and
configuration. They change what Barnhouse trusts or stores wholesale and
stay with the local human through the CLI. An agent cannot approve its own
proposals: approval checks the actor kind in the memory service, and MCP
callers are always agents.
