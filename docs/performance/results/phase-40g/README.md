# Phase 40g — leaner packets (results)

Pooled tuning + held-out (public-{ts,py,go} and -holdout, 300 tasks), each task
at its parent commit, budgets 2,000 and 8,000. `before` = main (da69938),
`after` = branch phase-40g (4db892f). Frozen sets not run.
`compare-*.txt`: `scripts/compare-evals.py pooled-before.N.json pooled-after.N.json`.
`tokens-*.txt`: `scripts/packet-tokens.py` (o200k_base) per dataset, before then after.
