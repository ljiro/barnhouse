# 42R2 — CI: stale skip filter, cache, changelog check, Node 24 actions

Model: **Sonnet** (`implementer`). Size S. Migration: none. ADR: none. Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why
- `.github/workflows/ci.yml` runs the concurrency tests serially first, then runs the workspace tests with a `--skip` list so they do not run
  again in parallel. One entry, `--skip commit_history_is_reread_while`, matches no test (verified 2026-12-19). The test it meant,
  `a_commit_landing_while_hooks_mcp_servers_and_an_index_run_ends_indexed` in `apps/barnhouse-cli/tests/concurrency.rs`, therefore runs
  in the parallel step too, which the comment in `ci.yml` says causes busy-timeout flakes on slow runners.
- The skip list is maintained by hand, so a renamed test silently escapes it again.
- There is no build cache, and the changelog fragment checker (`scripts/check-changelog-fragments.py`) is not run in CI
  (`changelog.d/README.md` says it is not part of `cargo test`).
- `actions/checkout@v4` targets Node 20 (deprecation warning on every run).

## Premise check (first)
`grep -n "fn " apps/barnhouse-cli/tests/concurrency.rs` and compare it with every `--skip` in `ci.yml`. List any test that is in neither list.

## Task
1. **Replace the skip list with a target filter.** Exclude the whole concurrency test binary from the second step, instead of naming tests:
   - Run `cargo test --workspace --locked --no-fail-fast --exclude barnhouse-cli`.
   - Then run `cargo test -p barnhouse-cli --locked --no-fail-fast --lib --bins --test it` (check the test target names in
     `apps/barnhouse-cli/Cargo.toml` and `tests/`; include every target except `concurrency`).
   - **Premise:** every test in the old skip list lives in `concurrency.rs` (verified for all eight patterns on 2026-12-19). Re-check, and
     if any is elsewhere, keep a `--skip` for it.
2. Add `Swatinem/rust-cache` (current major, pinned) after the toolchain step.
3. Add a step `python3 -I -B scripts/check-changelog-fragments.py` (on Ubuntu only; `if: runner.os == 'Linux'`).
4. Bump `actions/checkout` to its current Node 24 major version (write the version and the date you checked in the commit message).

## Correctness bar
- Locally: run the two new test commands and the concurrency command; together they must run the same set of tests as `cargo test --workspace`
  (compare the `test result:` counts; report all three numbers).
- YAML parses (as in 42R1). Do not push or trigger CI; the orchestrator's next push to `main` is the real check.

## Done when
One commit, your board row `committed`, and a report with the test-count comparison.
