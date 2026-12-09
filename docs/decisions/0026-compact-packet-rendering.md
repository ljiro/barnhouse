# ADR 0026: Compact packet rendering

> **Correction (2026-12-09, [ADR 0043](0043-centred-snippets-and-shown-lines.md)):** the snippet metric here
> counted a symbol's whole line range, not the lines shown. Its rates are
> upper bounds and its differences have not been re-measured.

- Status: accepted
- Date: 2026-12-03

## Context

Only about 41% of a packet's tokens were code or memory text (token
efficiency audit). Each code item had its own heading with rank, location,
summary, a score/evidence tag line and a "why" line; one-line snippets
(over half the items at 2,000 tokens) sat in a fence under about 50 tokens
of header, often repeating their own summary; files with several items
repeated their path and their shared reasons.

## Decision

1. **Grouped by file.** Code appears under one `### repo:path` heading per
   file, files in the order of their best item; each item is one row
   `- L<a>-<b> <kind> <Name>` followed by its code.
2. **One-line snippets inline** (`` `code` ``); a snippet containing a
   backtick is fenced instead. With a fence, the row gives the kind and
   name only: the signature is the fence's first line.
3. **Reasons the agent can act on.** Rows and headings show relational
   reasons (imports, imported by, cites, seed, scope, content matches,
   test file). Reasons that only explain a score (matched search terms,
   ranking multipliers) and the score and evidence tags are left out of the
   Markdown; they remain in the JSON packet and in `explain`. Marks that
   change how far to trust an item stay: `inferred`, a freshness other than
   fresh, `mandatory`.
4. **Shared reasons on the heading.** Reasons common to every item of a
   file are given once on its heading.

## Consequences

- TypeScript held-out (`o200k_base`): at 8,000 tokens, where the candidate
  limits bind and the items are the same, packets are 30% smaller (5,214 →
  3,630 real tokens). At 2,000 the room goes to more items (1,934 → 1,845).
- Recall@10 unchanged on all six datasets at both budgets. MRR at 2,000 fell
  on TypeScript tuning (0.398 → 0.383) and Go tuning (0.563 → 0.539): items
  that now fit in full include some ranked above the first relevant file.
- Agents and humans lose per-item scores in the Markdown; `--json` and
  `explain` keep them.

## Re-measured (2026-12-04, parent commit, [ADR 0033](0033-honest-evaluation.md), [report](../performance/honest-eval-2026-12-04.md))

Ranking metrics: no change at either budget, so the MRR dips reported above
were noise. Snippets covering changed lines at 2,000: +0.042 (15 tasks up,
0 down); estimated tokens at 8,000: −1,254 per packet.
