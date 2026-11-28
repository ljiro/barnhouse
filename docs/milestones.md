# Milestones

| Milestone | Status |
|---|---|
| M1 Rust workspace foundation | **Complete** (2026-11-28) |
| M2 Workspace and repositories | Not started |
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

## Known limitations after M1

- `workspace status` reports configured repositories from `config.toml` only; registration/Git detection is M2.
- Ctrl-C handling is not implemented: there are no long-running jobs yet (arrives with indexing, M3).
- No file logging to `.barnhouse/logs/` yet (directory is created).
- `db backup` is not implemented (M12); see docs/operations/database.md.
- CI workflow exists but has not run on GitHub yet.
