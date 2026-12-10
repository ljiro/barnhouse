# 37e — MCP results: send once per session (verify, then build)

Revives 35a without needing agents to pass `after_packet`. Read first:
[README](README.md), ROADMAP § Phase 35 (35a), ADR 0024 (deliveries
re-sent after compaction), ADR 0029 (`slim`), ADR 0031 (compaction notes).

## Step 1 — verify (report before building)

Answer from the code, with file:line:

1. Is one `mcp serve` process bound to one agent session for its lifetime?
   (`crates/barnhouse-mcp/src/server.rs:55-170`: calls are attributed via
   `session_for_process(pid)`.) Can one process serve several sessions
   (subagents, `/clear`)?
2. How does the server learn about compaction? Hooks see `PreCompact`; the
   MCP process does not. Is the hook's `context_deliveries` state readable
   by the MCP process for the same session (same DB, `session_id`)?
3. Which results would repeat across calls: packet items (`context_compile`),
   search hits, file context? Estimate the repeat share on the Phase 35
   session benchmark (`docs/performance/phase35-snippets-session-2026-12-09.md`
   reported 0.19–0.22).

If (1) is "no" or (2) has no reliable answer, stop and report; do not build.

## Step 2 — build (only if step 1 holds)

- Opt-in `[mcp] send_once = false`.
- Per session, record delivered item keys + fingerprints for MCP results in
  `context_deliveries` (same table, keys prefixed `mcp:`), so compaction
  handling (hooks clear/re-send) applies unchanged.
- Repeated items render as one line: `<key> (sent earlier in this session;
  ask again with fresh=true)`. Add `fresh: bool` to the affected tools.
- The part of a packet above the footer must stay byte-identical across
  compiles: put references below the footer, or keep order and only shorten
  bodies — decide and justify.
- Tool list token cost must not rise by more than ~20 `o200k_base` tokens
  (`scripts/mcp-result-sizes.py`, `scripts/packet-tokens.py`).

## Tests

- Second identical call returns references; `fresh=true` returns full items.
- After a `PreCompact`-triggered reset, full items again.
- Both MCP eras (structuredContent terse text and JSON text).

## Measurement

Session benchmark tokens with the flag off/on; recall/snippet coverage
across the session unchanged (by construction — say so). Agent success not
measured.

## Commits

1. "Add opt-in send-once for MCP results within a session"
