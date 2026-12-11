# ADR 0056: Agent-access prior (opt-in, no evidence of benefit)

- Status: implemented, opt-in (`[context.ranking] agent_access`, default 0); **benefit not shown** (not measurable offline; no real activity logs were available to replay)
- Date: 2026-12-11
- Phase: 37 (37d)

## Context

Files that agents opened on their own, recently and across sessions, may be
good candidates. The evaluation tasks have no usage history, so this cannot
be judged offline (ADR 0033). Counting what Barnhouse itself showed would
only reward its own output (a loop).

## Decision

A seventh ranking feature, `agent_access` (weight default 0, 0–1), reading
only rows Barnhouse already keeps (`activity`, `context_deliveries`,
`context_packets`); no migration, nothing stored.

- Per candidate file, the sum over **distinct other sessions** of
  `0.5^(age / 14 days)`, where the session's *first* `file_read`/`file_edit`
  of the file counts and age is measured from the time of the compile; then
  `ln(1+s)/ln(1+max)` over the kept candidates of the repository (as ADR 0051).
- **Loop guard:** a (session, file) pair counts nothing if that session was
  shown the file at or before its first read or edit: a `file:<repo>:<path>`
  delivery row, or a stored packet linked to the session (an MCP call with the
  packet's id, or `session_ref` equal to the session's external id) naming the
  file as an item and created at or before it.
- The caller's own sessions (`session_ref`) are left out. MCP clients must pass
  `session_ref` for this; otherwise the current session's earlier reads count.
- Matching files get the reason "opened by agents in earlier sessions (depends
  on the current time)". The feature depends on the clock: the same task can
  rank differently tomorrow. With weight 0 packets are byte-identical.
- Query: one grouped scan of the workspace's `activity` rows
  (`idx_activity_workspace`; plan checked in a test), plus point lookups on
  the `context_deliveries` primary key and one packet read per linked packet.
  70 candidates over 50,000 activity rows took 11 ms in a debug build (a
  one-off check, not a benchmark). No new index.

Known limits: a delivery row keeps only its latest time, so a file delivered
again after the read looks "not shown first" if the first delivery is lost;
packets are only linked to sessions through MCP calls or `session_ref`;
history is bounded by `[activity] retention_days` (14) and `max_entries`
(50,000). If agents mostly open what Barnhouse showed them, the guard leaves
little signal.

## Measurements

Rule written first (`docs/performance/agent-access-2026-12-11.md`).

- **Frozen sets (178 tasks), `agent_access` 0.2 against 0, run once**, budgets
  2,000 and 8,000: every task identical (recall@10, MRR, precision@5, snippet
  hit, tokens: 0 up, 0 down, p = 1.000), as expected because the evaluation
  workspaces hold no activity. This shows the feature does no harm without
  activity. It is **not evidence of benefit**.
- **Replay** (`scripts/access-prior-replay.py`): no Barnhouse workspace with
  activity logs exists on the machine where this was built, so it was **not
  run on real data**. It was checked for mechanics on synthetic rows only
  (meaningless numbers). Its rule: at least 30 informative packets from at
  least 5 sessions, otherwise "too little activity".
- Tokens: unchanged in the frozen run; the replay reorders a packet's own
  items so it cannot change tokens by construction. Effects on which items are
  selected under a live budget are not measured.

## Consequences

- Opt-in, documented, tested (loop guard, decay, isolation, current session,
  weight 0 byte-identical, query plan). No default changes.
- **No signal was found, so the session primer (37f) should not start.** Its
  tokens are certain and its benefit is not. Revisit only after a replay over
  real activity (or a live A/B) shows "better" with "worse" on neither metric.
- Agent task success is not measured.

## Not done

A replay on real logs; a live A/B; keeping aggregates beyond retention; MCP
passing the caller's session automatically.
