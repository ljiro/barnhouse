# ADR 0025: Signature lines for code that does not fit

> **Correction (2026-12-09, [ADR 0043](0043-centred-snippets-and-shown-lines.md)):** the snippet metric here
> counted a symbol's whole line range, not the lines shown. Its rates are
> upper bounds and its differences have not been re-measured.

- Status: accepted
- Date: 2026-12-03

## Context

After honest accounting (ADR 0024), recall@10 at a 2,000-token budget was
0.615 on the held-out TypeScript tasks against 0.660 at 8,000, where the
budget hardly binds: the gap came from packing, not ranking. Relevant files
ranked high but too large to include were dropped entirely. A repository
map of signatures (Aider's design; Anthropic's "pointers first" guidance)
tells an agent where to look for a fraction of the tokens.

## Decision

1. Code candidates (symbols and files) cut for budget are kept as **one
   line** each: location and signature (`- repo:path:L1-L9 — function
   name(args)`), in a section "Also relevant (signature only; read the file
   for more)". Memories are not outlined.
2. **Adaptive reserve** (decided with the user): selection runs once with
   the whole budget; if anything is cut, it runs again holding back the
   cost of those lines, at most a fifth of the budget. Lines are then added
   by score into the held-back room plus whatever the full items left.
   With room to spare, nothing is outlined and nothing is held back.
3. Outlined items are packet items with `outline: true` (no snippet),
   ranked by score together with the full items, so `eval` counts them in
   rank order and `explain` lists them. Rendered packets still fit the
   budget (ADR 0024's final pass trims outlined and full items alike).

## Consequences

Measured on the public corpora at 2,000 tokens, Phase 22 → 23a (8,000
unchanged everywhere):

| Dataset | Recall@10 | MRR | Grep recall@10 |
|---|---|---|---|
| TypeScript held-out | 0.615 → 0.689 | 0.382 → 0.400 | 0.632 |
| TypeScript tuning | 0.643 → 0.707 | 0.366 → 0.398 | 0.633 |
| Python held-out | 0.692 → 0.767 | 0.426 → 0.436 | 0.696 |
| Python tuning | 0.699 → 0.779 | 0.546 → 0.557 | 0.619 |
| Go held-out | 0.850 → 0.892 | 0.641 → 0.659 | 0.803 |
| Go tuning | 0.869 → 0.903 | 0.534 → 0.563 | 0.833 |

- Real packet size is unchanged (TypeScript held-out, `o200k_base`: mean
  1,934 tokens at 2,000).
- Recall counts a file named by a signature line as retrieved; the agent
  gets its location and signature, not its body. Agent task success is not
  measured.
- At 8,000 the candidate limits (40 symbols, 30 files) bind before the
  budget, so nothing is outlined and recall there can now be lower than at
  2,000 (TypeScript held-out 0.660). Scaling those limits with the budget
  is a separate change.

## Re-measured (2026-12-04, parent commit, [ADR 0033](0033-honest-evaluation.md), [report](../performance/honest-eval-2026-12-04.md))

At 2,000 tokens: recall@10 +0.059 [+0.036, +0.084] (36 tasks up, 3 down),
MRR +0.014, P@5 +0.009, all p < 0.05; snippets covering changed lines
−0.031 (the reserve leaves less room for full code). At 8,000: no change.
The claim holds, smaller than the pinned-commit numbers above.
