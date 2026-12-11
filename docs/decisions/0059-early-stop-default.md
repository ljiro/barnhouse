# ADR 0059: Early stop is on by default

- Status: implemented (default); `early_stop = false` restores full packets
- Date: 2026-12-11
- Phase: 38

## Decision

`[context] early_stop` defaults to **true**. The user approved the change
after the frozen-set run recorded in [ADR 0044](0044-early-stop.md). The rule
is unchanged: the first 5 items and all mandatory items stay; the list ends
before the first later item scoring below 70% of the top non-mandatory score.

- An absent key now means on. An explicit `early_stop = false` turns it off
  (tested: the packet has no early-stop exclusions and the config file is
  byte-for-byte as written).
- Config files are not rewritten (the schema default changes; no migration,
  no new key, no schema version bump).
- Packets change on upgrade for workspaces that never set the key: they end
  earlier when the tail scores far below the head.

## Evidence

From the [Phase 35c report](../performance/phase35c-early-stop-2026-12-09.md),
frozen sets (178 tasks, run once):

| Budget | recall@10 | precision@5 | shown_coverage | tokens |
|---|---|---|---|---|
| 2,000 | 0.751 -> 0.751 | 0.166 -> 0.166 | 0.206 -> 0.206 | 1947 -> 1918 (-1.5%) |
| 8,000 | 0.753 -> 0.753 | 0.167 -> 0.167 | 0.248 -> 0.248 | 4038 -> 3819 (-5.4%) |

Pooled tuning+held-out (360 tasks): -1.9% and -5.5% tokens, same recall.

## What is not known

- Agent task success is not measured; offline metrics count retrieved files,
  not whether the agent finished its task. The saving is small (about 30 and
  220 tokens per packet).
- The safe range is narrow (0.8 loses `shown_coverage`, 0.9 loses recall) and
  other repositories may have a different score spread.
- No new measurement was made for this change; the evidence is Phase 35c's.

## Consequences

- Six existing tests that depend on small fixtures filling the whole packet
  now set `early_stop = false`; one test was renamed and checks the default
  and the explicit opt-out.
- The CHANGELOG records the change and the opt-out.
