# Architecture overview

Barnhouse is a modular monolith: a Cargo workspace whose crates are code
organization boundaries, not processes. See the
[specification](../BARNHOUSE-SPECIFICATION.md) §2 and §4.

## Crates (M1)

| Crate | Layer | Responsibility |
|---|---|---|
| `barnhouse-shared` | primitives | `Timestamp` (UTC RFC 3339), `Uid` (UUIDv7), `Slug` IDs |
| `barnhouse-domain` | domain | `Workspace`, `Event`, storage **ports** (`WorkspaceStore`, `StoreProvider`) |
| `barnhouse-config` | domain support | Versioned `config.toml` model, strict parsing, validation, JSON Schema |
| `barnhouse-workspace` | infrastructure (fs) | On-disk layout, discovery, safe directory creation, no-clobber config writes |
| `barnhouse-database` | infrastructure | SQLite adapter implementing domain ports; checksummed migrations |
| `barnhouse-observability` | infrastructure | `tracing` subscriber setup (stderr only) |
| `barnhouse-application` | application | `WorkspaceService` use cases shared by all adapters |
| `apps/barnhouse-cli` | adapter | `barnhouse` binary: argument parsing and rendering only |

Crates for later milestones (`indexer`, `parsers`, `search`, `memory`,
`context`, `orchestration`, `execution`, `mcp`, `sync`, dashboard API) are
added when their milestone starts — no placeholder crates exist.

## Dependency graph

```text
barnhouse-cli ──► barnhouse-application ──► barnhouse-domain ──► barnhouse-shared
     │                    │   └──────────► barnhouse-workspace ──► barnhouse-config ──► barnhouse-shared
     │                    └──────────────► barnhouse-config
     ├──► barnhouse-database ──► barnhouse-domain   (implements ports)
     ├──► barnhouse-workspace
     └──► barnhouse-observability
```

Rules:

- Adapters (CLI, later MCP/HTTP) depend on application services and compose
  infrastructure (e.g. pass `SqliteStoreProvider` into `LocalWorkspaceService`).
- `barnhouse-application` must not depend on `barnhouse-database`
  (it is a dev-dependency only, for tests).
- `barnhouse-domain` must not depend on SQLite, CLI, MCP, HTTP or dashboard crates.
- SQLite types never leave `barnhouse-database`.

## Workspace initialization protocol

1. Validate root, ID and name (nothing is written if invalid).
2. Create directories (idempotent; each must resolve inside the root).
3. Open/create the database, apply migrations, insert workspace + event in one transaction.
4. Write `config.toml` last via temp file + hard link (never overwrites).

`config.toml` is the "initialized" marker. If step 4 is interrupted, rerunning
`barnhouse init` with the same ID resumes without duplicating state.
