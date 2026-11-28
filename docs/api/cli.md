# CLI reference

Implemented through M2. Commands from spec §8 not listed here are not yet implemented.

## Global options

| Option | Description |
|---|---|
| `-w, --workspace <PATH>` | Workspace root (env `BARNHOUSE_WORKSPACE`). Default: nearest workspace at or above the current directory. |
| `--json` | Print one JSON document to stdout. |
| `-q, --quiet` | Print errors only. |
| `-v` (repeatable) | Log verbosity: `-v` info, `-vv` debug, `-vvv` trace. Logs go to stderr. `BARNHOUSE_LOG` overrides the filter. |

## Commands

| Command | Description |
|---|---|
| `barnhouse init [PATH] [--id ID] [--name NAME]` | Initialize a workspace. Never overwrites an existing one. |
| `barnhouse workspace status` | Identity, paths, schema version, configured repository count. |
| `barnhouse repo add <PATH> [--id ID] [--role ROLE] [--language L]...` | Register a Git working tree. A subdirectory resolves to its repository root (with a warning). Paths inside the workspace are stored relative (`./name`); others absolute. |
| `barnhouse repo list` | Registered repositories with live branch, head, change counts. Refreshes stored metadata. |
| `barnhouse repo status <ID>` | Detailed status: branch, head, upstream ahead/behind, default branch, remotes (credentials redacted), changes. |
| `barnhouse repo remove <ID>` | Unregister. Never touches repository files; history is kept with status `unregistered`. |
| `barnhouse config show` | Effective configuration (defaults applied), TOML or `--json`. |
| `barnhouse config schema` | JSON Schema for `config.toml`. |
| `barnhouse doctor` | Read-only health checks (config, layout, schema, integrity, FKs, FTS5, Git, repository paths/overlaps/records). |

## JSON envelope (schema_version 1)

```json
{ "schema_version": 1, "ok": true,  "data": { ... } }
{ "schema_version": 1, "ok": false, "error": { "kind": "invalid_config", "message": "...", "diagnostics": [ { "key": "...", "message": "..." } ] } }
```

Error `kind` values: `invalid_input`, `invalid_config`, `not_a_workspace`,
`not_found`, `already_exists`, `git`, `storage`, `io`, `internal`.

## Repository status values

`active` (present Git working tree root), `missing` (path does not exist),
`not_git` (no longer a repository root), `unregistered` (removed from config).

## Exit codes (stable)

| Code | Meaning |
|---|---|
| 0 | Success |
| 1 | Internal error |
| 2 | Usage error or invalid input |
| 3 | Invalid configuration |
| 4 | Not inside a Barnhouse workspace |
| 5 | Already exists (e.g. workspace already initialized) |
| 6 | Storage/database error |
| 7 | `doctor` found failing checks |
| 8 | Filesystem I/O error (including config lock contention) |
| 9 | Not found (e.g. unknown repository ID) |
| 10 | Git unavailable or a Git command failed |
