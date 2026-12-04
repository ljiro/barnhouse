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

### 24b — Terse text

Decided with the user: for clients that receive `structuredContent`
(protocol 2025-06-18 and later), the text block is terse; the JSON is in
`structuredContent` (the MCP spec recommends, but does not require, JSON
text). Older clients still get JSON text.

1. Search and lookup: one line per item, `ref L<a>-<b> summary (marks)`;
   trace and impact: `from -> to RELATIONSHIP d<depth> L<line> (marks)`;
   then `results: N` / `steps: N`, the cursor for more, warnings and (for
   traces) notes. Marks: evidence other than observed/derived, a freshness
   other than fresh, another backend.
2. `file_context`: the same text the edit hooks give (memories, then
   dependents grouped by directory), uncapped.
3. `memory_search` returns, as structured content too, a projection: id,
   type, status, title, content, and lineage, verification and confidence
   only when they say something; sources as `--source` references.
   `memory_get` has the full record. Text: one line per memory.
4. `workspace_overview` returns workspace id and name, repository count,
   schema as `current/latest` and warnings; no absolute paths or migration
   list.

## Consequences

`scripts/mcp-result-sizes.py` on the TypeScript benchmark workspace
(hono, zod, ky), `o200k_base` tokens of the text content, defaults:

| Call | Before | 24a | 24b (terse text) |
|---|---|---|---|
| `search_symbols` (`secureHeaders`, 20 hits) | 4,305 | 1,853 | 770 |
| `search_files` | 789 | 363 | 83 |
| `lookup_symbol` | 237 | 231 | 46 |
| `dependency_trace` (depth 3) | 5,017 | 2,033 | 491 |
| `impact_analysis` | 12,482 | 4,841 | 1,204 |
| `file_context` | 220 | 220 | 77 |
| `workspace_overview` | 619 | 618 | 24 |

`structuredContent` of evidence results is as in 24a.

Clients reading `backend`, `backend_version`, `source_state`, `freshness`
or `notes` from MCP evidence must read `provenance` or treat absence as the
default; clients that parsed the text block as JSON while also receiving
`structuredContent` must read `structuredContent`. Memory search and the
overview changed shape for all clients. The CLI JSON is unchanged.
