# 42Q6 — One atomic write, one `io_error`

Model: **Sonnet** (`quality`). Size S. Migration: none. ADR: none. Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why
Three copies write a temporary file and rename it over a target. Scout report, 2026-12-19; the orchestrator read all three:

| Site | Temp name | `create_new` | Permissions | `sync_all` | Directory fsync | Kept at the call site |
|---|---|---|---|---|---|---|
| `crates/barnhouse-workspace/src/lib.rs` `replace_config` | `state_dir/.config.toml.tmp-<pid>` | yes | not copied | yes | yes (unix) | refuses if the current text ≠ `expected_current` |
| `crates/barnhouse-application/src/setup.rs` `apply` (loop body) | `<dir>/.<name>.barnhouse-tmp-<pid>` | yes | **copied** from the existing target | yes | no | plan-unchanged check and backups first. The path is already resolved by `resolve_target` (a symlinked home file is written at its target; a symlinked workspace directory pointing outside is refused). **Do not change that.** |
| `crates/barnhouse-application/src/memory_share.rs` `write_file` | `<dir>/.<name>.tmp-<pid>` | yes | not copied | yes | no | refuses a non-regular target (symlink, directory) |

`fn io_error(path, source) -> AppError` is identical in `setup.rs`, `memory_share.rs` and `config_migrate.rs`.

**Out of scope:**
- `crates/barnhouse-repositories/src/flag_cache.rs` `store`: a cache, with errors swallowed on purpose.
- `crates/barnhouse-workspace/src/lib.rs` `write_new_file`: a hard link for exclusive creation, which is a different guarantee.

## Premise check (first)
1. Re-read the three functions and confirm the table row by row. Any difference: stop and report.
2. `crates/barnhouse-application/Cargo.toml` depends on `barnhouse-workspace` (expected: yes).

## Task
1. Add to `barnhouse-workspace`: `pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()>`.
   - Create the temp file `<dir>/.<name>.tmp-<pid>-<counter>` with `create_new`.
   - Write, then `sync_all`.
   - If `path` exists, copy its permissions to the temp file.
   - Rename over `path`.
   - On unix, fsync the parent directory.
   - On any error, remove the temp file and return the error.
2. **Allowed behaviour changes, and only these:**
   - every caller now keeps an existing file's permissions;
   - every caller now fsyncs the directory;
   - temp names change (not observable).

   Everything else stays the same:
   - preconditions stay at the call sites;
   - error types and message texts are unchanged;
   - `resolve_target` is untouched.
3. Add `WorkspaceError::io(path, source)` (a constructor) and use it in place of the three `io_error` bodies. Callers still return
   `AppError::Workspace(WorkspaceError::Io { .. })`.
4. Port the call sites, **one commit each**: `memory_share`, then `setup`, then `replace_config`.

## Correctness bar
- Unit tests for `write_atomic`:
  - a new file;
  - replacing an existing file (bytes equal);
  - a 0o600 file stays 0o600 (unix);
  - no temp file is left after success;
  - after a forced failure (read-only directory, unix) the temp file is removed and the old file is intact.
- One test per caller: replacing a 0o600 file keeps 0o600.
- Existing setup, config and memory-share tests pass unchanged.
- The gate passes, and `just concurrency 3` (config writes happen under the config lock while hooks run).

## Done when
Gate green. Write `changelog.d/42Q6.md` ("Changed: files Barnhouse rewrites keep their permissions"). Set your board row to `committed`.
