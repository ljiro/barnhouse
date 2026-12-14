# 41h — Packet item estimates that know the grouping (opt-in)

Agent: **Sonnet**. Size M. No migration. Read [README](README.md) first.

## Why (measured 2026-12-14, 40g)

40g made packet Markdown leaner:
- signature lines sit under their file heading
- the repository prefix is written once
- a single freshness note
- a short title

Real packets shrank by only 6–12 tokens (0.3–0.6%), and retrieval was identical. The reason is that selection costs each item with a
standalone `render_item`, which does not know about grouping or the prefix (see `crates/barnhouse-application/src/context*` and
`crates/barnhouse-context/src/render.rs`). Only `fit_rendered` sees the real text, so the space freed never lets another item in.

## Task

- Make the per-item estimate account for what the grouped rendering actually costs:
  - no `repo:` prefix in a one-repository packet
  - a file heading paid once per file
  - signature lines under an existing heading
- Keep it **conservative**: the packet must still fit its budget, and `fit_rendered` remains the final check.
- Ship behind `[context] grouped_estimate` (default **off**), because selection changes. Regenerate the schema
  (`BARNHOUSE_UPDATE_SCHEMAS=1 cargo test -p barnhouse-config`) and the configuration reference.

## Measure (decision rule first)

1. Pooled tuning plus held-out sets (`public-{ts,py,go}{,-holdout}.json`) at 2,000 and 8,000 tokens, flag off versus on, using one binary with
   `--config-append`. Judge with `compare-evals.py`.
2. Real tokens per packet with `scripts/packet-tokens.py`.
3. Recommend making it the default only if recall@10 or MRR improves (p < 0.05, interval excludes 0) with no metric worse. The orchestrator then
   runs the frozen sets once.
4. Note that the eval workspaces register three repositories, so "one repository" rarely applies there. Say what that means for the result.

## Check

Gate (README). Above-footer byte stability: packets compiled twice must be identical.
