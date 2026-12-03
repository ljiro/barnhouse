# ADR 0007: Deterministic context compiler

- Status: accepted
- Date: 2026-11-29

## Context

The Context Intelligence Engine is Barnhouse's flagship: given a task, return
a bounded, explainable, source-backed packet. It must work offline, without
model calls, and must not present a ranking formula as established science.

## Decision

**Pipeline** (`barnhouse-application::context`, pure parts in `barnhouse-context`):

1. Terms: lowercase words and identifier parts (camelCase, snake_case,
   dotted names) minus stopwords, at most 12; identifiers kept as written.
2. Candidates via knowledge backends (routed by capability): per-term symbol
   search (8 each) and file search (5 each); seeds are mandatory.
3. One-hop import expansion (outgoing and incoming) from the five strongest
   files; reasons propagate to symbols already found in reached files.
4. Approved memories in scope (workspace; compiled repositories; matching
   task or session), boosted when they cite a candidate file. Constraints,
   decisions and API contracts that match the task (≥ 25% of terms or a
   citation) and are not stale are **mandatory**.
5. Features (0–1): relevance (0.6 × best rank score + 0.4 × term coverage;
   exact identifier match = 1), dependency proximity (1 direct, 0.5 one hop),
   freshness (fresh 1, dirty 0.6, unknown 0.5, stale 0.3; memories by
   verification), memory relevance, source confidence (backend value or 0.5).
   Score = Σ weight × feature with weights from `[context.ranking]`
   (defaults 0.30/0.25/0.20/0.15/0.10 — hypotheses to be evaluated).
6. De-duplication: files covered by an included symbol; overlapping symbols
   (either contains the other) keep the higher-ranked one.
7. Tokens: `ceil(chars / 4) + 8` per item, over the rendered header, reasons
   and snippet (≤ 60 lines, read live through the backend's snippet capability).
   Superseded by [ADR 0024](0024-token-accounting.md): `ceil(chars / 3.5)` of
   each rendered item and of the whole rendered packet.
8. Budget: mandatory items first (always included, with a warning if they
   exceed the budget), then by score; everything else is an exclusion with a
   reason.
9. Persistence without snippets (no source duplication); `explain` replays
   scores and reasons, `expand` recompiles with more budget linked to its
   parent, feedback records useful/irrelevant/missing.

**Evaluation** (`barnhouse eval`): labeled tasks with relevant files; P@5,
R@10, MRR, duplicate rate, tokens and latency for packets versus a grep-style
baseline. Reported numbers describe the dataset and machine only.

## Consequences

- Identical index state, memory state, configuration and request produce the
  same ranking (ties broken by key).
- Retrieval quality is bounded by the configured backends; the native backend
  is syntactic and TS/JS-only, which is why external backends plug in.
- Weights are configuration, so tuning requires evidence from `barnhouse eval`.
