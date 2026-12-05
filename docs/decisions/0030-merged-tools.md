# ADR 0030: Fewer, merged MCP tools

- Status: accepted; old names removed in 0.2.0
- Date: 2026-12-04

## Context

The MCP server listed 27 tools (~3,300 tokens per session after ADR 0029).
Several overlapped: five status tools, three ways to search, trace and
impact as separate tools, and `task_start` beside `task_update`. Tool
selection degrades with many similar tools, and Claude Code now defers MCP
tools behind tool search, loading upfront only those marked
`_meta["anthropic/alwaysLoad"]` (Claude Code docs, "Mark a tool to load
upfront or stay deferred", read 2026-12-04; Claude Code 2.1.285+). Merging
breaks client permission allowlists that name tools; the user chose to keep
old names working for one release.

## Decision

1. **Merged tools** (27 → 19 listed):
   - `barnhouse_status { about: workspace | repositories | index | backends, repository, repositories }`
     replaces the workspace overview and the repository list, repository
     status, index status and backend status tools.
   - `barnhouse_search { query, files, exact, … }` replaces symbol search,
     file search and exact lookup.
   - `barnhouse_trace { targets, direction: outgoing | incoming | both | impact, depth, limit }`
     replaces dependency trace and impact analysis (several targets only
     with `impact`).
   - `barnhouse_task_update { …, start }` replaces `barnhouse_task_start`.
   Merged tools run the handlers of the tools they replace, so results are
   identical.
2. **Old names** stay callable for one release, are not listed, and their
   results carry `_meta["barnhouse/deprecated"]` (and, in terse text, a
   note) naming the replacement.
3. **Loaded upfront**: `barnhouse_search`, `barnhouse_trace`,
   `barnhouse_file_context` and `barnhouse_context_compile` carry
   `anthropic/alwaysLoad`; the rest are found through tool search.
4. **Server instructions** (read before tools are searched) name the entry
   points and what each is for, under 700 characters.

## Consequences

- `tools/list`, model-visible: 3,282 → 2,921 `o200k_base` tokens (19
  tools). Under tool search, upfront cost is the four always-load tools
  (877 tokens) and the instructions (123 tokens), about 1,000 tokens instead
  of every tool; this follows Claude Code's documented behaviour and was not
  observed in a live session.
- Results of merged tools are byte-for-byte those of the old tools.
- Users must update allowlists (`mcp__barnhouse__…`) to the new names
  before the old ones are removed in the next release.
- 0.2.0 removed the old names: they now get the standard unknown-tool
  error, and the deprecation note (`_meta["barnhouse/deprecated"]`) is gone.
