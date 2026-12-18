# Phase 41e-C2 timed: `search` without the untracked scan (ADR 0069)

Date 2026-12-18. **Decision rule written before any measurement (this section was committed first).**

## Decision rule

Per repository (Django `56b3b1bf`, Terraform `ff79b3b4`) and per condition, with two runs per arm in the order before, after, after, before:

- `Δ = mean(before) − mean(after)` of the `search` p50 (median of 30 per-word wall times, as `scripts/scale-benchmark.py` `queries()` computes it).
- Spread of an arm = `|run1 − run2|`.
- **A repository passes** if `Δ / mean(before) ≥ 20%` **and** `Δ >` both arms' spread.
- Conditions: (S) stale-stat fresh copy, as the harness leaves it; (R) after one plain `git status` in the copy (untracked-scan part alone).
- **Keep C2** if Django and Terraform both pass, in both conditions, **and** the synthetic 10,000-file `search` p50 does not regress (`after − before ≤ max(both spreads, 2% of before)`).
- Otherwise the report says **"no gain"** for what failed, with the numbers; the user decides whether to revert. Nothing is reverted here.
- A pass in one condition only is reported as that, not rounded up to "keep".
- Side note only, no rule: peak RSS of one `search` per binary (AFTER also contains ADR 0070, the compact path set).
