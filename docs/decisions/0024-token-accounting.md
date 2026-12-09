# ADR 0024: Honest token accounting and delivery fixes

> **Correction (2026-12-09, [ADR 0043](0043-centred-snippets-and-shown-lines.md)):** the snippet metric here
> counted a symbol's whole line range, not the lines shown. Its rates are
> upper bounds and its differences have not been re-measured.

- Status: accepted
- Date: 2026-12-03

## Context

The [token efficiency audit](../performance/token-efficiency-2026-12-03.md)
found that context packets exceeded their budgets in real tokens (59 of 60
at 2,000 tokens, by 23% on average), because only item text was estimated,
not the Markdown around it. Two compiles of the same task differed on their
third line (the packet id), defeating prompt caches. Hook deliveries had
defects: a changed-symbols header with no size limit could push every
dependent out while recording them as given; a moved line re-sent a whole
dependents list; memories given before a compaction were never given again;
inferred call edges looked resolved.

## Decision

1. **Estimate what is read.** Each candidate's cost is the estimate of its
   rendered Markdown (`render_item`, rank and score at their widest). The
   packet's own lines are reserved, and after selection the whole rendered
   packet is measured: while it exceeds the budget, the lowest-ranked item
   that is not mandatory becomes a `budget` exclusion. `estimated_tokens` is
   the estimate of the rendered text.
2. **3.5 characters per token**, `ceil(chars / 3.5)`. On the public
   TypeScript tasks `o200k_base` counted 1.117 tokens per `chars / 4` of
   rendered packets (code alone is close to 4 characters per token; paths,
   separators and Markdown are denser). The eval baseline uses the same
   estimator. Claude's tokenizer is not public and counts more; no
   per-model ratio yet.
3. **Cache-stable packets.** The packet id and token count move to a footer
   line; nothing above it varies between compiles of the same task on the
   same index. The "Not included" section names at most three items cut for
   budget and counts the rest (duplicates are no longer listed).
4. **Compact reasons.** Reasons sharing a label are merged
   (`symbol search: a, b`).
5. **Hook deliveries.**
   - The after-edit header names at most 8 changed symbols, existing ones
     before new ones (callers are traced for the first 8 in that order).
   - Dependents are recorded as given only when at least one was shown.
   - The dependents fingerprint excludes line numbers.
   - On `SessionStart` with source `compact`, the session's memory delivery
     records are forgotten (`AgentStore::forget_delivered`), so memories
     are given again; other items are not repeated.
   - Inferred call edges are marked `(inferred)` (`Dependent::inferred`).

Not done: including a parent symbol instead of its included member (the
audit's item 7). Snippets are capped at 60 lines, so a large type's snippet
can end before the member that matched; measured at 0.25 items per packet.

## Consequences

- At 2,000 tokens, packets average 1,929 real tokens (was 2,440); 14 of 60
  still exceed the budget by up to 11%, since a single ratio is right on
  average but not per packet. At 8,000, none exceed it.
- Retrieval at equal real size is about level: recall@10 at 2,000 rose on
  the held-out set (0.599 → 0.615) and fell on the tuning set (0.665 →
  0.643); 8,000 is unchanged ([report](../performance/token-efficiency-2026-12-03.md#phase-22-results)).
- `token_estimation` reads `approx: ceil(utf8_chars / 3.5) of the rendered
  Markdown`; stored packets keep the method they were compiled with.

## Re-measured (2026-12-04, parent commit, [ADR 0033](0033-honest-evaluation.md), [report](../performance/honest-eval-2026-12-04.md))

Recall@10, MRR and P@5: no change at either budget (360 tasks pooled).
Snippets covering the changed lines: worse at 2,000 tokens (−0.031; 12
tasks down, 1 up), as packets now hold less full code; won back by ADRs 0026
and 0027.
