# ADR 0051: Change-frequency prior (opt-in, not confirmed)

- Status: implemented, opt-in (`[context.ranking] change_frequency`, default 0); **not confirmed on the frozen sets**
- Date: 2026-12-10
- Phase: 37 (37a)

## Context

ADR 0036 listed a change-frequency prior as not done. History of every
repository is already stored (`history_commits`, `history_commit_files`).

## Decision

A sixth ranking feature, `change_frequency` (weight default 0, 0–1 like the
others): for each candidate path, the sum over commits that touched it of a
90-day half-life decay (age counted from the repository's newest commit, so
a run at a parent commit is reproducible), commits touching more than 50
files ignored, then `ln(1+s) / ln(1+max)` over the kept candidates of the
repository. It only reorders candidates that already matched the task. With
weight 0 packets are byte-identical to before. The history is read when
`similar_commits` **or** the weight is above 0. Matching files get the reason
"changed often in recent history".

## Measurements

Method of ADR 0033; same binary and config except the weight;
`similar_commits = false`. Rule written first: adopt a weight for the frozen
run only if recall@10 or MRR is better at both budgets and neither is worse.

- **Tuning + held-out (360 tasks).** W = 0.1: recall@10 +0.035 (2,000) and
  +0.039 (8,000), both p < 0.001; MRR −0.019 and −0.020, no change. W = 0.2:
  MRR −0.074 at both budgets (worse): rejected.
- **Frozen (178 tasks), W = 0.1 against 0, run once** (rule written first:
  confirmed only if recall@10 is better at both budgets and MRR is not worse):

| | 2,000 | 8,000 |
|---|---|---|
| recall@10 | 0.751 → 0.781, +0.030, p = 0.026, better | 0.753 → 0.767, +0.014, p = 0.242, no change |
| MRR | 0.621 → 0.581, −0.040, p = 0.071, no change | 0.624 → 0.582, −0.042, p = 0.061, no change |
| tokens | +10 | **+356 (+9%)**, 174 of 178 packets larger |

**Not confirmed:** recall@10 is better at one budget of two, and MRR is lower
by about 0.04 at both (not significant, but p near 0.06 and the same sign as
on the tuning sets).

## Consequences

- It stays off; no default changes. It is a documented opt-in with a known
  cost: at 8,000 tokens packets grow ~9% and the first hits are ranked a
  little lower while more of the right files appear.
- The recall gain at 8,000 on the pooled sets may partly be the larger
  packet, not the ranking. Not separated.
- Latency: a compile on hono (clean) went from ~30 to ~60 ms with the prior
  on (one `history_commit_files` lookup per candidate path; the primary key
  starts with `commit_id`, so each lookup walks the repository's commits).
  Not measured on large histories. An index on `path` is the obvious fix if
  it matters.
- Agent task success is not measured; offline retrieval benchmarks do not
  measure it.

## Not done

Cause of the +356 tokens at 8,000; per-language weights; the agent-access
prior (37d), which reuses this plumbing.
