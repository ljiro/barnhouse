# ADR 0009: Barnhouse MCP server

- Status: accepted
- Date: 2026-11-30

## Context

Agents need Barnhouse's memory, context packets and workspace-wide
knowledge without shelling out to the CLI. The CLI acts as the local human,
so agents using it could approve their own memories (ADR 0006). MCP is the
agent-agnostic interface. codebase-memory-mcp already offers a mature graph
MCP server, so Barnhouse's tools must add workspace scope, memory and
context rather than duplicate it.

## Decision

1. **Adapter crate** `barnhouse-mcp`, used by `barnhouse mcp serve`. It
   translates arguments, calls the same application services as the CLI and
   shapes results; it holds no business rules.
2. **Own protocol layer, no SDK or async runtime.** JSON-RPC 2.0 over
   newline-delimited stdio is small; a hand-written layer keeps the
   dependency set unchanged and lets tests drive it in-process. Requests are
   handled one at a time; a reader thread parses input and applies
   cancellations.
3. **Both protocol eras.** The `initialize` handshake (2024-11-05 to
   2025-11-25), which current clients use, and per-request `_meta`
   versioning (2026-07-28: `server/discover`, `resultType`, `-32022`), as
   the 2026-07-28 revision allows for dual-era servers.
4. **Stdio only.** No listener; HTTP would need authentication and an
   explicit bind address and is not implemented.
5. **Tool surface** (`docs/api/MCP_TOOLS.md`): workspace and index status,
   routed search/lookup/trace/impact, memory search/get/propose/update and
   context compile/expand/explain/feedback. Not exposed: registration,
   indexing, memory approval/rejection/verification, database and
   configuration operations.
6. **Callers are agents.** Every MCP call is attributed to an
   `ActorKind::Agent` named by `--agent` or the client's `clientInfo.name`.
   The memory service refuses approval by non-humans, so proposals reach
   approved knowledge only through a human.
7. **Validation and bounds.** Unknown argument fields are rejected; input
   schemas are generated from the argument types; messages are limited to
   1 MiB and results to 512 KiB (refused, not truncated); node targets with
   absolute, backslash or `..` paths are refused by the shared target
   parser. Argument and service errors are `isError` results with the
   stable error kinds; malformed calls are JSON-RPC errors.
8. **Results.** JSON text content, plus `structuredContent` from
   2025-06-18. Context packets return the Markdown packet as text and a
   summary (packet id, item keys, tokens) as structured content.

## Consequences

- One process serves one workspace; switching workspaces means another
  server entry.
- A long tool call blocks later requests until it finishes or is cancelled.
- Indexing remains a user action: agents see freshness warnings but cannot
  re-index. Exposing it would need an opt-in.
- Sessions, tasks and hooks (Phase 7) will add tools; `listChanged` stays
  false because the list is fixed per binary.
