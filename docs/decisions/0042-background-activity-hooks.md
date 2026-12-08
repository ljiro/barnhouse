# ADR 0042: Record reads, searches and commands in the background

- Status: accepted (not verified in a live session)
- Date: 2026-12-08
- Phase: 34b

## Context

Claude Code waited for a Barnhouse process after every Read, Grep, Glob and
Bash call, only to add a line to the activity timeline. These hooks never
print, and nothing depends on their order relative to edits.

## Decisions

1. **Two `PostToolUse` groups.** File tools stay awaited (they return
   context). `Read|Grep|Glob|Bash` have `async: true`.
2. **Seeing a session is one transaction** (`AgentStore::touch_session`).
   Before, the session was read and then overwritten: a read hook finishing
   after `SessionEnd` could reopen the session, and two first events of a new
   session could lose one to a uniqueness conflict (both reproduced by
   tests). Only session start and end write the status; an expired session is
   still revived.
3. **No `if` rules.** One handler holds one rule, with no negation, so
   skipping unindexed files means an allowlist handler per extension and
   tool, and skipped files would lose attribution, timeline entries, refresh
   and cited memories.
4. **No `PostToolBatch`.** It has no matcher, so it would start a process
   after every batch, read-only ones included; moving edits there delays
   their refresh. Parallel-edit lock waits have not been measured as a
   problem.

## Results

The same number of hook processes runs; the agent no longer waits for those
of reads, searches and commands. Hook wall time, release build, 200-file
indexed workspace, 30 runs each, load average ~12 (macOS):

| Tool | p50 | p95 |
|---|---|---|
| Read | 5.6 ms | 5.8 ms |
| Grep | 5.6 ms | 5.8 ms |
| Bash | 4.9 ms | 5.1 ms |

So the benefit is about 5 ms per call here (for parallel calls, once), before
whatever Claude Code itself spends starting and awaiting a hook, which was
not measured. A large database or write-lock contention would make the wait
avoided longer; neither was measured.

## Consequences

- Claude Code does not enforce `timeout` on an async hook (the database busy
  timeout still bounds lock waits) and kills those still running at the end
  of a `claude -p` run, so its last timeline entries can be missing.
- A late hook is attributed to the task focused when it runs, and timeline
  entries can be slightly out of order.
- Claude Code versions: the reference and changelog (read 2026-12-08) do not
  say which version introduced `async`, or what a version without it does
  with the field; both are **unverified**. The changelog lists a fix in
  2.1.119 for async `PostToolUse` hooks that print nothing writing empty
  transcript entries, so older versions may do that.
- Existing settings keep working; `doctor` reports them out of date until
  `barnhouse setup claude-code` is run again.
