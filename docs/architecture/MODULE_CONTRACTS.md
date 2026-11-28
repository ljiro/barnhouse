# Module Contracts

Contracts between subsystems. **Stable** contracts exist in code and are
covered by tests; **Planned** contracts are design commitments that will be
refined when implemented (and moved to Stable only with tests).

Rules for every contract:

- Inputs are validated at the boundary; errors are typed (`AppError` →
  `ErrorKind`, stable snake_case names).
- Outputs are bounded (pagination or limits) and carry provenance.
- No SQLite, Git-CLI, MCP or agent-specific types cross a port.
- Long operations accept a `CancelToken`.
- Multi-record writes are transactional.

## Domain ports (`barnhouse-domain::ports`)

| Port | Status | Implemented by | Contract |
|---|---|---|---|
| `WorkspaceStore` | Stable | `SqliteStore` | Create (with event, atomic), get, list, count events, schema status, health |
| `RepositoryStore` | Stable | `SqliteStore` | Upsert record (+ optional event, atomic); rows are never deleted (status `unregistered`) |
| `IndexStore` | Stable | `SqliteStore` | begin → write_entries* → complete \| abandon. Current snapshot switches atomically only after consistency checks; baseline includes interrupted work |
| `GitInspector` | Stable | `GitCli` | Read-only: version, discover_root, inspect. Never modifies repositories; credentials redacted |
| `StoreProvider` | Stable (to be split) | `SqliteStoreProvider` | `open(path, CreateIfMissing \| ExistingOnly \| ReadOnly)`. Read-write opens back up then migrate; ReadOnly never writes |
| `SearchStore` | Planned | `SqliteStore` | FTS5 queries over symbols, paths and code chunks restricted to current snapshots |
| `GraphStore` | Planned | `SqliteStore` | Load resolution inputs; replace derived edges atomically; neighbor queries with depth/limit |
| `MemoryStore` | Planned | `SqliteStore` | Versioned records; supersession; approved records immutable except via explicit supersede |
| `SessionStore` | Planned | `SqliteStore` | Agent clients, sessions, tasks, checkpoints, events |

Before more than two planned stores are added, `StoreProvider` will be split
into per-subsystem providers so services depend only on what they use.

## Application services (`barnhouse-application`)

| Service | Status | Operations |
|---|---|---|
| `WorkspaceService` | Stable | `initialize`, `overview`, `validate`, `config` |
| `RepositoryService` | Stable | `register`, `unregister`, `list`, `status`, `checks` |
| `IndexService` | Stable | `index(request, cancel, progress)`, `status(repos)` |
| `doctor` | Stable | Composes read-only checks from all services |
| `DatabaseService` | Stage 1 | `backup(destination)`, `restore(source)` |
| `SearchService` | Planned | `search_code`, `search_symbols`, `search_files`, `lookup_symbol` |
| `GraphService` | Planned | `rebuild`, `trace`, `impact`, `query`, `contract_lookup` |
| `MemoryService` | Planned | `search`, `get`, `propose`, `approve`, `update`, `supersede` |
| `ContextService` | Planned | `compile(request) → ContextPacket`, `expand`, `explain`, `feedback` |
| `ChangeService` | Planned | `analyze(since)`, `record(event)`, `stale(repos)` |
| `AgentService` | Planned | `register_client`, `session_start/update/end`, `ingest(event)`, `checkpoint` |

## Evidence and provenance model (all subsystems)

Every item returned to an adapter carries:

| Field | Meaning |
|---|---|
| `repository_id`, `path`, `start_line`/`end_line` | Location (when applicable) |
| `snapshot_id`, `commit_sha` | Source snapshot |
| `evidence` | `observed` \| `derived` \| `inferred` \| `contract` |
| `extraction_method` | `syntactic` \| `heuristic` \| `resolution` \| `reported` |
| `confidence` | 0–1, method-specific, not a probability claim |
| `freshness` | `fresh` \| `stale` \| `dirty` \| `unknown` |

## Context packet (Planned, flagship)

Request: task text, optional task/session IDs, repository scope, token budget,
include/exclude flags, known paths/symbols. Response: packet ID, workspace ID,
repositories, evidence items (as above, with rank score and inclusion reason),
memories, contracts, estimated tokens + estimation method, budget, excluded
items with reasons, warnings. Deterministic for identical index state and
request. Ranking weights come from configuration.

## Agent events (Planned)

```json
{ "schema_version": 1, "event_type": "FILES_MODIFIED", "session_id": "…",
  "client": { "kind": "claude-code", "version": "…" }, "occurred_at": "…Z",
  "payload": { "paths": ["…"] } }
```

Unknown `schema_version` or `event_type` is rejected with `invalid_input`.
Payloads never contain secrets or full transcripts.
