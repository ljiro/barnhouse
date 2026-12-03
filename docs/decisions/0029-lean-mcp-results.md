# ADR 0029: Lean MCP results

- Status: accepted
- Date: 2026-12-03

## Context

The token efficiency audit measured MCP results in a live session: per-item
provenance (backend version, snapshot id, commit) was 43% of a search
result, null and default fields repeated on every item, and a 368-character
note on what traces can resolve came with every trace page. Agents pay for
each repetition; the CLI's JSON is for scripts and stays complete.

## Decision

### 24a — Slim evidence

Search, lookup, trace and impact results over MCP (`structuredContent` and
the text copy) are slimmed in the MCP adapter (`barnhouse-mcp::slim`):

1. `provenance`: one entry per repository with `backend`,
   `backend_version` and `source_state`; items keep these only when they
   differ from their repository's entry.
2. No null fields, empty lists or `freshness: "fresh"` (absence means
   fresh).
3. Trace steps: evidence omits `repository_id` and `path` equal to the
   step's `from`.
4. Trace `notes` only when a trace found nothing or a step is inferred.

Also, everywhere: a symbol summary no longer repeats a signature that only
restates the kind and name (`type User — type User` becomes `type User`).

## Consequences

`scripts/mcp-result-sizes.py` on the TypeScript benchmark workspace
(hono, zod, ky), `o200k_base` tokens of the text content, defaults:

| Call | Before | 24a |
|---|---|---|
| `search_symbols` (`secureHeaders`, 20 hits) | 4,305 | 1,853 |
| `search_files` | 789 | 363 |
| `dependency_trace` (depth 3) | 5,017 | 2,033 |
| `impact_analysis` | 12,482 | 4,841 |

Clients reading `backend`, `backend_version`, `source_state`, `freshness`
or `notes` from MCP evidence must read `provenance` or treat absence as the
default. The CLI JSON is unchanged.
