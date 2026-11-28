# Implementation Status

What works today, by subsystem of the [target architecture](TARGET_ARCHITECTURE.md).
"Implemented" means covered by automated tests in this repository. This file
replaces the original M1–M12 roadmap (`docs/milestones.md`).

Last updated: 2026-11-28 · 196 tests passing.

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

## B. Knowledge Engine — not started

Lexical search (FTS5), graph edges, import resolution, trace, impact, contracts.
Planned migration `0004`.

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
