# Barnhouse Architecture Audit

- Date: 2026-11-28
- Audited revision: `952d8e1` (branch `m4-graph-search`; `main` is at `b56b358`)
- Scope: the actual code, tests, migrations and docs in this repository, measured
  against the revised product definition (local-first, agent-agnostic engineering
  intelligence platform).

## 0. Summary

Barnhouse today is a **working repository-intelligence foundation**: workspace
management, Git repository registration, and native incremental TS/JS indexing
into SQLite. There is **no** MCP server, search, knowledge graph, memory,
context compiler, task/session model, agent integration, HTTP API or dashboard
yet. Critically for the realignment, **no agent-runtime features were ever
built** (no orchestration, command execution, worktrees, model hosting), so
nothing must be removed — only unused *configuration keys* inherited from the
original spec conflict with the new definition.

The codebase is small (~9.6k lines of Rust in `src`, ~3.4k lines of test
files), has no `TODO`/`unimplemented!` markers, no `unsafe`, and a fully green
baseline. The realignment is therefore mostly **additive**.

## 1. Module inventory

| Crate | Src LoC | Responsibility today | Target subsystem |
|---|---:|---|---|
| `apps/barnhouse-cli` | 779 | `barnhouse` binary: init, workspace status, repo add/list/status/remove, index, index status, config show/schema, doctor. JSON envelope, stable exit codes, Ctrl-C | CLI (command mode) |
| `barnhouse-application` | 1601 | `WorkspaceService`, `RepositoryService`, `IndexService`, `doctor` composition | Application services (shared by all adapters) |
| `barnhouse-domain` | 1072 | Entities (workspace, repository, git snapshot, index types, events), route normalization, storage/Git **ports** | Core domain |
| `barnhouse-config` | 745 | Versioned strict `config.toml`, validation diagnostics, JSON Schema, format-preserving edits | Workspace/config |
| `barnhouse-workspace` | 743 | On-disk layout, discovery, `PathScope`, config/index advisory locks, atomic config writes | Workspace |
| `barnhouse-database` | 1718 | SQLite adapter: checksummed migrations, Workspace/Repository/Index stores | Database |
| `barnhouse-repositories` | 464 | Read-only Git CLI adapter (`GitInspector`), URL redaction usage | Repository Intelligence (Git) |
| `barnhouse-parsers` | 1108 | Language detection, `LanguageAdapter`, Tree-sitter TS/TSX/JS/JSX extractor | Repository Intelligence (parsing) |
| `barnhouse-indexer` | 814 | Discovery (ignores, secrets, symlinks, nested repos), bounded incremental cancellable pipeline | Repository Intelligence (indexing) |
| `barnhouse-observability` | 89 | `tracing` setup (stderr) | Observability |
| `barnhouse-shared` | 443 | Timestamp, Uid, Slug, CancelToken, URL redaction | Shared |

## 2. Implementation status

| Capability | Status | Evidence / notes |
|---|---|---|
| Workspace init/status/doctor, config validation | **Implemented** | CLI + application tests |
| Repository registration, Git inspection, path safety | **Implemented** | 5-repo acceptance test, redaction & fsmonitor tests |
| File discovery, ignore rules, secret exclusion | **Implemented** | discovery tests |
| BLAKE3 hashing, incremental snapshots, cancel/resume | **Implemented** | pipeline tests, real SIGINT test |
| TS/JS symbols, imports, exports, endpoints (heuristic) | **Implemented** | extractor tests |
| Parser coverage & error reporting | **Implemented** | `index status` coverage |
| Index freshness (fresh/stale/dirty/never) | **Implemented** | index service tests |
| HTTP client-call extraction, heritage metadata | **Partial** (branch only) | Extracted in memory; **api_calls are not persisted yet** |
| Python/Go/Rust/Java/C#/PHP/C/C++ parsers | **Missing** | Interface exists; metadata + hashes only |
| Lexical search (FTS5) | **Missing** | FTS5 availability verified by doctor/test only |
| Knowledge graph (edges, traversal, impact) | **Missing** | No `graph_edges`; import specifiers stored unresolved |
| Engineering memory | **Missing** | |
| Contracts | **Missing** | |
| Context compiler | **Missing** | `[context]` config keys exist but are unused |
| Change intelligence | **Partial** | Snapshot diffing implicit in indexing (deleted/changed counts); no `file_changes`, no symbol-level diff |
| Tasks, checkpoints, sessions, agent clients | **Missing** | `events.task_id` column reserved, no FK |
| Agent event model, Claude Code hooks | **Missing** | |
| MCP server | **Missing** | |
| HTTP API, Rust/TS SDK, dashboard | **Missing** | |
| Interactive terminal mode | **Missing** | `barnhouse` without args prints help |
| File watching / daemon | **Missing** | `indexing.watch_files` unused |
| `db backup` / restore | **Missing** | documented manual procedure only |
| Benchmarks | **Missing** | controls documented; no measurements |
| Orchestration, execution, worktrees, model management | **Not present** (never built) | Only config keys remain (see §6) |

## 3. Dependency graph (actual)

```text
barnhouse-cli ─► application, config, database, indexer, observability, repositories, shared, workspace
application  ─► config, domain, indexer, shared, workspace        (dev: database, repositories)
indexer      ─► domain, parsers, shared                            (dev: database)
database     ─► domain, shared
repositories ─► domain, shared
parsers      ─► domain
workspace    ─► config
config       ─► shared
domain       ─► shared
```

No cycles. `domain` has no infrastructure dependencies. SQLite types do not
leave `barnhouse-database`.

## 4. Database schema assessment

Migrations `0001`–`0003` (auto-applied, BLAKE3-checksummed, one transaction each):

| Table | Purpose | Assessment |
|---|---|---|
| `schema_migrations` | applied versions + checksums | Keep |
| `workspaces` | identity, root, config snapshot | Keep |
| `events` | audit log | Keep; becomes the backbone for agent/change events. `task_id` has no FK (tasks table does not exist yet) |
| `repositories` | observed Git state, `current_snapshot_id` | Keep. `id` is a global PK (one DB per workspace, so acceptable) |
| `index_snapshots` | snapshot metadata | Keep. **Rows are never pruned** (metadata grows by one row per run) |
| `files` | content-addressed file versions | Keep. FK to `index_snapshots` prevents snapshot deletion — pruning metadata needs care |
| `snapshot_files` | snapshot membership | Keep |
| `symbols`, `file_imports`, `file_exports` | extraction | Keep; FTS5 and graph tables will be layered on top |
| `index_jobs` | job counters | Keep |

Missing relative to the target: `graph_edges`, `memories`, `memory_sources`,
`contracts`, `tasks`, `task_repositories`, `task_dependencies`,
`context_packets`, `agent_clients`, `agent_sessions`, `file_changes`,
`retrieval_events`, `context_feedback`, FTS5 tables, `file_api_calls`.
**All of these are additive**; no existing table needs to be dropped or
rewritten.

Source code duplication: none today (only hashes, symbols, signatures).

## 5. Architectural violations and weaknesses

1. **Migrations are applied without a backup.** Any read-write command migrates
   in place. Safe so far (all additive), but principle 19 requires a backup
   before every future migration. *Highest-priority fix.*
2. **`StoreProvider::Store` must implement every store trait.** Each new
   subsystem (memory, sessions, …) widens one monolithic bound. Acceptable now;
   split into per-subsystem providers before the trait count grows further.
3. **Application depends directly on infrastructure crates** `barnhouse-workspace`
   (filesystem layout/locks) and `barnhouse-indexer` (pipeline). The indexer is
   generic over the `IndexStore` port, so this is a pragmatic boundary, not a
   leak of SQLite; still, the workspace crate is not behind a port.
4. **Unused configuration keys** (`indexing.incremental`, `indexing.watch_files`,
   `context.*`, `orchestration.*`) are accepted and validated but have no effect.
   This misrepresents functionality (principle 20).
5. **`PathScope`** is used only to compute config paths; indexing relies on
   Git-canonical roots plus "never follow symlinks". Future MCP file reads must
   go through `PathScope`.
6. **Validation duplication**: workspace-name rules exist in both `barnhouse-config`
   and `barnhouse-domain`.
7. **Baseline map** for change detection holds one record per file in memory
   (bounded, but O(files)).
8. **`index_snapshots` growth** (see §4).
9. **Docs refer to the original spec's milestones (M1–M12)**, including
   orchestration/execution milestones that conflict with the new definition.

## 6. Features that conflict with the revised definition

| Item | Where | Conflict |
|---|---|---|
| `[orchestration] max_parallel_agents, require_plan_approval, require_merge_approval` | `barnhouse-config`, `config.toml`, JSON Schema | Implies Barnhouse orchestrates agents and merges |
| Spec milestones M8 (orchestration) / M9 (execution: worktrees, command validation) | `docs/BARNHOUSE-SPECIFICATION.md`, `docs/milestones.md` | Agent-runtime scope now owned by external agents |
| Threat-model rows for command allowlists / worktrees | `docs/security/threat-model.md` | Same |

No code implements these; only configuration and documentation.

## 7. Preserve without modification

- Workspace layout, discovery, locks, atomic no-clobber config writes.
- Strict versioned config parsing and diagnostics.
- Checksummed migration runner (extend with backup, do not replace).
- Git CLI adapter and its safety properties.
- Discovery rules (gitignore, secrets, symlinks, nested repos).
- Content-addressed index storage, atomic snapshot switch, cancel/resume.
- TS/JS extractor and `LanguageAdapter` interface.
- CLI JSON envelope and exit codes.

## 8. Requires refactoring

- Migration runner: pre-migration backup (`VACUUM INTO`) + `db backup`/`db restore`.
- Configuration: deprecate `orchestration.*`; mark `watch_files`, `incremental`,
  `context.*` as not-yet-implemented (warning) until their subsystems exist.
- Store provider: per-subsystem store traits/providers.
- Indexer: persist API calls; add text chunking for lexical search; add a
  post-index graph build hook.
- Events: add a versioned, validated event schema (agent + change events).
- Docs: replace the M1–M12 roadmap with the revised subsystem roadmap.

## 9. Deprecate or remove

- `[orchestration]` config section → deprecated (still parsed, warns, ignored), removed in config version 2 with an explicit migration.
- Spec sections on agent orchestration/execution/worktrees → superseded by `TARGET_ARCHITECTURE.md` (spec kept for history).
- Nothing in code needs removal.

## 10. Risks and migration requirements

| Risk | Impact | Mitigation |
|---|---|---|
| In-place migrations without backup | Data loss if a future migration is wrong | Mandatory `VACUUM INTO` backup before applying any pending migration; restore command; tests |
| `PARSER_VERSION` bumps force full re-parse | Slow first run after upgrade | By design; document; benchmark |
| Large new subsystems (memory, context, MCP) | Scope creep, unclear contracts | `MODULE_CONTRACTS.md` before implementation; one subsystem per change |
| Claude Code hook surface changes over time | Broken integration | Verify against current official docs at integration time; hooks optional, MCP independent |
| FTS5 index size for code text | DB growth | Contentless FTS with chunk metadata; measure |
| Deprecating config keys | Existing `config.toml` files | Keep parsing; warn; no rewrite without explicit command |

## 11. Test baseline

Recorded 2026-11-28 on Apple M5, 24 GB RAM, macOS 26.6, rustc 1.100.1:

- `cargo fmt --all -- --check`: pass
- `cargo clippy --workspace --all-targets --locked -- -D warnings`: pass
- `cargo test --workspace --locked`: **179 passed, 0 failed**, ~7.2 s wall
  (includes real Git repositories and a real SIGINT test)
- Known failures: none. CI workflow exists but has not run on GitHub.
