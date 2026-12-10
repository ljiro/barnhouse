# 37d — Agent-access prior with a loop guard (opt-in)

Starts after 37a is merged (reuses its feature plumbing). Read first:
[README](README.md), [37a](37a-change-frequency-prior.md), ADR 0042
(background activity hooks).

## Goal

Files agents read or edit on their own initiative, recently and across
sessions, rank a little higher among candidates that already matched the
task. Off by default. **It cannot be proven offline**: the evaluation tasks
have no usage history. Ship it opt-in with a replay on real activity logs,
reported as weak evidence.

## Where things are

- Activity: table `activity` (`migrations/0008_activity.sql`) — `kind IN
  ('file_read','file_edit',…)`, `target = 'repo:path'`, `session_id`,
  `occurred_at`. Recorded in `crates/barnhouse-application/src/agent.rs:835-898`.
  Retention: `[activity] retention_days` (default 14), `max_entries`
  (default 50,000) — `crates/barnhouse-config/src/model.rs:216-229`.
- What Barnhouse showed a session: `context_deliveries` (hooks) and packets
  (`context_packets.session_ref`, `packet_json`).
- Feature plumbing: as in 37a (`ScoreBreakdown`, `RankingWeights`,
  `select.rs` merges, evidence features at
  `crates/barnhouse-application/src/context.rs:837`).

## Design

- Feature `agent_access` (0–1), weight `ranking.agent_access = 0.0`.
- Signal per file: `Σ decay(age, 14 d half-life)` over distinct
  (session, file) pairs of `file_read`/`file_edit`, **excluding** pairs
  where the same session was shown that file before the read (a delivery
  or packet item for that path earlier in the session) — the loop guard.
  Count each session at most once per file. Normalise `log1p` / max per
  repository, as 37a.
- Ages relative to "now" at compile time — this makes the feature
  time-dependent; fine for live use, but say so in the breakdown.
- Query cost: one grouped query on `activity` for the candidate targets
  (index `idx_activity_workspace` exists; check the plan with `EXPLAIN QUERY
  PLAN`, add an index in a new migration only if a scan shows up at 50k rows).
- No new stored data. If later an aggregate table is wanted to survive
  retention, that is a separate decision (ask).
- Session ids of the current session are excluded (it would boost what the
  agent is already looking at).

## Tests

- Loop guard: a file shown then read in a session contributes 0; read first
  then shown contributes 1.
- Decay and normalisation; workspace isolation; weight 0 leaves packets
  byte-identical.
- Query plan test or a timing assertion-free check at 50k activity rows.

## Measurement (weak evidence, say so)

`scripts/access-prior-replay.py` (new, `python3 -I -B`): for a workspace
with real activity, take each packet compiled in a session; recompute its
candidate order with and without the prior **using only activity before the
packet**; score the files the agent then read or edited within N tool calls
after the packet (recall@10, MRR). Report counts of packets and sessions.
If the user's workspaces have too little activity, report that and stop.
Ask the orchestrator which workspace(s) to read — never read another
user's data.

Decision rule (write first): the feature stays opt-in regardless; report
the replay result for a later live A/B.

## Commits

1. "Add an opt-in agent-access prior with a guard against counting shown files"
2. "Add a replay of the agent-access prior over recorded activity"

## Not in scope

Changing defaults, storing aggregates, primer (37f).
