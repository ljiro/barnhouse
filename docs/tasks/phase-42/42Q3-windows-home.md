# 42Q3 — Windows home directory for `setup` and `doctor`

Model: **Sonnet** (`implementer`). Size S. Migration: none. ADR: none. Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why
`apps/barnhouse-cli/src/setup_commands.rs`:
```rust
fn home() -> AppResult<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| AppError::InvalidInput("HOME is not set".into()))
}
```
On Windows, `HOME` is usually unset, so `setup` fails with "HOME is not set", and `doctor`'s integration check (`let home = home().ok()?;`)
silently skips. CI runs Windows, but nothing tests this path there.

## Premise check (first)
1. `grep -rn '"HOME"' apps crates --include=*.rs`. Besides `setup_commands.rs`, `crates/barnhouse-repositories/src/lib.rs` reads `HOME`
   (about line 434). Read it: it is probably the Git environment (Git itself uses `HOME`). **Do not change the Git one** unless it is a user-path
   lookup; report what it is.
2. Check whether the workspace already depends on `dirs` or `home` (`grep -n "dirs\|^home" Cargo.toml */*/Cargo.toml`).

## Task
1. `home()`:
   - Use `HOME` if it is set and non-empty.
   - Else, on Windows only, use `USERPROFILE`.
   - Else, error with a hint: "set HOME (or USERPROFILE on Windows)".
   - No new dependency unless one already exists.
2. `doctor`'s integration check: when `home()` fails, report a **warning** check ("home directory unknown: user-scope integrations not
   checked") instead of returning nothing.

## Correctness bar
- Unit tests with the environment controlled. Use a helper that takes the two values as parameters, so tests don't mutate the process
  environment, which is racy.
- `#[cfg(windows)]` gating where needed. Imports used only on one OS are gated the same way (TEMPLATE.md rule 7).

## Done when
Gate green; `changelog.d/42Q3.md` (Fixed: "`setup` and `doctor` find the home directory on Windows"); board row `committed`.
