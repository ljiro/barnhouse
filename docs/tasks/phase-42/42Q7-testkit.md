# 42Q7 — `barnhouse-testkit`: one `git()` for tests

Models:
- **Sonnet** (`quality`) builds the crate and ports two files.
- **Haiku** (`janitor`) ports the rest from the list below.

Size M. Runs **alone**: it touches test files in most crates. It starts after Wave 2 is merged. Read [TEMPLATE.md](../TEMPLATE.md) and
[README.md](README.md) first.

## Why
`fn git(dir: &Path, args: &[&str])` is defined **12 times** in test code. Scout report, 2026-12-19:
- `apps/barnhouse-cli/src/main.rs` (test module)
- `apps/barnhouse-cli/tests/it/common.rs`
- `apps/barnhouse-cli/tests/concurrency.rs`
- `crates/barnhouse-repositories/src/tests.rs`
- `crates/barnhouse-tui/src/tests.rs`
- `crates/barnhouse-application/src/` (7 files):
  - `repository_tests.rs`
  - `agent_tests.rs`
  - `context_tests.rs`
  - `index_tests.rs`
  - `memory_tests.rs`
  - `edit_context_tests.rs` (this one is `pub(crate)`)
  - `knowledge_tests.rs`

All 12 copies pass `-c init.defaultBranch=main -c commit.gpgsign=false` and set `GIT_CONFIG_GLOBAL=/dev/null` and `GIT_CONFIG_NOSYSTEM=1`.
They differ only in:
- **identity:** `Test` / `test@example.invalid` in two copies, `T` / `t@example.invalid` in the rest;
- **failure check:** `status.success()` against `.success()` on the unwrapped status.

Two more places set the same options inline: `apps/barnhouse-cli/tests/it/cli.rs` and `crates/barnhouse-mcp/src/tests.rs`.

## Premise check (first)
1. `git grep -n "fn git(" -- crates apps`: the 12 definitions, with the same options and environment. A copy with any other difference is
   ported only if the difference is the identity.
2. Does any test assert on the author name or email? Grep assertions for:
   - `"T <"`
   - `Test <`
   - `t@example.invalid`
   - `test@example.invalid`

   If one does, that file keeps its identity: the kit takes the identity as a parameter, or the file is not ported.
3. Record the per-crate test totals before the change (`cargo test --workspace`, the `test result:` lines). They are the bar.

## Task
1. New crate `crates/barnhouse-testkit`:
   - `publish = false`;
   - depends only on `std` (and `tempfile` if needed). **No Barnhouse crate**, so any crate can use it as a dev-dependency.

   It contains:
   - `git(dir, args)`: panics with the args and Git's stderr on failure;
   - `git_out(dir, args) -> String`;
   - `commit_all(dir, message)`;
   - `init_repo(dir)`: `git init` plus one commit of whatever is there;
   - the identity as constants.
2. The `quality` agent ports `crates/barnhouse-repositories/src/tests.rs` and `crates/barnhouse-application/src/index_tests.rs`. Each file
   gets one commit, which also adds the dev-dependency.
3. The `janitor` ports the other ten from the list above, one commit per file. A file whose tests fail after two attempts is reverted and
   reported.
4. Not in this task:
   - the per-file `workspace()` builders in `apps/barnhouse-cli/tests/it/` (each builds different repositories; a builder API is a design
     question);
   - the inline copies in `it/cli.rs` and `mcp/src/tests.rs`.

## Correctness bar
- Per-crate test totals are identical before and after (746 in total on macOS as of `886512e`).
- No assertion changed.
- The gate passes, plus `just concurrency 3` (`concurrency.rs` is ported).
- Windows: `GIT_CONFIG_GLOBAL=/dev/null` already works there (CI runs these tests). Keep the value as it is.

## Done when
Gate green and board row `committed`. Report the totals table (before and after), files ported, files skipped and why. No changelog fragment.
