# 42Q4 — One bounded subprocess runner

Model: **Sonnet** (`quality`). Size M. Migration: none. ADR: none. Depends on 42P0 merged, for the timing check.
Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why
Spawning a child process with a timeout, bounded output and pipe draining is written three times, and the copies behave differently:
- **Git, `crates/barnhouse-repositories/src/lib.rs`** (the `run` path). Reads output unbounded, uses `wait_timeout`, then `wait_timeout(REAP_TIMEOUT)` after a kill.
- **`gh`, `crates/barnhouse-repositories/src/gh.rs`.** Reads `take(MAX_OUTPUT_BYTES + 1)`, then drops the pipe **without draining** it, so `gh`
  may get EPIPE instead of a clean "output too large". After a kill it calls an unbounded `child.wait()`.
- **Codebase-memory, `crates/barnhouse-knowledge/src/cbm/transport.rs`.** Bounded reads with draining, a `try_wait` polling loop, and cancellation.

Git calls sit on every hook and search, so any change here must not slow them.

`docs/security/threat-model.md` promises a "60 s timeout, 16 MiB cap" for `gh api` calls. The cap holds, but after a timeout `gh.rs` kills
the child and then calls `let _ = child.wait();` without a bound (scout, 2026-12-19). The git runner bounds its reap with
`child.wait_timeout(REAP_TIMEOUT)`. The orchestrator also runs a `security` review on this diff.

## Premise check (first)
1. Read all three implementations. In the report, make a table per copy covering:
   - timeout
   - output cap (stdout and stderr)
   - drain on overflow
   - reap after kill
   - cancellation
   - environment handling (`REDIRECTING_ENV`, `GIT_NO_LAZY_FETCH`)
   - stdin
2. Confirm the gh EPIPE and unbounded `wait()` claims, or report them false.

## Task
1. Add `barnhouse_shared::process::run_bounded(cmd: Command, limits: Limits, timeout: Duration, cancel: Option<&dyn Fn() -> bool>) ->
   Result<Bounded, ProcessError>`. It must:
   - drain both pipes on worker threads, keeping at most `limits` bytes each and discarding the rest;
   - kill on timeout or cancellation;
   - reap with a bounded wait;
   - report `truncated` flags.

   The caller keeps building its own `Command`, so the environment rules stay in `barnhouse-repositories::run`; **do not move them**.
2. Port `gh.rs` first, then `cbm/transport.rs`, then git: **one commit each**.
3. Every caller keeps its current error messages and exit-code handling. If the git output cap would change behaviour (today it is unbounded),
   set the git limit to "unbounded" and say so. Don't add a cap in this task.

## Correctness bar
- Unit tests with a real child process (`sh -c` on unix, `cmd /C` on Windows, behind `#[cfg]`) for:
  - normal exit
  - output larger than the cap (no EPIPE, `truncated` set)
  - timeout (killed and reaped)
  - cancellation
- The existing git, gh and cbm tests pass unchanged.
- **Timing (orchestrator schedules it in the timing lane; the clerk runs it):** `scripts/scale-benchmark.py --sizes 10000 --samples 90`, before and
  after, order before-after-after-before.
  - Decision rule: keep the git port only if after-edit hook p50 and `search` p50 are each within +2% of before, or within the spread of the
    before runs, whichever is larger.
  - Otherwise revert the git commit alone and keep gh and cbm.

## Done when
Gate green, plus the concurrency test 5× (git runs in hooks). No changelog fragment unless the gh fix is user-visible; if it is, add
"Fixed: large `gh` output no longer fails with a broken pipe". Board row `committed`, then `measured` after timing.
