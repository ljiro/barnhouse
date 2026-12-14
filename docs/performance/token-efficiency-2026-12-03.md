# Token efficiency audit (2026-12-03)

Four read-only investigations into how many tokens Barnhouse costs an agent
and how much useful information each token carries: context packets, the
MCP surface, hook injections, and published techniques. Token counts are
`o200k_base`/`cl100k_base` where stated (they agreed within 0.5%), otherwise
about 4 characters per token. Claude's tokenizer is not public; Claude 5
models produce roughly 30% more tokens for the same text than these
encoders, so real Claude counts are likely higher.

## Context packets

Measured on the 60 held-out TypeScript tasks (hono, zod, ky at the
benchmark commits) at 2,000 and 8,000 tokens.

| Finding | Measured |
|---|---|
| Packets exceed the budget | estimate 1,986 → real 2,440 (+23%) at 2,000; 4,899 → 5,495 (+12%) at 8,000 |
| Why | `chars/4` is accurate for code (real/estimate 1.025); rendered headers, locations, tags, fences and the "Not included" section (7.6% of a 2,000 packet) are not counted |
| Share of tokens that is code or memory text | 41% at both budgets |
| One-line snippets | 10.8 of 19.8 items per 2,000 packet, ~11 tokens of code under ~50 tokens of header; 5.6 repeat their own summary |
| Recall@10 at 2,000 vs 8,000 | 0.603 vs 0.660; the 8,000 budget hardly binds, so the drop is packing, not ranking. 0.6 of 1.7 relevant files per task are cut for budget |
| Skeleton of the top 10 files (path, line, signature) | 397 real tokens on average (max 992) |
| Greedy fill | 4.2 excluded items per 2,000 packet outrank the lowest included one |
| 8,000 budget use | 61%; candidate and snippet caps bind first |
| Cache stability | two compiles of the same task differ only in the packet id, on line 3 |
| Parent excluded as covered by its child | 0.25–0.28 per packet |

A file-grouped rendering of the same items (one heading per file,
one-liners inline, no per-item score tags) simulated at 1,316 instead of
2,440 tokens (−46%; about −35% keeping short reasons).

## MCP surface

Measured in a live `mcp serve` session (protocol 2025-11-25).

| Finding | Measured |
|---|---|
| `tools/list` visible to the model | ~3.7k tokens per session; schemas are 73% (nullable unions, empty defaults, `format`, a `minimum: 0` contradicting the documented 1–200) |
| Results | text content is the same JSON as `structuredContent`, so the wire carries it twice (~2.1× the text) |
| Search, 8 hits | 4,266 chars; per-item backend version and snapshot provenance are 43%; a one-line-per-hit form is 612 chars |
| Trace, 4 steps | 3,151 chars; one line per step is 185 chars; a 368-char capability note repeats on every page |
| Memory search, 2 results | 2,317 chars; title and content are 11% of it |
| Defaults | a 20-hit search is ~2.6k tokens; a 50-step trace ~8.5k |

## Hook injections

Measured by driving hooks on a 310-file Python/TypeScript workspace with 7
approved memories.

| Injection | Cap (chars) | Measured |
|---|---|---|
| SessionStart brief | 9,000 | 897 at startup; 1,153 after compact and after resume |
| Memories before an edit | 2,500 | 2,215 (4 of 5 memories) |
| Dependents after an edit | 3,000 | 1,601–2,212; 4,370 with the bug below |
| A session editing 5 source files | none | 12.9k chars (~3.2k tokens) |

Defects:

- The changed-symbols header is not counted against the dependents cap: an
  edit adding 150 functions gave a 4,320-char header, no dependents, and
  `dependents:<file>` was still recorded as given, so they never arrived.
- The dependents fingerprint includes line numbers: one inserted import line
  re-sent a whole 2,159-char list.
- Delivery records survive compaction: after `compact`, memories citing an
  edited file are never given again.
- Inferred call edges are shown the same as resolved ones.

Grouping dependents by directory measured 65% smaller with no facts lost.
Importer lists are given even when only a private function was added.

## Published techniques

- Context rot: accuracy falls with input length and with similar but wrong
  content (Chroma, Jul 2025); a budget is a ceiling, not a target.
- Pointers first, content on demand (Anthropic, *Effective context
  engineering*, Sep 2025); signature maps (Aider repo map); compress at
  function and block boundaries, not tokens (LongCodeZip, Oct 2025).
- Tools: concise/detailed response modes, pagination with steering hints,
  fewer overlapping tools; selection degrades past 30–50 tools; Claude Code
  defers MCP tools and loads them through tool search, with
  `_meta["anthropic/alwaysLoad"]` for core ones and server instructions as
  the first thing seen (Anthropic, Sep and Nov 2025; Claude Code docs).
- Claude Code limits: tool results warn at 10k tokens; hook
  `additionalContext` over 10,000 characters is moved to a file with a
  2,000-character preview.
- Prompt caching matches exact prefixes (tools → system → messages);
  volatile fields early in output defeat it.
- Masking old observations halves cost at equal solve rate (JetBrains, Aug
  2025): results should be re-fetchable by a stable id after compaction.

The resulting work is Phases 22–25 in [ROADMAP_HISTORY.md](../architecture/ROADMAP_HISTORY.md).

## Phase 22 results

Before: commit `d906282`. After: the Phase 22 changes (ADR 0024) on top of
it, uncommitted when measured (both result files therefore name
`d906282`). TypeScript corpus, same machine, same index.

Real tokens of rendered packets, 60 held-out tasks
(`scripts/packet-tokens.py`, `o200k_base`):

| Budget | Build | Real mean | Real max | Estimate mean | Over budget |
|---|---|---|---|---|---|
| 2,000 | before | 2,440 | 2,750 | 1,986 | 59 / 60 |
| 2,000 | after | 1,929 | 2,215 | 1,971 | 14 / 60 |
| 8,000 | before | 5,495 | 8,701 | 4,899 | 4 / 60 |
| 8,000 | after | 5,215 | 7,856 | 5,338 | 0 / 60 |

Retrieval (`scripts/benchmark.sh ts`; grep baseline unchanged):

| Dataset / budget | Recall@10 before → after | MRR before → after | Grep recall@10 |
|---|---|---|---|
| held-out / 2,000 | 0.599 → 0.615 | 0.376 → 0.382 | 0.632 |
| tuning / 2,000 | 0.665 → 0.643 | 0.373 → 0.366 | 0.633 |
| held-out / 8,000 | 0.660 → 0.660 | 0.401 → 0.402 | 0.632 |
| tuning / 8,000 | 0.703 → 0.703 | 0.385 → 0.385 | 0.633 |

Packets now hold to their budget at about the same retrieval quality: the
earlier 2,000-token numbers were achieved with packets 23% over budget. The
recall gap to grep at 2,000 remains; Phase 23 (signature skeleton) targets
it. Raw results: `results/2026-12-03-phase22-*.json`.

## Phase 23a results

Signature lines for code cut for budget (ADR 0025). Recall@10 / MRR at
2,000 tokens, Phase 22 → 23a; 8,000 unchanged on every dataset:

| Dataset | Recall@10 | MRR | Grep recall@10 |
|---|---|---|---|
| TypeScript held-out | 0.615 → 0.689 | 0.382 → 0.400 | 0.632 |
| TypeScript tuning | 0.643 → 0.707 | 0.366 → 0.398 | 0.633 |
| Python held-out | 0.692 → 0.767 | 0.426 → 0.436 | 0.696 |
| Python tuning | 0.699 → 0.779 | 0.546 → 0.557 | 0.619 |
| Go held-out | 0.850 → 0.892 | 0.641 → 0.659 | 0.803 |
| Go tuning | 0.869 → 0.903 | 0.534 → 0.563 | 0.833 |

Real size (TypeScript held-out, `o200k_base`): mean 1,934 tokens at 2,000
(1,929 before), 5,214 at 8,000; 17 of 60 packets over 2,000 by up to 10%.
A file named only by a signature line counts as retrieved. Raw results:
`results/2026-12-03-phase23a-*.json`.

## Phase 23b results

File-grouped rendering (ADR 0026). Real tokens, TypeScript held-out
(`o200k_base`), 23a → 23b:

| Budget | Real mean | Real max | Over budget |
|---|---|---|---|
| 2,000 | 1,934 → 1,845 | 2,210 → 2,103 | 17 → 8 of 60 |
| 8,000 | 5,214 → 3,630 (−30%, same items) | 7,849 → 7,344 | 0 → 0 |

Recall@10 is unchanged on all six datasets at both budgets. MRR at 2,000:
TypeScript held-out 0.400 → 0.401, tuning 0.398 → 0.383; Python 0.436 →
0.436 and 0.557 → 0.559; Go 0.659 → 0.658 and 0.563 → 0.539. At 8,000
every MRR is unchanged. Raw results: `results/2026-12-03-phase23b.json`.

## Phase 23c results

Shortened long symbols (ADR 0027). TypeScript held-out at 2,000 tokens: 22
of 1,868 included items shortened (17 of 60 tasks), none at 8,000; real
mean 1,845 tokens (unchanged). All recall@10 and P@5 values unchanged;
MRR unchanged except Python tuning 0.559 → 0.568 and Go tuning 0.539 →
0.538. Raw results: `results/2026-12-03-phase23c.json`.

## Phase 23d results

Dependents grouped by directory and capped per session (ADR 0028),
`scripts/edit-context-benchmark.py`:

| Corpus | Median after-edit text | Largest | Co-change recall |
|---|---|---|---|
| TypeScript | 427 → 258 chars | 3,000 (capped) → 771 | 0.152 → 0.152 |
| Python | 587 → 312 chars | 2,885 → 1,501 | 0.37 → 0.37 |

Raw results: `results/2026-12-03-phase23d-*-edit-context.json`.

## Phase 25c results (2026-12-04)

Not a token change: deduplication let a weak symbol demote its strong file
(ADR 0032). With the fix, MRR rose on all 12 dataset/budget pairs (e.g.
TypeScript held-out 0.401 → 0.559 at 2,000 and 0.581 at 8,000; Go tuning
0.538 → 0.757) and recall@10 rose or held (TypeScript held-out 0.689 →
0.733 at 2,000, 0.660 → 0.750 at 8,000). Doubling the candidate limits
changed nothing and was dropped.

## Phase 25d (not adopted)

Raising proximity and relevance for files linked to two or more of the five
strongest hits moved results by at most ±0.01 (TypeScript held-out recall@10
0.733 → 0.738 at 2,000; Python held-out P@5 0.177 → 0.167 at 8,000; Go
held-out recall@10 0.908 → 0.900), so it was reverted.
