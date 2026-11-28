# Milestones

| Milestone | Status |
|---|---|
| M1 Rust workspace foundation | **Complete** (2026-11-28) |
| M2 Workspace and repositories | **Complete** (2026-11-28) |
| M3 Native indexing | Not started |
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

## Known limitations

- Ctrl-C handling is not implemented: there are no long-running jobs yet (arrives with indexing, M3).
- No file logging to `.barnhouse/logs/` yet (directory is created).
- `db backup` is not implemented (M12); see docs/operations/database.md.
- Repositories without commits register with no head commit; indexing them (M3) will be a no-op.
- Git invocations use the user's Git configuration (e.g. `safe.directory`), except `core.fsmonitor`, which is forced off.
- Registration requires a Git working tree; plain directories are rejected.
- CI workflow exists but has not run on GitHub yet.
