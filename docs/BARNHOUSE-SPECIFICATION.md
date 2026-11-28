# Barnhouse
## Product Architecture & Implementation Specification

**Status:** Finalized architecture baseline  
**License:** MIT  
**Product model:** Local-first, CLI-first, agent-agnostic infrastructure for multi-repository software engineering  
**Primary implementation:** Rust core, optional React dashboard  
**Target workspace:** 5–20 independent Git repositories  
**Operating principle:** Core functionality works locally, offline, and without a hosted model API.

---

## 1. Executive summary

Barnhouse is a local-first platform that gives MCP-compatible coding agents a shared, source-backed understanding of software spread across multiple Git repositories.

Barnhouse is not a coding agent and does not host a model. It provides workspace and repository discovery, native incremental source indexing, cross-repository search and dependency relationships, provenance-aware project memory, bounded task-specific context compilation, durable task state and recovery, isolated Git worktrees and guarded execution, an MCP interface, an optional local dashboard, and optional synchronization.

The primary differentiator is the **Context Compiler**: it selects relevant source, relationships, contracts, and approved memory for a task, explains why each item was selected, and produces a bounded evidence packet for an agent.

### Product principles

1. Local-first; core workflows work offline.
2. Agent-agnostic through MCP and a documented SDK.
3. Provider-neutral; no model provider is required by the core.
4. Context-efficient; retrieve evidence selectively instead of loading whole repositories.
5. Workspace-aware across independent Git repositories.
6. Source-backed; claims carry file, symbol, snapshot, and provenance references.
7. Recoverable; indexing and task workflows survive restarts.
8. Safe by default; scope writes, isolate work, and require approval for destructive actions.
9. Modular; start as a modular monolith.
10. Measurable; evaluate retrieval quality, latency, memory, correctness, and task outcomes.

### Non-goals for v1

- Hosting, training, or fine-tuning language models
- Replacing Git or coding agents
- Becoming a cloud IDE
- Requiring a vector database or embedding API
- Requiring Redis, Kubernetes, or distributed services
- Automatically merging or pushing changes without approval
- Treating generated memory as authoritative by default
- Claiming perfect call-graph reconstruction for dynamic languages
- Uploading source code to a cloud service by default

---

## 2. Architecture decision: Rust-first core

The previous TypeScript/Node.js-first core is replaced with a Rust-first architecture. The goal is to reduce runtime overhead and improve control over CPU-intensive indexing, parsing, hashing, concurrency, and memory use.

This is an architectural hypothesis, not a performance guarantee. Poor database design, excessive concurrency, unbounded caches, or inefficient retrieval can outweigh language-level advantages. Barnhouse must include benchmarks and memory profiling from the beginning.

### Recommended stack

| Area | Technology | Responsibility |
|---|---|---|
| Core runtime | Rust, stable toolchain | Application and domain services |
| Async runtime | Tokio, used selectively | Async I/O, MCP transport, background jobs |
| CLI | clap | Command-line interface |
| Serialization | serde | JSON and configuration serialization |
| Validation | serde + schemars / JSON Schema | Typed input validation and schema generation |
| Errors | thiserror / anyhow at boundaries | Typed domain errors and application error context |
| Database | SQLite | Durable local state |
| SQLite access | rusqlite or SQLx SQLite | Typed database access and transactions |
| Full-text search | SQLite FTS5 | Lexical code, memory, and contract search |
| Parsing | Tree-sitter with Rust bindings | Syntax trees and structural extraction |
| File watching | notify | Filesystem change notifications |
| Hashing | BLAKE3 | Fast content fingerprints |
| Git | git CLI adapter initially | Repository status, commits, and worktrees |
| MCP | Rust MCP SDK / protocol adapter | Agent-facing tools and resources |
| Logging | tracing | Structured logs and spans |
| Configuration | TOML or YAML + serde | Versioned workspace configuration |
| Dashboard | React + Vite + TypeScript | Optional local UI |
| Dashboard bridge | Local HTTP API | Calls the same application services |
| Rust tests | cargo test | Unit and integration tests |
| Dashboard tests | Vitest + Playwright | UI and browser-level tests |
| Packaging | cargo-dist or platform build pipeline | Native binaries and release artifacts |

### Dependency selection rules

- Prefer mature, maintained crates with permissive licenses.
- Pin compatible versions and audit the dependency tree for every release.
- Keep the MCP protocol adapter behind an internal interface so the SDK can be replaced.
- Keep database access behind repository interfaces; do not leak SQLite-specific types into domain services.
- Use Tokio only where asynchronous I/O or transport benefits from it.
- Use bounded worker pools for parsing and indexing.
- Avoid introducing a separate service or database for a capability SQLite can handle at the target scale.

### Why not use Rust for every surface?

Rust should own the performance-sensitive and correctness-sensitive core. React remains pragmatic for the optional dashboard. TypeScript is acceptable in the dashboard and its build tooling; it is not the indexing or application core.

The CLI, MCP server, local daemon, and dashboard API must call the same Rust application services. No adapter may implement a second version of business logic.

### Runtime modes

1. **Embedded CLI:** Commands open the local database and execute without a daemon.
2. **MCP stdio server:** Default integration mode for desktop coding agents.
3. **Optional local daemon:** Coordinates file watching and background jobs.
4. **Optional dashboard API:** Localhost-only by default; uses the same application services.
5. **Optional sync provider:** A later adapter; local storage remains operational truth.

The basic CLI and MCP server must not require the daemon.

### Layered architecture

```text
CLI ───────────────┐
MCP stdio ─────────┤
Local HTTP API ────┼──> Application Services
Dashboard ────────┘          │
                             v
                       Domain Model
                             │
                             v
                      Infrastructure Ports
                             │
            ┌────────────────┼────────────────┐
            v                v                v
         SQLite          Filesystem          Git
         FTS5             Tree-sitter         Worktrees
                          Watcher             Sync adapter
```

Dependency direction:
- Interface adapters depend on application services.
- Application services depend on domain types and infrastructure ports.
- Infrastructure implements ports.
- Domain logic must not depend on CLI, MCP, HTTP, SQLite, or dashboard frameworks.

---

## 3. Workspace model and configuration

The workspace root does not need to be a Git repository. It groups multiple independent repositories and Barnhouse-managed context.

### Example workspace

```text
development-workspace/
  .barnhouse/
    config.toml
    state/barnhouse.db
    cache/
    logs/
  .barnhouse-context/
    architecture/
    decisions/
    contracts/
    tasks/
  frontend/.git/
  backend/.git/
  auth-service/.git/
  database/.git/
  shared-library/.git/
  infrastructure/.git/
```

- `.barnhouse/` contains operational state and is normally ignored by Git.
- `.barnhouse-context/` contains human-readable, shareable knowledge and may be version-controlled separately.
- Repositories may be nested under the workspace or registered by absolute path elsewhere.
- Barnhouse must never assume all repositories are clean or on the same branch.

### Example `config.toml`

```toml
version = 1

[workspace]
id = "main-workspace"
name = "Main Software Workspace"

[storage]
mode = "local"
database = ".barnhouse/state/barnhouse.db"
cache = ".barnhouse/cache"

[indexing]
incremental = true
watch_files = true
max_parallel_parsers = 4
max_file_size_bytes = 2000000
ignore = ["node_modules", "vendor", "dist", "build", "coverage", ".git", ".next", "target"]

[context]
default_token_budget = 8000
max_token_budget = 20000
include_provenance = true

[orchestration]
max_parallel_agents = 2
require_plan_approval = true
require_merge_approval = true

[[repositories]]
id = "frontend"
path = "./frontend"
role = "user-interface"
languages = ["typescript", "javascript"]

[[repositories]]
id = "backend"
path = "./backend"
role = "api-service"
languages = ["typescript"]

[[repositories]]
id = "auth-service"
path = "./auth-service"
role = "authentication"
```

Configuration must be versioned, validated on load, and migrated explicitly. Invalid configuration should produce actionable diagnostics rather than silently falling back to unsafe defaults.

---

## 4. Rust module architecture and contracts

Use a Cargo workspace with independently testable crates. Start as a modular monolith; crate boundaries are code organization, not separate processes.

### Crate layout

```text
barnhouse/
  apps/
    barnhouse-cli/
    barnhouse-dashboard-api/
  crates/
    barnhouse-domain/
    barnhouse-application/
    barnhouse-workspace/
    barnhouse-repositories/
    barnhouse-indexer/
    barnhouse-parsers/
    barnhouse-knowledge/
    barnhouse-search/
    barnhouse-memory/
    barnhouse-context/
    barnhouse-orchestration/
    barnhouse-execution/
    barnhouse-sync/
    barnhouse-mcp/
    barnhouse-database/
    barnhouse-observability/
    barnhouse-config/
    barnhouse-shared/
  dashboard/
    src/
  migrations/
  schemas/
  fixtures/
  tests/
    retrieval/
    performance/
    e2e/
  docs/
    architecture/
    decisions/
    api/
    operations/
    security/
  scripts/
  .github/workflows/
  Cargo.toml
  Cargo.lock
  rust-toolchain.toml
  rustfmt.toml
  clippy.toml
  LICENSE
  README.md
  CONTRIBUTING.md
  SECURITY.md
```

### Core contracts

The following are logical contracts. Implement them as Rust traits and typed request/response structs. Keep public types stable and versioned.

**Workspace service**

Responsibilities: initialize a workspace; load and validate configuration; list, register, unregister, and inspect repositories; report workspace health.

```rust
pub trait WorkspaceService {
    fn initialize(&self, request: InitializeWorkspace) -> AppResult<Workspace>;
    fn overview(&self, workspace_id: WorkspaceId) -> AppResult<WorkspaceOverview>;
    fn register_repository(&self, request: RegisterRepository) -> AppResult<Repository>;
    fn list_repositories(&self, workspace_id: WorkspaceId) -> AppResult<Vec<Repository>>;
    fn validate(&self, workspace_id: WorkspaceId) -> AppResult<ValidationReport>;
}
```

**Repository service**

Detect Git roots and repository metadata; read branch, commit, remotes, and status; resolve paths safely within registered scopes; capture repository snapshots. Never assume the workspace root itself is a Git repository.

**Native indexing engine**

Discover files with ignore rules; detect language and parser; hash file contents; parse supported languages; extract symbols, imports, exports, and relationships; persist snapshot-scoped records; support incremental, cancellable, resumable jobs; report parser coverage and errors.

Initial symbol kinds:
`file`, `module`, `namespace`, `class`, `interface`, `function`, `method`, `constructor`, `variable`, `constant`, `type`, `enum`, `property`, `api_endpoint`.

Initial relationship kinds:
`DEFINES`, `CONTAINS`, `IMPORTS`, `EXPORTS`, `CALLS`, `EXTENDS`, `IMPLEMENTS`, `REFERENCES`, `DEPENDS_ON`, `EXPOSES_API`, `CONSUMES_API`, `TESTS`, `CONFIGURES`.

Every extracted relationship records source and target identifiers, relationship type, source file and location, extraction method, confidence, and snapshot identifier.

**Knowledge graph service**

Use relational node and edge tables initially. Support bounded traversal and recursive SQL queries. Distinguish direct, transitive, contract-based, and inferred relationships.

**Search service**

Support symbol name and signature search, file path search, full-text search, repository and language filters, graph-expanded search, and exact symbol lookup. Every result includes repository ID, path, line range where available, snapshot, confidence, and provenance.

**Memory service**

Categories: architecture decision, technical constraint, repository convention, package convention, API contract, implementation learning, known bug, task outcome, operational knowledge.

Scopes: workspace, repository, package, task, agent.

Agent-generated memories are proposals by default. Approved decisions must not be silently overwritten. Memory carries provenance, confidence, status, version, and supersession history. Secrets must never be stored as memory.

**Context Compiler**

The Context Compiler is the main differentiator.

Inputs: task description; optional repository scope; token budget; agent role; include/exclude flags; optional known symbols, paths, or contracts.

Outputs: evidence packet; relevant source snippets and symbols; relevant relationships; approved memories and contracts; source snapshots and provenance; estimated token count and budget; omitted evidence and reasons; stale or uncertain evidence warnings.

Pipeline:
1. Identify candidate repositories.
2. Search symbols, paths, and source text.
3. Expand through relevant dependencies and graph relationships.
4. Retrieve applicable memories and contracts.
5. Filter stale evidence and label snapshot freshness.
6. Rank and deduplicate candidates.
7. Estimate token cost.
8. Enforce budget without discarding mandatory safety or compatibility constraints.
9. Attach provenance.
10. Persist the packet and support explain/expand operations.

Initial ranking heuristic:

```text
score =
  0.30 * relevance
+ 0.25 * dependency_proximity
+ 0.20 * freshness
+ 0.15 * memory_relevance
+ 0.10 * source_confidence
```

These weights are hypotheses to evaluate against labeled retrieval fixtures. Token counts are estimates unless an agent-specific tokenizer adapter is available. The packet must disclose the estimation method.

**Orchestration service**

Manage durable tasks and dependencies, assignment metadata, state transitions, checkpoints, recovery, cancellation, approval requests, and agent handoff records.

Initial task states:

```text
CREATED -> DISCOVERY -> PLANNING -> PENDING_APPROVAL -> READY
        -> IN_PROGRESS -> INTEGRATING -> TESTING -> REVIEW -> COMPLETED
```

Additional states: `BLOCKED`, `FAILED`, `CANCELLED`.

Transitions are enforced by domain logic, not UI or MCP clients. Start with no more than two concurrent implementation agents. Avoid concurrent writers in the same worktree or repository scope.

**Execution service**

Create and inspect Git worktrees; enforce repository and path scopes; validate commands against policy; capture command output and exit status; request approval for privileged operations; clean up only Barnhouse-created resources.

Safety requirements:
- Never run arbitrary shell commands directly from untrusted MCP input.
- Use explicit executable and argument arrays; avoid shell interpolation.
- Use command allowlists and working-directory scopes.
- Require explicit approval for merges and destructive operations.
- Never force-push, hard-reset, run `git clean`, or delete user data.
- Preserve pre-existing user changes.
- Use one writer per worktree.

**Synchronization service**

Optional and deferred. Define a provider interface early, but do not make a cloud backend a v1 dependency. Support idempotent operations, versioned records, conflict detection and explicit resolution, encrypted transport, selective synchronization, and no source-code upload by default.

**Observability and governance**

Track index job lifecycle and parser coverage; search latency and result counts; context packet composition and estimated token use; task transitions and recovery; worktree creation and cleanup; command runs and approvals; errors and performance measurements.

Do not log source contents, credentials, secrets, or full agent transcripts by default.

---

## 5. Native indexing engine

Barnhouse owns its indexing pipeline. Tree-sitter is a parsing dependency, not an external indexing product.

### Language rollout

Prioritize TypeScript, JavaScript, Python, Go, Rust, Java, C#, PHP, C, and C++ in that order.

The first release should validate TypeScript and JavaScript end to end. Parser interfaces must allow additional language adapters. Unsupported languages still receive file metadata, content hashes, and lexical indexing where practical.

### Indexing pipeline

1. Resolve repository root and Git snapshot.
2. Discover files using configured ignore rules and repository ignore files.
3. Enforce file-size and binary-file limits.
4. Calculate BLAKE3 content hashes.
5. Compare against the last successful snapshot.
6. Skip unchanged files.
7. Parse changed files using the appropriate Tree-sitter grammar.
8. Extract symbols, imports, exports, and relationships.
9. Persist updates transactionally.
10. Update FTS5 indexes.
11. Record parse errors and coverage.
12. Mark the snapshot complete only after consistency checks.

A failed or cancelled indexing job must not leave a snapshot marked complete. Preserve the last known-good snapshot.

### Incremental correctness

Handle file creation, modification, deletion, rename, branch switch, commit change, parser version change, ignore-rule change, interrupted indexing, and watcher event loss.

Filesystem notifications are hints, not the sole source of truth. Periodic reconciliation must compare filesystem state with stored hashes.

### Static-analysis confidence

Do not overstate dynamic call resolution. Store extraction method and confidence for each edge. A syntactic import edge is not equivalent to a proven runtime dependency or call edge.

---

## 6. Database design

Use SQLite with foreign-key constraints, migrations, transactions, and explicit indexes. Enable WAL where appropriate and configure busy timeouts. Benchmark durability and concurrency settings rather than blindly maximizing write throughput.

Use stable text IDs or UUIDs and UTC timestamps.

### Core tables

| Table | Fields |
|---|---|
| `workspaces` | `id`, `name`, `root_path`, `config_json`, `created_at`, `updated_at` |
| `repositories` | `id`, `workspace_id`, `name`, `path`, `remote_url`, `default_branch`, `current_branch`, `indexed_commit`, `status`, timestamps |
| `index_snapshots` | `id`, `repository_id`, `commit_sha`, `branch`, `status`, `file_count`, `symbol_count`, `parser_version`, `started_at`, `completed_at` |
| `files` | `id`, `repository_id`, `snapshot_id`, `path`, `language`, `content_hash`, `size_bytes`, `last_indexed_at` |
| `symbols` | `id`, `repository_id`, `file_id`, `snapshot_id`, `parent_symbol_id`, `name`, `qualified_name`, `kind`, `start_line`, `end_line`, `signature`, `content_hash`, `metadata_json` |
| `graph_edges` | `id`, `source_node_id`, `target_node_id`, `relationship_type`, `source_file_id`, `snapshot_id`, `confidence`, `extraction_method`, `metadata_json` |
| `memories` | `id`, `workspace_id`, `repository_id`, `scope`, `type`, `title`, `content`, `source_uri`, `provenance_json`, `confidence`, `status`, `version`, `supersedes_id`, timestamps |
| `contracts` | `id`, `workspace_id`, `repository_id`, `type`, `name`, `version`, `source_uri`, `content_hash`, `content`, `status`, timestamps |
| `tasks` | `id`, `workspace_id`, `parent_task_id`, `title`, `description`, `status`, `priority`, `assigned_agent`, `context_packet_id`, timestamps |
| `task_repositories` | `task_id`, `repository_id`, `access_mode` |
| `task_dependencies` | `task_id`, `dependency_task_id` |
| `context_packets` | `id`, `task_id`, `request_json`, `result_json`, `estimated_tokens`, `token_budget`, `created_at` |
| `worktrees` | `id`, `task_id`, `repository_id`, `path`, `branch`, `base_commit`, `current_commit`, `status`, timestamps |
| `checkpoints` | `id`, `task_id`, `phase`, `state_json`, `created_at` |
| `events` | `id`, `workspace_id`, `task_id`, `event_type`, `payload_json`, `created_at` |
| `approvals` | `id`, `task_id`, `action_type`, `status`, `requested_by`, `decided_by`, `decision_reason`, `created_at`, `decided_at` |

Operational tables may include `index_jobs`, `file_watch_events`, `agent_sessions`, `command_runs`, `sync_operations`, `sync_conflicts`, and `schema_migrations`.

### Search indexes

Use FTS5 for symbol names and signatures, file paths and selected snippets, memory titles and content, and contract names and content.

Use B-tree indexes for foreign keys, repository IDs, snapshot IDs, status fields, and timestamps. Add indexes only where query plans and benchmarks justify them.

### Database requirements

- Foreign keys enabled.
- Migrations are versioned and tested.
- Multi-record changes use transactions.
- Backup and restore are documented and tested.
- Database integrity checks are available through `barnhouse doctor`.
- Snapshot replacement is atomic from the reader's perspective.
- Avoid loading entire repositories or large result sets into memory.

---

## 7. MCP interface

MCP is the primary agent interoperability boundary. Default transport is stdio. Streamable HTTP may be added for explicitly configured local or remote deployments.

Every tool has a versioned JSON schema, validates inputs, bounds outputs, supports pagination where relevant, returns structured errors, supports cancellation where practical, calls application services, enforces repository scope and permissions, and avoids returning entire files unless explicitly requested and bounded.

### Workspace tools

- `barnhouse_workspace_overview`
- `barnhouse_repository_list`
- `barnhouse_repository_register`
- `barnhouse_repository_status`

### Indexing tools

- `barnhouse_index_workspace`
- `barnhouse_index_repository`
- `barnhouse_index_status`
- `barnhouse_check_freshness`

### Search and graph tools

- `barnhouse_search_code`
- `barnhouse_search_symbols`
- `barnhouse_search_files`
- `barnhouse_lookup_symbol`
- `barnhouse_dependency_trace`
- `barnhouse_impact_analysis`
- `barnhouse_graph_query`
- `barnhouse_contract_lookup`

### Memory tools

- `barnhouse_memory_search`
- `barnhouse_memory_get`
- `barnhouse_memory_propose`
- `barnhouse_memory_approve`
- `barnhouse_memory_update`

### Context tools

- `barnhouse_context_compile`
- `barnhouse_context_expand`
- `barnhouse_context_explain`

### Task tools

- `barnhouse_task_create`
- `barnhouse_task_get`
- `barnhouse_task_update`
- `barnhouse_task_checkpoint`
- `barnhouse_task_recover`
- `barnhouse_task_cancel`

### Execution tools

- `barnhouse_worktree_create`
- `barnhouse_worktree_status`
- `barnhouse_execution_validate`
- `barnhouse_execution_request_approval`

MCP defaults:
- Stdio for local agents.
- No unauthenticated network listener.
- HTTP transport disabled unless explicitly configured.
- HTTP requires authentication and an explicit bind address.
- Tool outputs are bounded and provenance-rich.

---

## 8. CLI design

The CLI is the primary user interface. Use `clap`, provide readable terminal output, and support machine-readable `--json` output.

```text
barnhouse init
barnhouse workspace status
barnhouse repo add <path>
barnhouse repo list
barnhouse repo status <repo>
barnhouse index
barnhouse index <repo>
barnhouse index status
barnhouse search <query>
barnhouse symbol <qualified-name>
barnhouse trace <symbol>
barnhouse impact <symbol>
barnhouse memory search <query>
barnhouse memory propose
barnhouse context compile <task>
barnhouse context explain <packet-id>
barnhouse task create
barnhouse task list
barnhouse task status <task-id>
barnhouse task recover <task-id>
barnhouse worktree list
barnhouse mcp serve
barnhouse doctor
barnhouse config show
barnhouse db backup <destination>
```

Requirements: stable exit codes; `--json`; `--quiet` and `--verbose`; clear progress for long jobs; Ctrl-C cancellation with consistent recovery; no destructive defaults; actionable diagnostics.

---

## 9. Optional dashboard

The optional React + Vite application provides workspace overview, repository inventory and status, indexing progress and coverage, graph explorer, context packet inspector, memory browser and approvals, task board and checkpoints, agent activity, worktree status, retrieval/token analytics, and configuration/sync status.

The dashboard talks to a local Rust API that calls the same application services as CLI and MCP.

Security:
- Bind to localhost by default.
- Do not expose an unauthenticated network listener.
- Require explicit configuration for remote access.
- Apply origin protections appropriate to the local API transport.
- Never expose unrestricted filesystem or shell access through dashboard endpoints.

---

## 10. Security and safety model

1. Canonicalize and validate paths; defend against traversal and symlink escapes.
2. Scope every operation to registered repositories and task permissions.
3. Provide read-only mode.
4. Use explicit command allowlists.
5. Require approval for merges and destructive operations.
6. Use isolated Git worktrees for agent changes.
7. Preserve user modifications and untracked files.
8. Exclude common secret files and redact likely credentials from logs.
9. Validate every MCP request.
10. Keep network listeners disabled unless configured.
11. Never run untrusted command strings through a shell.
12. Do not upload source code or secrets through optional sync by default.

Add security tests for path traversal, symlink escapes, malicious MCP arguments, command injection, unauthorized repository access, unsafe cleanup, and approval bypass.

---

## 11. Performance and memory strategy

The Rust-first design is intended to reduce overhead, but Barnhouse must prove its performance with repeatable measurements.

### Memory controls

- Use bounded parser worker pools.
- Apply configurable maximum file sizes.
- Stream file reads and large result sets where possible.
- Avoid retaining syntax trees after extraction unless a measured cache benefit justifies it.
- Bound in-memory caches by bytes, not only entry count.
- Avoid duplicating source text across indexing stages.
- Use compact identifiers and avoid oversized JSON blobs for hot-path data.
- Paginate MCP results.
- Bound context packet size and graph traversal depth.
- Expose memory and queue metrics in diagnostics.
- Ensure cancelled jobs release resources.

### Throughput controls

- Hash and parse only changed files.
- Parallelize independent file parsing with bounded concurrency.
- Batch database writes inside transactions.
- Use prepared statements for hot paths.
- Keep FTS updates incremental.
- Avoid N+1 queries.
- Inspect SQLite query plans for critical retrieval paths.
- Use file watcher events for responsiveness, with periodic reconciliation for correctness.

### Benchmark requirements

Create reproducible fixtures representing small, medium, and large workspaces. Record peak resident memory during full indexing, peak resident memory during incremental indexing, files parsed per second, symbols extracted per second, index duration, search p50/p95 latency, context compilation p50/p95 latency, database size, cache hit rate, idle memory, and memory after repeated indexing cycles.

Compare against a simple baseline such as ripgrep plus repository-local search. Do not publish speed or memory claims without benchmark methodology, hardware details, fixture details, and repeatable results.

Performance goals, not guarantees:
- Incremental indexing skips unchanged files.
- Search usually completes in hundreds of milliseconds on the target workspace.
- Context compilation never requires loading entire repositories into memory.
- Indexing is cancellable and resumable.
- Search results identify stale snapshots.
- Memory use remains bounded under configured concurrency.

---

## 12. Observability and quality metrics

Track index duration, throughput, parser coverage, parse errors by language, search latency and result count, context packet token estimate and evidence composition, duplicate evidence rate, freshness of retrieved evidence, task completion and recovery, worktree creation and cleanup, command execution and approval outcomes, and test pass rate/regressions.

Primary product metric:

**Successful engineering tasks per unit of context consumed**, constrained by correctness, security, and regression rate.

Retrieval metrics: Precision@5, Recall@10, Mean Reciprocal Rank, duplicate evidence rate, estimated tokens per packet, snapshot freshness.

Task metrics: task success rate, test pass rate, regression rate, recovery success rate, and human correction rate.

---

## 13. Testing strategy

### Rust unit tests

Cover path canonicalization and scope checks; ignore rules and file discovery; language detection; parser extraction; content hashing; incremental change detection; graph traversal; search ranking; memory versioning and approval; context deduplication and budget enforcement; token estimation; task state transitions; command policy; worktree safety; and database migrations.

### Integration tests

Use a fixture workspace containing at least five independent repositories. Test cross-repository symbol lookup, import/dependency traversal, incremental modifications, file additions/deletions/renames, branch switches, parser failures, memory lifecycle, context compilation/expansion, MCP contracts, restart/recovery, and worktree isolation/cleanup.

### Contract tests

Validate MCP schemas and tool names, CLI JSON output and exit codes, public Rust SDK types, database migrations, context packet schema, configuration compatibility, and optional sync provider behavior.

### End-to-end acceptance scenario

1. Initialize a workspace.
2. Register frontend, backend, auth, database, and shared-library repositories.
3. Index all repositories.
4. Search for an API endpoint in the backend.
5. Identify frontend consumers and related contracts.
6. Retrieve relevant approved architecture memory.
7. Compile a bounded context packet for a cross-repository change.
8. Explain why each evidence item was included.
9. Create a durable task and isolated worktrees.
10. Simulate changes and run permitted tests.
11. Save a checkpoint.
12. Stop and restart Barnhouse.
13. Recover the task and inspect worktree state.
14. Complete review and close the task without losing user changes.

### Retrieval evaluation

Maintain labeled relevant files, symbols, contracts, and memories for representative tasks. Compare Barnhouse retrieval against simple grep/ripgrep baselines. Track precision, recall, ranking, duplicate rate, freshness, and token use. Do not claim context savings unless evaluation demonstrates them without unacceptable quality loss.

---

## 14. Milestones and implementation order

Implement one milestone at a time. Each milestone must have working tests and documented behavior. Do not represent placeholder tools or stubbed modules as complete.

| Milestone | Scope | Exit criteria |
|---|---|---|
| M1 | Rust workspace foundation | Cargo workspace, shared types, SQLite migrations, CLI skeleton, logging, workspace init |
| M2 | Workspace and repositories | Register/list/status, Git detection, path safety, config validation |
| M3 | Native indexing | File discovery, ignores, TS/JS Tree-sitter, symbols/imports/exports, hashes, incremental snapshots |
| M4 | Graph and search | Relational graph, FTS5, cross-repo search, traversal, impact analysis |
| M5 | Memory | CRUD, Markdown decisions, provenance, versioning, approval |
| M6 | Context Compiler | Retrieval, ranking, dedupe, token estimate, budget enforcement, explainability, expansion |
| M7 | MCP | Stdio server, workspace/search/memory/context tools, schema and contract tests |
| M8 | Orchestration | Durable task state machine, dependencies, checkpoints, recovery, cancellation |
| M9 | Execution | Git worktrees, scope policy, command validation, approvals, safe cleanup |
| M10 | Dashboard | Local Rust API and optional React screens |
| M11 | Synchronization | Optional provider interface, versioning, conflict resolution, encrypted transport |
| M12 | Hardening and release | Security, cross-platform, backup/restore, docs, licensing, CI, release packaging |

M1–M9 are the priority for a complete integrated local system. Dashboard and sync are optional enhancements and must not block the core.

---

## 15. Release acceptance criteria

Barnhouse v1.0 is ready when:
- Multiple independent repositories can be registered in one workspace.
- Native indexing works without a hosted AI API.
- TypeScript and JavaScript parsing is validated end to end.
- Incremental indexing correctly handles edits, deletes, renames, and branch changes.
- Cross-repository search and graph traversal work.
- Search results include provenance and snapshot freshness.
- Memory is versioned, scoped, and approval-aware.
- Context packets are bounded, explainable, and source-backed.
- MCP stdio works with at least two independent MCP-compatible clients.
- Tasks and checkpoints survive process restarts.
- Worktrees are isolated and cleanup is safe.
- Security tests cover path, command, and approval boundaries.
- Backup and restore are tested.
- Documentation and MIT notices are complete.
- Benchmarks report actual memory and latency measurements.

The dashboard and cloud synchronization are optional for v1.0 as long as their absence does not compromise the core architecture.

---

## 16. Licensing and dependency policy

Barnhouse-owned code is released under the MIT License.

Before each release, audit direct and transitive dependency licenses; preserve required notices; verify Tree-sitter grammar licensing for every included language; document optional dependencies and their licenses; avoid copying implementation code from other projects; and keep attribution and third-party notices accurate.

---

## 17. Repository documentation requirements

Maintain:
- `README.md`: product overview, installation, quick start
- `CONTRIBUTING.md`: development setup, coding conventions, tests
- `SECURITY.md`: vulnerability reporting and security model
- `docs/architecture/`: architecture and crate responsibilities
- `docs/decisions/`: architecture decision records
- `docs/api/`: CLI, MCP, and Rust API contracts
- `docs/operations/`: database backup, recovery, troubleshooting
- `docs/security/`: threat model and security tests
- `docs/performance/`: benchmark methodology and results

Keep root `CLAUDE.md` concise. Put detailed implementation guidance in focused project documentation and agent skills so the main instruction file does not become an unbounded context dump.

---

## 18. Claude Code implementation prompt

Use the following prompt in Claude Code after creating the Barnhouse repository and placing this specification at `docs/BARNHOUSE-SPECIFICATION.md`.

```text
You are the lead engineer implementing Barnhouse, a Rust-first, local-first,
agent-agnostic multi-repository coding infrastructure platform.

Treat docs/BARNHOUSE-SPECIFICATION.md as the product and architecture source
of truth. Read it fully before changing code.

CORE PRODUCT
Barnhouse provides workspace-aware repository indexing, cross-repository
search and graph relationships, provenance-aware memory, bounded context
compilation, durable task state, safe Git worktrees, and an MCP interface.
It does not host an LLM. Core functionality must work locally without a
hosted model API.

ARCHITECTURE
- Rust owns the core, CLI, MCP server, indexing, search, memory, context,
  orchestration, execution, and local API.
- React + Vite + TypeScript is allowed only for the optional dashboard.
- Use SQLite and FTS5 for local persistence and search.
- Use Tree-sitter as a parser dependency, not as an external indexing product.
- Keep the system a modular monolith with clear Cargo crate boundaries.
- All adapters call the same application services.
- Keep business logic out of CLI, MCP, and HTTP handlers.
- Keep infrastructure details out of domain types.

WORKING METHOD
1. Inspect the repository and current environment before making changes.
2. Identify existing code, conventions, constraints, and available toolchains.
3. Propose a crate dependency graph and implementation plan.
4. Identify architectural risks and test strategy.
5. Implement M1 only.
6. Run formatting, clippy, unit tests, and integration tests relevant to M1.
7. Report exact files changed, commands run, results, and known limitations.
8. Wait for approval before moving to the next milestone unless explicitly
   instructed to continue.

ENGINEERING RULES
- Use stable Rust and pin toolchain/dependencies appropriately.
- Prefer small, cohesive crates and typed interfaces.
- Use typed errors and validate all external inputs.
- Use bounded concurrency and bounded caches.
- Do not load entire repositories into memory.
- Use transactions for multi-record state changes.
- Preserve the last known-good index snapshot if a job fails.
- Make indexing incremental and resumable.
- Record provenance and confidence for extracted relationships.
- Do not claim precise static call graphs where language semantics do
  not support that claim.
- Do not introduce Redis, Neo4j, Qdrant, Kubernetes, hosted embedding APIs,
  or mandatory cloud services in v1.
- Do not implement cloud sync before the local system is complete.
- Do not create fake implementations or mark stubs as complete.
- Do not claim tests passed unless you actually ran them.
- Do not claim performance improvements without benchmark evidence.

SAFETY
- Never run destructive Git commands without explicit user approval.
- Never force-push, hard-reset, run git clean, or delete user data.
- Preserve existing user modifications and untracked files.
- Do not execute arbitrary shell strings received from MCP.
- Use executable/argument separation, allowlists, and scoped working
  directories.
- Validate canonical paths and defend against symlink escapes.
- Require approval for merges and destructive operations.
- Do not expose an unauthenticated network listener.

SUBAGENTS
Use subagents only for isolated research or implementation tasks with clear
file ownership. The main session owns architecture, shared interfaces,
integration, and final verification. Never allow multiple agents to edit
the same shared files concurrently. Review all subagent changes before
integration.

INDEXING
Implement native indexing in Barnhouse. Start with TypeScript and JavaScript
Tree-sitter parsers, while keeping a parser-adapter interface for Python,
Go, Rust, Java, C#, PHP, C, and C++. Unsupported languages should still
receive file metadata and lexical indexing where practical.

DELIVERY
At each milestone:
- Summarize what works.
- List changed files.
- List commands and tests actually run.
- Report failures and unresolved issues.
- Update documentation and acceptance criteria.
- Do not move on while the current milestone has failing required tests.

Begin with repository inspection and a proposed M1 plan. Do not implement
the entire product in one pass.
```

---

## 19. First implementation session

1. Create a new Git repository named `barnhouse`.
2. Save this document as `docs/BARNHOUSE-SPECIFICATION.md`.
3. Add a concise root `CLAUDE.md` that points to the specification.
4. Ask Claude Code to inspect the repository and propose the M1 plan.
5. Review the crate graph and dependency choices before implementation.
6. Implement and test M1 before starting M2.

Do not begin by building the dashboard or cloud sync. The first meaningful vertical slice should be: initialize a workspace, register repositories, index TypeScript/JavaScript files, persist symbols and imports, and search across repositories.

---

## 20. Performance qualification

Rust is selected because it offers strong control over memory allocation, concurrency, binary size, and CPU-bound work. It is not a guarantee that Barnhouse will outperform every alternative.

The project must establish its own measured baseline. Compare peak memory during indexing, incremental indexing throughput, search and context-compilation latency, database growth, idle memory, and behavior under cancellation and repeated runs.

Tune concurrency, SQLite settings, query plans, caches, and parser lifetimes from measurements. Prefer the simplest implementation that meets measured requirements. Do not add unsafe Rust or complex lock-free structures without a demonstrated need.
