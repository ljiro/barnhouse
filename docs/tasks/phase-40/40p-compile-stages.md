# 40p — Stages for `compile_with`; hook renderers in their own module

Agent: **Sonnet**. Size M. No behaviour change. After 40f and 40g. Read
[README](README.md) first.

## Guard (set up before moving anything)

Write a golden test, or use the eval: compile packets for every task of
`fixtures/eval/public-ts.json` (first 20 tasks are enough) at 2,000 and
8,000 tokens with the old binary, save Markdown + JSON, and compare the new
binary's output byte for byte. Same for hook text: run
`scripts/edit-context-benchmark.py` old vs new and compare the text it
records (or add a golden test in `edit_context_tests.rs`). Any byte
difference = revert that step.

## 1. `compile_with`

`crates/barnhouse-application/src/context.rs`, `fn compile_with`, is ~1,035
lines with `#[allow(clippy::too_many_lines)]` and section comments that
already mark stages: validation and config; `// ---- code candidates ----`;
similar commits; scoring and snippets; priors; `// ---- memory candidates ----`;
`// ---- selection ----`; packet, `fit_rendered`, event, persist.

- Introduce a private `Compile<'a, …>` struct holding the shared state
  (config, context, store, backends, workspace, budget, …).
- One method per stage, in new files under
  `crates/barnhouse-application/src/context/` (`candidates.rs`,
  `memories.rs`, `assemble.rs`; `history.rs`, `snippet.rs`, `test_links.rs`
  already live there).
- Keep the order of every operation and every tie-break. Do not "clean up"
  logic while moving it. Remove the `allow` at the end.

## 2. Hook renderers

`crates/barnhouse-application/src/edit_context.rs`: the I/O-free rendering
(`grouped_files`, `fit`, `one_line`, `render_before_edit`,
`render_after_edit`, `dependent_groups`, ~330 lines) moves to
`edit_context/render.rs` (same crate; moving it to `barnhouse-context` is a
later choice). Split `deliver` (~290 lines, `#[allow(clippy::too_many_lines)]`)
into one function per `Moment`.

## Check

Gate (README) + concurrency 3×; golden comparison output in the report. No
CHANGELOG entry.
