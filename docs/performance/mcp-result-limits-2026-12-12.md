# Phase 39j: MCP results against Claude Code's 50,000-character limit (2026-12-12)

Claude Code docs (code.claude.com/docs/en/mcp, read 2026-12-12): a successful text result longer than **50,000 characters** is saved to a file and replaced in the conversation by a message naming the path (the model reads the file if it needs it); this is independent of `MAX_MCP_OUTPUT_TOKENS` (default 25,000 tokens, which applies as well). A tool can raise its own threshold with `_meta["anthropic/maxResultSizeChars"]` in its `tools/list` entry, up to 500,000. The docs name text content; they do not say whether `structuredContent` counts, so the structured sizes below are reported but not judged.

Measured with `scripts/mcp-result-limits.py` on a scratch workspace holding hono (`717dc17c`) and zod (`d40c3299`), the 0.2.0 server built from `e06b662`, using the largest arguments each tool accepts (`limit` 200, `depth` 5, `max_tokens` effectively unbounded; compile budgets up to the 20,000-token `context.max_token_budget`). Raw output: `results/2026-12-12-phase39j-mcp-result-limits.txt`.

| call | text chars | structured chars |
|---|---|---|
| `search` limit 200 | 20,122 | 54,804 |
| `search` files, limit 200 | 10,457 | 36,100 |
| `trace` incoming, depth 5, limit 200 (file) | 14,371 | 73,973 |
| `trace` both, depth 5, limit 200 (symbol) | 6,186 | 86,313 |
| `file_context` (hub file) | 1,599 | 5,246 |
| `context_compile`, budget 2,000 / 4,000 / 8,000 / 20,000 | 6,865 / 11,504 / 11,504 / 11,505 | ≤ 5,552 |
| `context_expand` (2,000 packet) | 11,504 | 7,242 |
| `context_explain`, packet of budget 2,000 | 24,089 | 24,179 |
| **`context_explain`, packet of budget 4,000 / 8,000 / 20,000** | **53,388 / 53,388 / 53,390** | 53,643 / 53,643 / 53,645 |

(Another task text gave `context_explain` 57,039 characters at the default budget.)

## Result

- Only `context_explain` exceeds 50,000 text characters, and it does at the default budget (8,000) and above: it returns the whole stored packet (every item's evidence, scores, reasons and the excluded list), where `context_compile` returns the slimmed form (ADR 0029). Every other tool stays far below the limit even at its maximum arguments (largest: `search`, 20,122).
- Compile text at the 20,000-token maximum is no larger than at 4,000 here because the candidate caps bind (40 symbols, 30 files; see CLAUDE.md), so this limit does not grow with `max_token_budget` in these repositories. A repository with longer snippets or summaries could differ; not measured.

## Decision: no code change

Saving `context_explain` to a file is the right outcome for a diagnostic dump: the agent gets the path, and reads or searches the file only if it needs to see why an item was ranked or excluded. Declaring `maxResultSizeChars` on it would put roughly 16,000 tokens (`o200k_base`; Claude counts more) into the conversation on every call, and capping it would remove the detail that makes the tool useful. Nothing else is near the limit, so no `_meta` annotation is added and the 512 KiB cap in `barnhouse-mcp` stays as the outer bound.

Not measured: whether Claude Code counts `structuredContent` towards the 50,000 characters (search and trace structured sizes exceed it; their text does not); `explain` usage in real sessions (no workspace with activity on this machine); behaviour on repositories of other languages or sizes.
