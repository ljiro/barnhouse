# ADR 0053: One write transaction per hook

- Status: implemented; latency and the Windows lock failures not yet measured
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
without failure. Wall-clock latency, lock waits under contention and the
Windows failures are not measured.

## Consequences

- At SessionStart the recovery brief is built before the session is written;
  if building it fails the start is not recorded (it was before).
- A hook can fail with "the agent session kept changing" after four plans.
- `note_client_processes` at SessionStart is still a separate write.
- A flaky test (`sessions_are_found_by_client_process`, two timestamps in the
  same millisecond) was fixed in the same commit.
