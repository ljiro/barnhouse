# Architecture overview

Barnhouse is a modular monolith: a Cargo workspace whose crates are code
organization boundaries, not processes. See the
[target architecture](TARGET_ARCHITECTURE.md) (the original
[specification](../BARNHOUSE-SPECIFICATION.md) is partly superseded).

## Crates

| Crate | Layer | Responsibility |
|---|---|---|
| `barnhouse-shared` | primitives | `Timestamp` (UTC RFC 3339), `Uid` (UUIDv7), `Slug` IDs; `paths` rules for valid relative paths and secret-like file names (indexer and Git history) |
| `barnhouse-domain` | domain | `Workspace`, `Event`, storage **ports** (`WorkspaceStore`, `StoreProvider`) |
| `barnhouse-config` | domain support | Versioned `config.toml` model, strict parsing, validation, JSON Schema |
| `barnhouse-workspace` | infrastructure (fs) | On-disk layout, discovery, `PathScope`, config lock, atomic config writes |
| `barnhouse-database` | infrastructure | SQLite adapter implementing domain ports; checksummed migrations |
| `barnhouse-repositories` | infrastructure | Read-only Git CLI adapter implementing `GitInspector` |
| `barnhouse-parsers` | infrastructure | Language detection; `LanguageAdapter` interface; Tree-sitter extractors for TS/TSX/JS/JSX, Python and Go |
| `barnhouse-indexer` | infrastructure | File discovery and the incremental, cancellable indexing pipeline |
| `barnhouse-knowledge` | infrastructure | Knowledge backends: TS/JS import resolution, `NativeBackend` (the native index behind `KnowledgeBackend`) and the optional read-only `CbmBackend` (the user's codebase-memory-mcp, run as a subprocess) |
| `barnhouse-observability` | infrastructure | `tracing` subscriber setup (stderr only) |
| `barnhouse-context` | domain support | Pure, I/O-free context building blocks: term extraction, ranking and budget selection, token estimates, packet and recovery-brief Markdown |
| `barnhouse-application` | application | Services: workspace, repository, index, knowledge (with backend routing and the workspace map), memory, context and evaluation, agent work (tasks, sessions, events), database; `doctor` |
| `barnhouse-tui` | adapter | Terminal interfaces: dashboard (ratatui) and slash-command shell, sharing data and view layers (ADR 0011) |
| `barnhouse-claude-code` | adapter | Claude Code hooks: hook input → `AgentEvent`, SessionStart output, printed settings (ADR 0010) |
| `barnhouse-mcp` | adapter | MCP server over stdio: JSON-RPC framing, tool catalogue, dispatch to application services (ADR 0009) |
| `apps/barnhouse-cli` | adapter | `barnhouse` binary: argument parsing and rendering only; `mcp serve` runs `barnhouse-mcp` |

Crates are created when a subsystem's first change lands; there are no
placeholder crates.

## Dependency graph

```text
barnhouse-cli (binary; the only crate that composes infrastructure)
├── barnhouse-mcp ──────────► application, context, domain, workspace
├── barnhouse-tui ──────────► application, context, domain, workspace
├── barnhouse-claude-code ──► domain
├── barnhouse-application ──► context, knowledge, indexer, workspace, config, domain
│     ├── barnhouse-context ────► domain
│     ├── barnhouse-knowledge ──► domain, workspace
│     └── barnhouse-indexer ────► parsers ──► domain
├── barnhouse-database ─────► domain   (implements the store ports)
├── barnhouse-repositories ─► domain   (implements GitInspector)
└── barnhouse-observability
barnhouse-workspace ──► config;   barnhouse-shared holds primitives used by most crates
```

Rules:

- Adapters (CLI, MCP, terminal interfaces, Claude Code hooks; later HTTP)
  translate input and render output; business rules live in the application
  services. The CLI binary composes infrastructure (e.g. passes
  `SqliteStoreProvider` and `GitCli` into the services).
- `barnhouse-application` and the adapter crates must not depend on
  `barnhouse-database` or `barnhouse-repositories` (dev-dependencies only, for
  tests); only the CLI binary composes them.
- `barnhouse-claude-code` depends only on the domain: it translates formats
  and never touches storage.
- `barnhouse-domain` must not depend on SQLite, CLI, MCP, HTTP or dashboard crates.
- SQLite types never leave `barnhouse-database`.

## Indexing pipeline

```text
discovery thread ──candidates──► N parser workers ──results──► writer (caller thread)
   │ gitignore + config ignores, no symlinks,      read, BLAKE3,     batched transactions
   │ no nested repos, secret files excluded        parse, extract    into a running snapshot
   └── size+mtime unchanged → reuse without reading ─────────────────►┘
                                                    complete: consistency checks → atomic switch → prune
```

Storage model: content-addressed `files` (per path + hash + parser version)
with their `symbols`, `file_imports`, `file_exports` and `file_api_calls`; `snapshot_files`
defines snapshot membership; `repositories.current_snapshot_id` is what
readers use. See [ADR 0005](../decisions/0005-index-storage-and-change-detection.md).

Adding a language: implement `LanguageAdapter` in `barnhouse-parsers`,
register it in `Parsers::new`, and bump `PARSER_VERSION`.

## Repository registration protocol

`config.toml` `[[repositories]]` is the source of truth; the `repositories`
table holds observed state (branch, head, remote, availability).

1. Canonicalize the path; resolve the Git working-tree root; reject bare repos,
   repos containing the workspace, and Barnhouse-managed directories.
2. Take the exclusive config lock (`.barnhouse/config.lock`, OS advisory lock).
3. Reject duplicate IDs and overlapping/nested paths.
4. Produce the edited config with `toml_edit` (comments preserved) and validate it.
5. Upsert the DB record + `repository_registered` event (one transaction).
6. Atomically replace `config.toml` (temp + rename) if unchanged since step 2 — the commit point.

Every read-write repository command reconciles: DB rows absent from config are
marked `unregistered`; configured repositories are re-inspected.

## Workspace initialization protocol

1. Validate root, ID and name (nothing is written if invalid).
2. Create directories (idempotent; each must resolve inside the root).
3. Open/create the database, apply migrations, insert workspace + event in one transaction.
4. Write `config.toml` last via temp file + hard link (never overwrites).

`config.toml` is the "initialized" marker. If step 4 is interrupted, rerunning
`barnhouse init` with the same ID resumes without duplicating state.
