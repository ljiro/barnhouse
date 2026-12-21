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

## Architect ruling on the timing protocol (2026-12-20)
Written before any 42Q4 measurement. The decision rule above stays as written; this section only maps it onto the amended protocol
(`docs/performance/README.md` items 4–6). It replaces the `--sizes 10000 --samples 90` ABBA recipe above.

1. **Control: `barnhouse memory search --json <stem>`** (option a), where `<stem>` is the `--target` stem that the paired commands
   already use. It goes through the same process start, config load, workspace open and SQLite read as `search`, and the memory search
   path (`memory_commands.rs`, `MemoryCommand::Search` → `service.search`) has no Git call. A binary-wide offset (layout, page cache,
   start-up) shows up in it, and the port does not. `--version` is rejected because it opens no database. **Proof before timing:** run
   the control 5× per binary with `PATH` led by a shim `git` that appends to a log and then execs the real Git. The log must stay empty.
   If it does not, stop and call the architect. **Tooling:** `paired-bench.py` accepts only `trace|context_compile|search` as a control.
   An implementer adds `memory_search` as a fourth timed command (same alternation, warm-up and output-identity check) before the run.
   Item 5's control check then applies unchanged.
2. **`search` (paired):** Terraform clone, 5 runs × 40 samples per binary, 5 warm-ups, `--control memory_search`, floor 2%. The port
   **fails** on `search` iff its verdict is `worsens` (5/5 d_r > 0, D > S, D > 2% × M). That is the same as the non-inferiority test
   D > max(2% × M, S): if D > S then every d_r > 0, so the sign condition adds nothing. `trace` and `context compile` are diagnostics
   only, because the rule does not name them.
3. **After-edit hook (separate arm):** `scripts/scale-benchmark.py --sizes '' --repo <clone>`, 3 runs per arm in the order B A A B B A,
   once on Terraform (`--edit-ext .go`) and once on Django (`--edit-ext .py`). Per repository, take the mean of each arm's per-run hook
   p50s. The port **fails** if mean_A − mean_B > max(2% × mean_B, max−min of the B per-run p50s).
4. **Verdict:** KEEP unless any of the three checks fails (`search` on Terraform, hook on Terraform, hook on Django). One failure means
   revert `b078930` alone. **Invalid runs:** the paired control check FAILs, the outputs differ, or a repository's B hook p50s range over
   more than 20% of their median (item 6). In any of these cases, give no verdict, neither keep nor revert. Stop and call the architect
   with the numbers. Do not re-run first.

## Timing result (2026-12-21)
KEEP the Git port. Shim proof held (0 Git calls from 10 `memory search` runs; 4 from one `search`); paired `search` no change (D −0.02 ms,
S 0.09 ms, control ok); hook Terraform −0.9%, Django −0.5%, both inside the 2% threshold; outputs identical, no gate tripped. The AFTER
binary's commit was not recorded (likely the branch tip `4a5053f`). Report: `docs/performance/phase42q4-git-port-timing-2026-12-20.md`.
