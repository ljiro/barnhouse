# 40f — Shorter after-edit text

Agent: **Haiku**. Size S. No migration. After 40a (same file). Read
[README](README.md) first.

All changes are in `crates/barnhouse-application/src/edit_context.rs`
(functions `render_after_edit`, `dependent_groups`, and the count line).
Delivery fingerprints hash `Dependent::identity`, not the text — **do not
touch identity or fingerprint code.** `barnhouse_file_context` (MCP) reuses
this text, so its tests change too.

## Decision rule (write it in the report first)

Ship if `scripts/edit-context-benchmark.py` shows co-change recall
**identical** and the median after-edit characters lower. Otherwise revert
the item that caused it.

## Items (one commit, or one per item if tests get large)

1. **Header.** Today:
   `format!("Barnhouse: code that depends on {file}{changed}{removed}:")` with
   `changed = " (definitions changed since the previous index: {names})"` and
   `removed = " (removed or renamed: {names})"`.
   New: `Barnhouse: dependents of {file} (changed: A, B; removed: C):` —
   parentheses only when there is something to list; `"; "` between the two
   lists; keep `one_line` on names and the "and N more" suffix.
2. **`inferred` once per label.** In `dependent_groups`, entries get
   `entry.push_str(" inferred")`. When **every** entry under one label is
   inferred, write the label as `calls find (inferred):` and drop the
   per-entry word; mixed labels stay as today.
3. **Count line** (used after the first 12 files of a session; grep
   `place(s) in {} file(s) depend on {file}`): it names the file twice and
   adds "(full lists stop after 12 files per session)". New:
   `Barnhouse: {n} place(s) in {m} file(s) depend on {file} (barnhouse_trace impact lists them).`
   Keep whatever tool name 40a chose.
4. **Own-repository prefix.** Dependent groups print `- repo:dir/ — …`. When
   the group's repository equals the edited file's repository, print
   `- dir/ — …`. Other repositories keep the prefix.

## Tests

Update the assertions in `crates/barnhouse-application/src/edit_context_tests.rs`
and `crates/barnhouse-mcp/src/tests.rs` that match old text. Add one test
for item 2 (all inferred vs mixed) and one for item 4 (same vs other
repository).

## Measure

`python3 -I scripts/edit-context-benchmark.py BIN CLONES OUT.json` for the
old and new binaries (and `--replay`). Report `after_edit_chars_median`,
`hook_chars_median` and co-change recall per language, old vs new. Store the
JSON under `docs/performance/results/`.

## Check

Gate (README) + concurrency test 3× (hook code). CHANGELOG.
