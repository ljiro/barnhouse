# ADR 0037: Result budgets, ranked candidates and trace paths

- Status: accepted
- Date: 2026-12-07
- Phase: 30a

## Context

Agents could bound search and trace results only by item count, which says
little about size; file context had no bound. An ambiguous name listed every
match in path order. A trace step said how it was known, but not whether the
path leading to it was.

## Decision

- One trimming rule (`barnhouse_application::trim`): drop whole items from
  the end until the output as the caller renders it fits `max_tokens` at
  `ceil(chars / 3.5)` (ADR 0024). Warnings and freshness are part of every
  rendering and are never dropped. `budget: {shown, total}` reports the
  cut; `total: null` means at least `shown`.
- `max_tokens` has no default: without it, results are unchanged. It is on
  MCP search, trace (and impact) and file context, and `--max-tokens` on the
  matching CLI commands (not `symbol`).
- The text measured is what the client reads: terse text with
  `structuredContent`, JSON without it, so older clients get fewer items for
  the same budget. `structuredContent` holds the same items and is larger
  than the budget.
- A cut search page runs the search again with the shown count to get a
  correct cursor.
- An ambiguous name stays an error: up to 10 exact ids ranked by exported,
  non-test, direct incoming steps, then path; at most 50 candidates are
  examined. "Exported" is a language convention read from the definition
  line, not stored export data.
- `path_evidence` on trace steps is the weakest class on the path
  (observed > contract > derived > inferred), the strongest path winning at
  equal depth. MCP leaves it out when it equals the step's own class.

## Results

`scripts/mcp-result-sizes.py` on hono (717dc17c), `main` (e711e43) against
this phase:

| | before | after |
|---|---|---|
| tool list (chars / `o200k_base`) | 13,335 / 2,922 | 13,741 / 3,011 |
| seven calls without `max_tokens`, text and structured sizes | — | identical |

| call with a budget | text chars | `o200k_base` | structured chars (unbudgeted) |
|---|---|---|---|
| search, 200 | 678 | 170 | 1,772 (2,961) |
| impact, 300 | 991 | 317 | 4,347 (7,695) |
| file context, 300 | 1,048 | 332 | 3,258 (5,211) |

The cost is 406 characters (89 tokens) of tool list in every session. The
budget is an estimate: real counts ran 6–11% over it for impact and file
context. None of these calls had a step whose `path_evidence` differed. No
benefit to agent task success was measured.

## Limits

- Native impact never reports a total, so its `budget.total` is `null`.
- File context reports `total: null` when the memory or dependent lookup is
  at its cap.
- Ranking and path evidence were not tried against a live
  codebase-memory-mcp backend.
