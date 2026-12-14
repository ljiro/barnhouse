# 40b — Actionable errors and lenient list inputs

Agent: **Sonnet**. Size S–M. No migration. Read [README](README.md) first.

## Why

An agent that guesses wrong gets an error with no next step and spends a
retry or gives up for grep. Every error below should name the valid values
or the tool that lists them.

## Items

1. **Unknown repository lists the registered ids.**
   - `crates/barnhouse-knowledge/src/native.rs`: `format!("unknown repository `{id}`")`.
   - `crates/barnhouse-application/src/{agent.rs,changes.rs,check.rs,context.rs}`:
     `"repository `{r}` is not registered"` (also grep `repository.rs`, `index.rs`).
   - Append `"; registered: a, b, c"` (sorted, at most 20, then `…`). If one
     registered id contains the given text or vice versa, add
     `"; did you mean `x`?"`. Write one helper in `barnhouse-application`
     and use it at every site; the native backend site may only have the
     ids it was given — check, and if it cannot see them, leave it and say so.
2. **`kinds` and `languages` as schema enums.**
   - `crates/barnhouse-mcp/src/args.rs`: `pub kinds: Vec<String>`,
     `pub languages: Vec<String>` (search args). A helper `fn many_of` in the
     same file already builds enum array schemas for memory types.
   - Valid kinds: `SymbolKind::ALL` (`crates/barnhouse-domain/src/index.rs`).
     Valid languages: find the language list the indexer uses (grep
     `"typescript"` in `barnhouse-domain`).
   - The application error `unknown symbol kind` (`knowledge.rs`) should list
     valid values too (CLI path).
   - Measure the `tools/list` growth with `scripts/tool-list-sizes.py`
     before/after; report it. If it grows by more than ~60 `o200k_base`
     tokens, keep the strings and only improve the error text.
3. **A single string where a list is expected.** `targets`, `repositories`,
   `seeds`, `sources`, `kinds`, `languages`, `statuses` are `Vec<String>`;
   `"targets": "repo:a.ts"` fails with serde's "invalid type: string,
   expected a sequence". Add a serde helper
   (`#[serde(deserialize_with = "one_or_many")]`) that accepts both; keep the
   published schema an array (do not grow `tools/list`).
4. **Never-indexed repository.** A search/trace over a repository that has
   no current snapshot returns "0 results" with no warning. The state exists
   (grep `never indexed` in `crates/barnhouse-application/src/index.rs`).
   In `knowledge.rs` (`freshness_warnings` or next to it), when a requested
   or searched repository has no current snapshot, add the warning
   `"repository `x` has never been indexed; the user can run `barnhouse index`"`.
   Must be cheap: one lookup per repository per call, no scan.
5. **Task reference that matches nothing.** `crates/barnhouse-application/src/agent.rs`:
   `"no task matches `{r}` (use a full id or at least its last 6 characters)"`
   → append `"; barnhouse_task_list shows ids"`. The ambiguous case
   (next to it) lists full ids: add each title (through `one_line`, max 60
   chars).

## Tests

One test per item (application or MCP level). For item 3 also a test that
the published schema for `targets` is still `type: array`. For item 4 an
MCP test on a workspace with a registered, unindexed repository. Test both
MCP eras if a result shape changed (warnings live in both).

## Check

Gate (README). Report the `tools/list` token change for item 2. CHANGELOG.

## Not in scope

Accepting paths/short names as targets (40c), status output (40d).
