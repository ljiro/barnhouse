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
| `IndexStore` | Stable | `SqliteStore` | begin → write_entries* → complete \| abandon. Current snapshot switches atomically only after consistency checks; baseline includes interrupted work; `current_versions` is the current snapshot only. `refresh` (targeted, same commit) and `refresh_walk` (a walk's differences, any commit) change the current list in place in one transaction (ADRs 0055, 0062); `index_repository` tries an in-place walk before a full run. Refresh queue: enqueue (re-queue gets a new id) → queued → dequeue by id / through id. Finished snapshot history bounded to 20 per repository |
| `MemoryStore::memories_citing`, `AgentStore::delivered` / `record_delivered` (per session and agent: `""` is the main agent, else a subagent's `agent_id`; ADR 0060), `IndexStore::previous_snapshot` | Stable | `SqliteStore` | Edit-time context (ADR 0016): approved memories citing a path or path-less symbol; per-session delivery fingerprints (no prompts); the snapshot that was current before the current one; `snapshot_versions` lists any snapshot that still keeps its files (ADR 0023) |
| `GitInspector` | Stable | `GitCli` | Read-only: version, discover_root, inspect, working_state (HEAD and change counts), untracked_paths (bounded), without_untracked_scan (a copy whose status skips the untracked scan; only `search` uses it, ADR 0069). Never modifies repositories; credentials redacted |
| `StoreProvider` | Stable (split outstanding) | `SqliteStoreProvider` | `open(path, CreateIfMissing \| ExistingOnly \| ReadOnly)`. Read-write opens back up then migrate; ReadOnly never writes |
| `SearchStore` | Stable | `SqliteStore` | Trigram FTS5 symbol/path search, exact lookup, current files, imports, endpoints and HTTP calls, BM25 content search over contentless file terms, call sites, all symbols — always restricted to current snapshots |
| `MemoryStore` | Stable | `SqliteStore` | Immutable versions; atomic approve/reject with base-version conflict detection and supersession; filtered FTS search; short-id (suffix) resolution; verification updates |
| `ContextStore` | Stable | `SqliteStore` | Packets without snippets (refused otherwise), parent links, suffix short ids, feedback with events, recent-packet listing |
| `AgentStore` | Stable | `SqliteStore` | Tasks and their repositories, one focused task per workspace, checkpoints (newest first), agent sessions keyed by client and external id, file changes aggregated per session/task/path; activity entries (insert, prune by age and count, list newest first or after an id) |

`StoreProvider` still opens one store implementing every port. Splitting it
into per-subsystem providers, so services depend only on what they use, is
outstanding design debt.

## Knowledge backends

`barnhouse-domain::knowledge` — **Stable**. Implementations: `NativeBackend`
(`barnhouse-knowledge`, tested against the contract check).

| Element | Contract |
|---|---|
| `BackendDescriptor` | Backend id, display name, self-reported version, and a map `Capability → CapabilityInfo` (languages: all or a set; cross-repository flag; limits; caveat notes) |
| `Capability` | `symbol_search`, `text_search`, `file_search`, `symbol_lookup`, `snippet`, `dependency_trace`, `impact_analysis`, `change_detection`, `index_coverage`, `indexing`. A variant is added only together with its trait and accessor |
| `KnowledgeBackend` | Core: `descriptor`, `health` (available / degraded / unavailable), `binding` (repository → opaque external ref), `freshness`. Capability accessors default to `None`; a backend implements only what it supports |
| Capability traits | `SymbolSearch`, `TextSearch`, `FileSearch`, `SymbolLookup`, `SnippetSource`, `DependencyTrace`, `ImpactAnalysis`, `ChangeDetection`, `IndexCoverage`, `BackendIndexing`. All take a `CancelToken`; searches return bounded `Page`s |
| `EvidenceItem` | Backend id + version, native ref (symbols `repo:path#Qualified.Name` via `symbol_ref`, files `repo:path` via `file_ref`, identical across backends; other nodes backend-defined), repository, path, line range, `SourceState` (snapshot / commit / generation / unknown), evidence class, method, confidence (**only if supplied**), freshness, bounded summary. `problems()` enforces the contract |
| `descriptor_problems` | Every implementation's tests must assert it returns no problems (advertised ⇔ implemented) |
| `select_backend` | First usable backend, in configured priority order, that supports the capability for the language |
| Routing (`barnhouse-application::backends`) | Order from `knowledge.backends` (native last). Symbol search: per repository, the first usable backend whose `binding` is set. Other capabilities: first supporting backend; `unsupported` / `not_indexed` answers pass to the next |
| Bounds | Page size ≤ 200, trace depth ≤ 15, summary ≤ 500 chars, repository-relative path prefixes only |
| Errors | `unavailable`, `unsupported`, `not_indexed`, `invalid_request`, `timeout`, `cancelled`, `contract` (external API drift), `backend` |

### NativeBackend capabilities

| Capability | Languages | Notes |
|---|---|---|
| `symbol_search`, `symbol_lookup` | TypeScript, JavaScript | Trigram FTS5 over name, qualified name, signature; exact names first |
| `file_search` | all | Trigram FTS5 over paths |
| `dependency_trace`, `impact_analysis` | TypeScript, JavaScript | File-level `IMPORTS`; relative imports resolved within one repository (derived); package imports as external nodes (observed); path aliases not resolved |
| `index_coverage` | all | Gaps from file status (unsupported, large, binary, parse errors, not in snapshot) |

Evidence from the native backend carries `SourceState::Snapshot` and live
freshness (`classify_index_freshness`).

### CbmBackend capabilities (optional; ADR 0008)

| Capability | Languages | Notes |
|---|---|---|
| `symbol_search` | as indexed by codebase-memory-mcp | `search_graph` BM25; kind/language filters → `unsupported` (served by native) |
| `symbol_lookup` | same | Exact file-relative names via `name_pattern` |
| `snippet` | same | Location from codebase-memory-mcp; text read through `PathScope` from the working tree |
| `dependency_trace`, `impact_analysis` | same | `trace_path` call graph; symbol targets only (file targets → `unsupported`); `CALLS` / `CALLS*n`; class and confidence from CBM resolution |

Transport: one-shot `cli --quiet --json <tool> --args-file` processes of the
configured executable; allowlist `list_projects`, `index_status`,
`search_graph`, `trace_path`; timeout, cancellation, 8 MiB output cap.
Evidence carries `SourceState::Commit` (indexed checkout) or `Generation`.

## Application services (`barnhouse-application`)

| Service | Status | Operations |
|---|---|---|
| `WorkspaceService` | Stable | `initialize`, `overview`, `validate`, `config` |
| `RepositoryService` | Stable | `register`, `unregister`, `list`, `status`, `checks` |
| `IndexService` | Stable | `index(request, cancel, progress)`, `status(repos)` |
| `doctor` | Stable | Composes read-only checks from all services |
| `DatabaseService` | Stage 1 | `backup(destination)`, `restore(source)` |
| `KnowledgeService` | Stable | `search`, `lookup`, `trace`, `impact`, `backends`, `map` (inferred links between repositories, ADR 0011); routes per repository and capability through `backends`, names the answering backend, surfaces caveats and freshness warnings |
| `MemoryService` | Stable | `propose`, `update` (new version), `decide` (humans only), `get` (with history), `search` (approved by default), `verify` |
| `graph` | Stable | `neighbourhood(target, depth)`, `repository_graph(map)`, `render_text`, `to_dot` (ADR 0022) |
| `setup` | Stable | `plan(request)` (read-only: files and diffs), `apply(plan)` (backups, atomic writes, refuses concurrent edits), `integration_problems` for doctor (ADR 0020) |
| `CheckService` | Stable | `check(base, repositories, memory_dirs, consumers)`: findings per changed file with severity; report-only (ADR 0019). Port: `GitInspector::changed_since` |
| `MemoryCaptureService` | Stable | `capture_docs(repositories, dry_run)`, `capture_reviews(review source, repository, limit, dry_run)`; proposals only, idempotent (ADR 0018). Port: `ReviewSource` (`GhCli`, read-only) |
| `MemoryShareService` | Stable | `export(directory, check, prune)` (approved memories as files; never overwrites unknown or pending files), `import(directory, dry_run)` (files become proposals; ADR 0017) |
| `ContextService` | Stable | `compile`, `explain`, `expand`, `feedback` (see ADR 0007); `run_eval` for retrieval evaluation |
| `ActivityService` | Stable | `record` (bounded, screened, attributed to the focused task, prunes), `recent(after_id, session)`, `packets` (ADR 0012) |
| `ChangeService` | Stable | `changes(repositories, dependents)`: per repository, files (content hash) and symbols (definition hash) added, removed or modified between the previous and current snapshot; optionally importers and callers of what was modified, bounded, every cut a warning (ADR 0023). Port: `IndexStore::snapshot_versions`. `record(event)` and `stale(repos)` remain planned |
| `AgentService` | Stable | `create_task`, `update_task`, `start_task` (focus), `get_task`, `list_tasks`, `checkpoint`, `recover`, `ingest(AgentEvent)`, `sessions`, `note_client_processes`, `session_for_process` (ADRs 0010, 0022) |

The MCP adapter (`barnhouse-mcp`, ADR 0009) calls these services with an
`ActorKind::Agent` actor and exposes only the operations listed in
`docs/api/MCP_TOOLS.md`. The terminal interfaces (`barnhouse-tui`, ADR 0011)
call them as the local human, like the CLI.

## Workspace trust (`barnhouse-workspace`, ADR 0075)

| Item | Contract |
|---|---|
| `WorkspaceLayout::discover` | Unchanged: walks up for `.barnhouse/config.toml`. Only for callers that pin or that check afterwards; every unpinned caller uses one of the next two |
| `WorkspaceLayout::discover_owned(start)` | `discover` plus `check_owner`; no trust check. For `workspace trust`, `config validate`, `config path` (they read or list, never open the database or run a program) |
| `WorkspaceLayout::discover_trusted(start, &TrustList)` | `discover_owned` plus: the canonical root must be in the list. Errors `WorkspaceError::NotOwned { path, reason }` and `NotTrusted { root, note }` (both `ErrorKind::Untrusted`, `untrusted_workspace`, CLI exit 16); a failing candidate never falls back to an outer workspace |
| `check_owner(root)`, `check_owner_as(root, euid)` | Unix: `.barnhouse` and `config.toml` via `symlink_metadata`, no links, owned by `euid`, not world-writable; elsewhere `Ok` |
| `TrustStore::at(dir)` | `load() -> (TrustList, Option<problem>)` (fail closed; missing file is empty, no problem), `add(root) -> bool`, `remove(root) -> bool`, `file_path()`, `lock_path()`. Reads and writes as described in ADR 0075; never writes to a workspace |
| `TrustList` | `contains(&Path)`, `entries()`, `problem()` |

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

## Context packet (Stable, flagship)

Request: task text, optional task/session IDs, repository scope, token budget,
include/exclude flags, known paths/symbols. Response: packet ID, workspace ID,
repositories, evidence items (as above, with rank score and inclusion reason),
memories, contracts, estimated tokens + estimation method, budget, excluded
items with reasons, warnings. Deterministic for identical index state and
request. Ranking weights come from configuration.

## Agent events (Stable; `docs/api/agent-events.md`)

```json
{ "schema_version": 1, "event_type": "FILES_MODIFIED", "session_id": "…",
  "client": { "kind": "claude-code", "version": "…" }, "occurred_at": "…Z",
  "payload": { "paths": ["…"] } }
```

Ingested types: `SESSION_STARTED`, `FILES_MODIFIED`, `SESSION_ENDED`. Task
changes and checkpoints are made through the services and recorded as audit
events (`task_created`, `task_updated`, `task_checkpointed`). Unknown
`schema_version`, `event_type` or fields are rejected with `invalid_input`.
Payloads carry labels and paths only.
