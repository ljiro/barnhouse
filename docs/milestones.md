# Milestones

| Milestone | Status |
|---|---|
| M1 Rust workspace foundation | **Complete** (2026-11-28) |
| M2 Workspace and repositories | **Complete** (2026-11-28) |
| M3 Native indexing | **Complete** (2026-11-28) |
| M4 Graph and search | Not started |
| M5 Memory | Not started |
| M6 Context Compiler | Not started |
| M7 MCP | Not started |
| M8 Orchestration | Not started |
| M9 Execution | Not started |
| M10 Dashboard (optional) | Not started |
| M11 Synchronization (optional) | Not started |
| M12 Hardening and release | Not started |

## M1 exit criteria

| Criterion | Evidence |
|---|---|
| Cargo workspace | `Cargo.toml`, pinned `rust-toolchain.toml`, workspace lints (`unsafe` forbidden) |
| Shared types | `barnhouse-shared` (Timestamp, Uid, Slug), `barnhouse-domain` (Workspace, Event, ports) |
| SQLite migrations | `migrations/0001_initial.sql`, checksummed runner, rollback/newer/mismatch tests |
| CLI skeleton | `barnhouse init`, `workspace status`, `config show`, `config schema`, `doctor`; `--json`, `--quiet`, `-v`; stable exit codes |
| Logging | `barnhouse-observability` (stderr, `BARNHOUSE_LOG`) |
| Workspace init | Layout creation, validated versioned config, DB record + event, resumable, never overwrites |

## M2 exit criteria

| Criterion | Evidence |
|---|---|
| Register/list/status | `barnhouse repo add/list/status/remove`; `RepositoryService` in `barnhouse-application`; 5-repository acceptance test (`apps/barnhouse-cli/tests/repo.rs`) |
| Git detection | `barnhouse-repositories` (`GitCli`): root discovery, bare-repo rejection, branch/head/upstream/ahead-behind, default branch, remotes, change counts; branch-switch refresh test |
| Path safety | `PathScope` (traversal, absolute, NUL, symlink-escape tests); canonical repository roots; overlap/nesting and workspace-containment rejection |
| Config validation | Format-preserving `config::edit` (validated before write), atomic replace under an exclusive lock, concurrent-modification detection, role validation, doctor repository checks |

## M3 exit criteria

| Criterion | Evidence |
|---|---|
| File discovery, ignores | `barnhouse-indexer::discovery`: gitignore/exclude/global ignores, configured names, no symlinks, no nested repos, secret exclusion |
| TS/JS Tree-sitter | `barnhouse-parsers` TS/TSX/JS/JSX extractor with fixture tests; parse errors recorded, not fatal |
| Symbols/imports/exports | 14 symbol kinds (endpoints heuristic), static/type-only/dynamic/require/re-export imports, named/default/re-export/star/CommonJS exports, with extraction method and confidence |
| Hashes | BLAKE3 per file (stream-hashed above the size limit) and per symbol |
| Incremental snapshots | Content-addressed file versions, mtime/size + hash change detection, atomic switch after consistency checks, pruning; tests for edit, delete, rename, branch switch, ignore change, parser-version change, interrupted and cancelled runs (including real SIGINT) |

## Known limitations

- No file logging to `.barnhouse/logs/` yet (directory is created).
- `db backup` is not implemented (M12); see docs/operations/database.md.
- Repositories without commits register with no head commit; they index normally (working tree content).
- No file watcher or daemon yet; indexing runs on demand (`watch_files` is not used yet).
- Module specifiers are stored as written; resolving them to files across repositories is graph work (M4).
- Only TypeScript/JavaScript have parsers; other languages get metadata and hashes (lexical search arrives with FTS5 in M4).
- No benchmarks yet (see docs/performance/README.md).
- Git invocations use the user's Git configuration (e.g. `safe.directory`), except `core.fsmonitor`, which is forced off.
- Registration requires a Git working tree; plain directories are rejected.
- CI workflow exists but has not run on GitHub yet.
