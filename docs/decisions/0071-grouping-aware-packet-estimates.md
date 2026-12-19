# ADR 0071: Packet item estimates that know the grouping (`[context] grouped_estimate`)

- Status: not adopted (2026-12-19). The decision rule was written 2026-12-18, before any measurement; the result is below.
- Date: 2026-12-18
- Phase: 41 (task 41h)

## Context

40g made packet Markdown leaner (signature lines under their file heading, the repository prefix written once, one freshness note, a short title).
Real packets shrank by only 6–12 tokens (0.3–0.6%) and retrieval was identical. Selection costs each candidate with a standalone
`render_item`, which knows neither the grouping nor the prefix, so the space the new layout frees never lets another item in; only `fit_rendered`
sees the real text.

## Decision rule (written before measuring)

**Arms.** One binary, `[context] grouped_estimate` off (arm A) versus on (arm B), through `scripts/eval-at-parent.py --config-append`. Datasets:
`public-{ts,py,go}.json` and `public-{ts,py,go}-holdout.json` (tuning plus held-out, pooled for power). The frozen sets are not run by this task.
Budgets: 2,000 and 8,000 tokens, each judged separately. Judged with `scripts/compare-evals.py` (paired bootstrap interval and sign-flip
permutation test, system `barnhouse`); the six datasets' cases are pooled into one file per arm and budget (same task ids, same order).

**Key metrics:** `recall_at_10` and `reciprocal_rank`. **Guard metrics:** `precision_at_5`, `snippet_hit`, `shown_coverage`.
`estimated_tokens` is reported, not judged as good or bad.

**Recommend making it the default only if all of these hold:**

1. At least one of the four key tests (two metrics × two budgets) is "better" in `compare-evals.py` (p < 0.05 and an interval that excludes 0),
   **and** that test has p < 0.0125 (Bonferroni over the four), or two or more key tests are "better".
2. No key or guard metric is "worse" (p < 0.05 and an interval that excludes 0) at either budget.
3. No real packet exceeds its budget under `scripts/packet-tokens.py`'s real tokens by more than arm A does (the flag must not raise the share of
   over-budget packets), and the mean real tokens do not grow by more than 5% at either budget.

**Otherwise** (no significant gain, a gain that fails condition 1's strength, or any "worse"): no gain is claimed. The flag stays **off**, this ADR
records the result as "not adopted", and under ADR 0063 (an unconfirmed opt-in feature gets removed) the code is a candidate for removal; the
orchestrator decides whether to merge it. A gain on pooled tuning and held-out data is not a gain until the orchestrator's single run of the frozen
sets confirms it (29a: +0.079 pooled became +0.042, not significant).

**Also reported, not judged:**

- Real tokens per packet (`packet-tokens.py`), both arms.
- How many packets fall in the single-repository case (the `repo:` prefix is dropped when every item is from one repository). The eval workspaces
  register three repositories, so the single-repository case applies to a packet only when all its items happen to come from one of them.
- The slack between the selection's estimate and the real rendered tokens, per arm.
- Above-footer byte stability: the same task compiled twice, same index and arm, is identical above the footer.

## Result (2026-12-18, pooled tuning + held-out, 360 paired tasks)

Outputs: `docs/performance/phase41h-pooled-compare-{2000,8000}-2026-12-18.txt`.

- 2,000 tokens: recall@10 −0.003 (interval −0.008 to +0.000), reciprocal rank +0.000, snippet_hit −0.006, shown_coverage −0.006. All "no change".
  Estimated tokens −12.
- 8,000 tokens: identical (the candidate caps of 40 symbols and 30 files bind before the budget). Estimated tokens −3.
- Real tokens (`packet-tokens.py`): packets over budget at 2,000, flag off then on: ts 5 → 2, py 1 → 0, go 1 → 2 of 60.
- The frozen sets were not run: a no-gain result does not need them.

Condition 1 of the rule fails (no key test is "better"), so no gain is claimed. The flag is **not adopted**. Under ADR 0063 the code is not merged:
branch `phase-41h` (`1b609ca`) was deleted after the ADR and compare outputs were kept on `main`. This measures offline retrieval and packet size only,
not agent task success.
