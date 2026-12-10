# ADR 0053: One write transaction per hook

- Status: implemented; no latency change measured; Windows lock failures not seen in 5 of 5 CI runs since
- Date: 2026-12-10
- Phase: 38 (38a)

## Context

Windows CI showed `database is locked` in the concurrency tests: no single
long holder, but dozens of short commits per hook, each fsynced under
`synchronous = FULL`, queued past the 5 s busy timeout (diag log of run
48324155510: record activity 116 holds, median 94 ms; touch session 71 holds,
median 67 ms). CI now runs those tests serially (`d3aecd7`).

## Decision

`AgentStore::apply_hook_writes` applies a hook's whole outcome in one write
transaction: session touch or save, events, expiry of idle sessions, forgetting
deliveries by prefix, file changes, deliveries, activity and its pruning.
The hook first reads the session and plans its writes (refresh, Git and
parsing stay outside the transaction); inside, the store recomputes the
merged session and, if another process changed it first, writes nothing and
the hook plans again (up to four times). Other callers keep the individual
store methods. `synchronous` and the busy handler are unchanged.

## Measurements

Real SQLite commits per hook, small generated workspace (counted with a
temporary commit hook; not committed): SessionStart 7 → 2; PreToolUse Edit
with a memory 5 → 1; PostToolUse Edit 16 → 8 (12 → 8 when nothing is
delivered; six of the eight are the index refresh, see 38c); PostToolUse
Read/Bash 4 → 1; Stop 5 → 1; SessionEnd 5 → 1. Concurrency tests: 10 runs
without failure. Latency (`scale-benchmark.py`, 10,000 and 100,000
files, one session, idle machine, each binary run twice in both orders,
30 samples per metric, before = `0b161a1`, after = `f1b983a`): after-edit p50
at 100,000 files 566.5 / 555.5 ms before, 565.1 / 549.7 ms after (10,000:
93.3 / 89.8 against 91.3 / 90.6); pre-edit 12.7–13.9 ms in all four runs;
search and compile p50 within ±10 ms. **No change**: with one session there
is no contention, and one fsync fewer per hook is lost in the run-to-run
spread. Windows CI: the run on `06166e3` (before) failed with `database is
locked` even with the serial concurrency step; the run on this change passed
on Windows in five of five attempts (one run, four reruns). Lock waits under
real contention are not measured.

## Consequences

- At SessionStart the recovery brief is built before the session is written;
  if building it fails the start is not recorded (it was before).
- A hook can fail with "the agent session kept changing" after four plans.
- `note_client_processes` at SessionStart is still a separate write.
- A flaky test (`sessions_are_found_by_client_process`, two timestamps in the
  same millisecond) was fixed in the same commit.
