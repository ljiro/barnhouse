# Implementation Status

What works today, by subsystem of the [target architecture](TARGET_ARCHITECTURE.md).
"Implemented" means covered by automated tests in this repository. This file
replaces the original M1–M12 roadmap (`docs/milestones.md`).

Last updated: 2026-11-28 · 205 tests passing.

## A. Repository Intelligence — implemented (TypeScript/JavaScript)

| Capability | Status | Commands |
|---|---|---|
| Workspace init, layout, discovery, validated versioned config | Implemented | `init`, `workspace status`, `config show`, `config schema` |
| Repository registration, Git inspection (read-only), path safety, credential redaction | Implemented | `repo add/list/status/remove` |
| File discovery: gitignore, configured ignores, no symlinks, no nested repos, secret exclusion | Implemented | `index` |
| BLAKE3 hashing; incremental, cancellable, resumable snapshots; atomic switch | Implemented | `index [--full]`, Ctrl-C |
| TS/TSX/JS/JSX symbols, imports, exports; heuristic endpoints | Implemented | `index` |
| Class/interface heritage, HTTP client calls | Extracted; **not yet persisted** (graph/search stage) | — |
| Coverage, parse errors, freshness (fresh/stale/dirty/never) | Implemented | `index status` |
| Python, Go, Rust, Java, C#, PHP, C, C++ parsers | Not started (metadata + hashes only) | — |
| File watching | Not started (`watch_files` warns) | — |

## B. Knowledge Engine — interface implemented

| Capability | Status |
|---|---|
| `KnowledgeBackend` interface, capabilities as data, normalized evidence, contract check, backend selection | Implemented (types and pure functions; tested with fake backends) |
| Native backend (minimal FTS5 symbol/path search, persisted heritage and HTTP calls) | Planned (Phase 2) |
| codebase-memory-mcp adapter (optional, read-only) | Planned (Phase 5) |
| Native call graphs, extra languages, type resolution, semantic search | **Not planned** — obtained from external backends |

## C. Engineering Memory — not started

## D. Context Intelligence — not started

`[context]` settings are accepted and reported as unused.

## E. Change Intelligence — partial

Snapshot comparison during indexing (parsed/reused/deleted counts, branch and
commit tracking, freshness). No `file_changes` records, symbol-level diffs or
downstream impact yet.

## F. Agent Integration — not started

No event model, sessions, MCP server or Claude Code hooks yet.

## Operations and safety

| Capability | Status | Commands |
|---|---|---|
| Health checks (config, deprecations, layout, schema, integrity, FKs, FTS5, Git, repositories) | Implemented | `doctor` |
| Checksummed, transactional migrations | Implemented | automatic |
| Automatic pre-migration backups | Implemented | automatic |
| Consistent backup; validated restore with pre-restore copy | Implemented | `db backup`, `db restore --yes` |
| Migration tested against a committed real database (schema v3) | Implemented | `fixtures/databases/` |
| Benchmarks | Not started | — |

## Roadmap (approved phases)

| Phase | Scope | Status |
|---|---|---|
| 1 | `KnowledgeBackend` interface, documentation | **Done** |
| 2 | Native backend + minimal search | Next |
| 3 | Engineering memory engine | Planned |
| 4 | Context compiler, budgets, evaluation harness | Planned |
| 5 | codebase-memory-mcp adapter (optional) | Planned |
| 6 | Barnhouse MCP server | Planned |
| 7 | Sessions, tasks, checkpoints, Claude Code hooks | Planned |

## Interfaces

| Interface | Status |
|---|---|
| CLI command mode (JSON envelope, stable exit codes) | Implemented |
| CLI interactive mode | Not started |
| MCP server | Not started |
| HTTP API, Rust/TS SDKs, dashboard | Not started |

## Deprecated

- `[orchestration]` configuration: ignored with a warning; removed in
  configuration version 2. Barnhouse does not orchestrate agents, run commands
  or manage worktrees; external agents own those capabilities.
