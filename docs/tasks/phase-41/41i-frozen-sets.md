# 41i — Phase 40 frozen-set retrieval check

**Dropped 2026-12-14: superseded by [41l](41l-release-comparison.md)**, which runs the frozen sets for v0.1.0 against `main`. That covers Phase 40 and everything since the release. The text below is kept for the record.

Agent: **Sonnet**, run by or for the orchestrator. Size S. **Measurement only.** Read [README](README.md) first.

## Why

The rule is that the frozen sets run **once per phase on the final build**. Phase 40 did not run them. Several Phase 40 changes touched
packets, and the pooled sets showed no change:
- the 40g rendering
- the 40l full-text rewrite (byte-identical packets on the pooled sets)
- the decision-4 removals (byte-identical defaults)
- the decision-7 task-reference resolution

This run closes the phase with the frozen sets.

## Steps

1. Binaries: `c8fea25` (before Phase 40) and the current `main` (after Phase 40 and any adopted 41 work). Use release builds and compare their `shasum`.
2. `scripts/eval-at-parent.py --barnhouse BEFORE AFTER --clones <clones> --dataset fixtures/eval/public-{ts,py,go}-frozen.json --budget 2000 8000`,
   one dataset at a time. Then `scripts/compare-evals.py`. Blobless clones fail transiently, so rerun with `--resume`.
3. Decision rule: any metric that is significantly worse (p < 0.05, interval excludes 0) is a regression. Report it, and do not fix it in this task.

## Report

The verbatim `compare-evals.py` output per language and budget. Commit the raw JSON to `docs/performance/results/` ("Add Phase 40 frozen-set results").
