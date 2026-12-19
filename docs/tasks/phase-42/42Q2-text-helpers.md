# 42Q2 — One `one_line`, one `truncate_chars`

Model: **Sonnet** (`quality`). Size S. Migration: none. ADR: none. Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why
- **The `one_line` copies are weaker.** CLAUDE.md requires that untrusted text printed by hooks is single-line, through `one_line` in
  `crates/barnhouse-application/src/edit_context/render.rs`. That function replaces every **control character** and U+2028/U+2029 (`breaks_line`).
  Two copies use `split_whitespace().collect::<Vec<_>>().join(" ")`, which keeps control characters that are not whitespace (ESC `\x1b`, NUL,
  and others):
  - `crates/barnhouse-domain/src/activity.rs` `summarize`
  - `crates/barnhouse-application/src/check.rs` `shorten`
- **Truncate-with-ellipsis is reimplemented about seven times:**
  - `parsers/src/{go,python,ecma}.rs`
  - `knowledge/src/native.rs`
  - `knowledge/src/cbm/transport.rs`
  - `domain/src/{activity,agent}.rs`

**This is a documented promise.** `docs/security/threat-model.md` says: "Task titles, memory titles and file paths are stripped of control
characters, so stored text cannot add lines of its own." `summarize` labels activity targets (`application/src/activity.rs`:
`label(i.target).map(|t| summarize(&t).unwrap_or(t))`). Note the `unwrap_or(t)`: when `summarize` returns `None`, the **raw** text is used.
Check that path too. The orchestrator also runs a `security` review on this diff.

## Premise check (first)
1. For `summarize` and `shorten`: trace where the output goes (`grep -rn "summarize(\|shorten(" crates apps`). Does it ever reach hook
   stdout, `PreCompact` output, a packet, or MCP text? Write down the path. If it does, this is a **safety fix** (the changelog says so);
   if not, it is hygiene.
2. For each truncation copy, record its exact semantics in a table: does it count chars or bytes, which ellipsis (`…` or `...`), is the limit
   including or excluding the ellipsis, and does it trim whitespace. **Copies with different semantics are not merged**: packet and hook text
   must stay byte-identical.

## Task
1. Add `crates/barnhouse-shared/src/text.rs` with `pub fn one_line(&str) -> Cow<str>` (moved from `edit_context/render.rs`, including
   `breaks_line` and its doc comment) and `pub fn truncate_chars(&str, max: usize) -> Cow<str>` matching the **most common** semantics from
   your table.
2. `edit_context/render.rs` re-exports or calls the shared `one_line` (keep the `pub(crate)` name so callers don't change).
3. `summarize` and `shorten` use the shared `one_line` before their own truncation.
4. Replace only the truncation copies whose semantics match exactly. List the others in the report with the reason.
   `barnhouse-domain` already depends on `barnhouse-shared` (checked 2026-12-19), so `summarize` can call the shared `one_line` directly.

## Correctness bar
- Tests for `one_line` with `\n`, `\r\n`, `\t`, `\x1b[31m`, `\0`, U+2028 and U+2029.
- Tests that `summarize` and `shorten` now flatten `\x1b`.
- For each replaced truncation site, a differential test (old function body inlined in the test vs the new call) over a fixed set of inputs
  including multibyte characters and exact-limit lengths.

## Done when
Gate green; `changelog.d/42Q2.md` only if the premise check found a path to hook, packet or MCP output (Security: "activity summaries and
check messages now strip control characters"); board row `committed`.
