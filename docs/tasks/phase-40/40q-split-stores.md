# 40q — Split `index_store.rs` and `native.rs` (move only)

Agent: **Sonnet**. Size M. No behaviour change. After 40i, 40j, 40k, 40l
(they edit these files). Read [README](README.md) first.

Move code only: no renames beyond visibility (`pub(crate)`/`pub(super)`),
no logic changes, no reformatting of moved bodies beyond `cargo fmt`. One
commit per file. Reviewers will diff with `git diff --color-moved`.

## `crates/barnhouse-database/src/index_store.rs` (~1,700 lines)

| New module | Contents (grep these names) |
|---|---|
| `extraction.rs` | `insert_extraction`, `snapshot_file` (the write/read pair; keeps the schema mirror in one file) |
| `search_rows.rs` | `insert_terms`, `sync_search_rows`, `remove_search_rows`, `add_search_rows` (ADR 0034's current-only rule in one place) |
| `snapshot_view.rs` | `resolve_view`, `View`, `make_current`, `prune_history` |
| `refresh_queue.rs` | the refresh queue functions |
| stays | `IndexStore` impl, `refresh_in` (ADR 0055/0062) |

## `crates/barnhouse-knowledge/src/native.rs` (~1,640 lines)

| New module | Contents |
|---|---|
| `native/graph.rs` | `ImportGraph`, `build_graph`, import resolution glue |
| `native/traverse.rs` | `narrow*`, `call_step`, `call_trace`, `import_step`, `traverse` |
| stays in `native.rs` | the capability trait implementations |

The call index already lives in `calls.rs`.

## Check

Gate (README) + concurrency **10×** (storage code moved). No CHANGELOG.
