# Target Architecture

Barnhouse is **a local-first, agent-agnostic engineering intelligence platform
for understanding, indexing, remembering and retrieving knowledge across
multiple software repositories.** It gives every coding agent (Claude Code,
Cursor, Cline, OpenBot, …) one persistent, structured, source-backed view of
a workspace.

External agents own reasoning, planning, code generation, editing, command
execution and testing. Barnhouse owns understanding, memory and retrieval. It
never edits source files and never runs commands on behalf of an agent.

**Positioning (approved 2026-11-28).** Barnhouse is the **engineering memory,
context and session layer** for a workspace. Code intelligence (parsing,
symbol search, graphs, impact) is consumed through pluggable
[`KnowledgeBackend`](MODULE_CONTRACTS.md#knowledge-backends)s: the native
Barnhouse index (dependency-free baseline) and optional external engines such
as codebase-memory-mcp. Barnhouse differentiates on structured, provenance-
governed memory, task-specific context compilation with token budgets,
agent-independent session continuity and retrieval evaluation — see the
[competitive assessment](COMPETITIVE_ASSESSMENT_CODEBASE_MEMORY.md).

This document supersedes the agent-orchestration and execution parts of
[`docs/BARNHOUSE-SPECIFICATION.md`](../BARNHOUSE-SPECIFICATION.md) (§4
orchestration/execution services, §7 execution tools, M8–M9). The rest of the
specification (local-first, Rust core, SQLite/FTS5, Tree-sitter, provenance,
safety) remains in force. The current state is tracked in
[`IMPLEMENTATION_STATUS.md`](IMPLEMENTATION_STATUS.md); audited baseline in
[`ARCHITECTURE_AUDIT.md`](ARCHITECTURE_AUDIT.md).

## Principles

1. Rust core; SQLite (FTS5) storage; no hosted model API, vector database or
   cloud service required.
2. Source stays local. Indexing and analysis never modify repositories.
3. Every fact carries provenance (repository, path, lines, snapshot/commit),
   confidence, and an evidence class: **observed**, **statically derived**,
   **inferred** or **contract-based**. Inferred facts are never presented as certain.
4. One set of application services; CLI, MCP, hooks, HTTP API, SDKs and the
   dashboard are thin adapters.
5. Agent-specific formats live only in the Agent Integration Engine.
6. Existing data is preserved: additive migrations, automatic backups.
7. Nothing is documented as implemented until it is tested.

## Subsystems

```text
            ┌──────────── adapters ─────────────────────────────────────────┐
            │ CLI (command + interactive) · MCP (stdio) · hook adapters ·    │
            │ HTTP API (opt-in) · Rust SDK · TS SDK (opt) · dashboard (opt)  │
            └───────────────────────────────┬───────────────────────────────┘
                                            ▼
                      application services (barnhouse-application)
   ┌───────────────┬──────────────┬───────────────┬──────────────┬───────────────┬─────────────────┐
   │ A Repository  │ B Knowledge  │ C Engineering │ D Context    │ E Change      │ F Agent         │
   │ Intelligence  │ Engine       │ Memory        │ Intelligence │ Intelligence  │ Integration     │
   └──────┬────────┴──────┬───────┴───────┬───────┴──────┬───────┴───────┬───────┴────────┬────────┘
          ▼               ▼               ▼              ▼               ▼                ▼
                 domain model + ports (barnhouse-domain) — no infrastructure types
          ▲               ▲               ▲              ▲               ▲                ▲
   SQLite/FTS5 (barnhouse-database) · filesystem/locks (barnhouse-workspace) · Git CLI (barnhouse-repositories)
```

| Subsystem | Responsibility | Where it lives |
|---|---|---|
| **A. Repository Intelligence** | Workspace & repository registration, Git inspection, discovery, ignores, hashing, Tree-sitter parsing, symbol/import/export extraction, snapshots, freshness, coverage | `workspace`, `repositories`, `parsers`, `indexer` (existing) |
| **B. Knowledge Engine** | Routes code-intelligence requests (search, lookup, trace, impact, changes, coverage) to the best available backend by declared capability and language; normalizes results into provenance-carrying evidence; contracts | `barnhouse-domain::knowledge` (interface); native backend and optional codebase-memory-mcp adapter in `barnhouse-knowledge`; routing in `barnhouse-application::backends` (implemented) |
| **C. Engineering Memory** | Decisions, constraints, conventions, contracts, learnings, known bugs, task outcomes; scopes workspace/repository/package/task/session; categories OBSERVED/DERIVED/LEARNED; provenance, versioning, supersession, approval | `barnhouse-application::memory` with `MemoryStore` (implemented, ADR 0006) |
| **D. Context Intelligence** (flagship) | Deterministic task-context packets: candidates, expansion, memory/contract retrieval, freshness, ranking (configurable weights), dedupe, token estimate, budget, explain/expand, feedback, evaluation | `barnhouse-context` (pure ranking, budgeting, rendering) and `barnhouse-application::context` (implemented, ADR 0007) |
| **E. Change Intelligence** | File/symbol change detection between snapshots and from reported events, signature changes, downstream consumers (marked inferred), stale marking, reindex scheduling, change summaries | `changes` (planned) |
| **F. Agent Integration** | Agent clients, sessions, versioned lifecycle events, task association, checkpoints, memory proposals, integration health. Only place that knows Claude Code / OpenBot formats (under `integrations/`) | `barnhouse-application::agent` and the `barnhouse-claude-code` adapter (implemented, ADR 0010); other agents' adapters planned |

Supporting: `config`, `database`, `observability`, `shared`, `domain`,
`application`, `mcp` (stdio adapter, implemented), `apps/barnhouse-cli`, later `api`.

### Crate policy

Crates are created when their subsystem's first change lands, never as empty
placeholders. Existing crate names are kept (`barnhouse-repositories` is the
Git adapter; `barnhouse-application` hosts the services). A subsystem may start
as a module inside `barnhouse-application` and be extracted once its port
surface stabilizes.

### Native indexer scope

The native index is the zero-dependency baseline. It covers what offline
context compilation needs: TS/JS and Python extraction, HTTP endpoints and
client calls, FTS5 symbol/path search, a contentless content-terms index for
ranking (ADR 0013), import resolution, and syntactic call sites resolved at
query time (ADR 0014, which lifted the earlier TS/JS-only freeze). Languages
are added one at a time by demand (roadmap Phase 19). Type resolution,
infrastructure graphs, semantic search and visual exploration are still
obtained from external backends rather than rebuilt.

## Generic agent event model

Versioned, validated JSON events (`schema_version`, `event_type`, `session_id`,
`client`, `occurred_at`, typed `payload`). Initial types: `SESSION_STARTED`,
`SESSION_UPDATED`, `TASK_STARTED`, `CONTEXT_REQUESTED`, `FILES_MODIFIED`,
`TASK_CHECKPOINTED`, `TASK_COMPLETED`, `SESSION_ENDED`, `MEMORY_PROPOSED`.
Adapters translate agent-specific payloads (e.g. Claude Code hook JSON) into
these events; the core never sees agent-specific formats. Events are stored in
`events` and drive change intelligence and memory proposals.

## Interfaces

- **MCP** (stdio; authenticated HTTP only when configured, not implemented):
  workspace, search, knowledge graph, memory, context and feedback tools are
  implemented (ADR 0009); changes and tasks/sessions follow. Reads by default;
  writes are limited to proposals, packets and feedback in the Barnhouse
  database; no shell execution, no filesystem writes. Catalogue in
  `docs/api/MCP_TOOLS.md`.
- **Hooks**: optional and independent of MCP. Claude Code adapter implemented
  (ADR 0010); other agents can send generic events with `events ingest`.
- **CLI**: command mode plus two interactive interfaces for deterministic
  exploration — `barnhouse ui` (full-screen dashboard) and `barnhouse shell`
  (slash commands, inline results); not a coding agent (ADR 0011).

## Removed from scope (never implemented)

Autonomous agent runtime, model hosting or provider management, agent-to-agent
messaging, browser/computer automation, general command execution, agent
source editing, mandatory worktrees, autonomous merges. Retained as supporting
data only: task records, status, task↔repository links, checkpoints, session
metadata, history, approval metadata for Barnhouse-owned memory/config.

## Data ownership

All state lives in `<workspace>/.barnhouse/` (operational) and
`<workspace>/.barnhouse-context/` (shareable knowledge). No source code is
copied into the database: the index stores hashes, symbols, signatures and
line ranges; lexical search uses a contentless FTS index and reads snippets
from disk at query time with a hash check.
