# Third-party notices

Barnhouse is MIT-licensed. It links the following notable third-party
components (direct dependencies; run `cargo tree` for the full graph). All are
permissively licensed. A full transitive license audit is part of release
hardening.

| Component | License | Use |
|---|---|---|
| SQLite (via `rusqlite` `bundled`) | Public domain | Local storage, FTS5 |
| `tree-sitter` | MIT | Parsing runtime |
| `tree-sitter-typescript` (TypeScript, TSX grammars) | MIT | TS/TSX parsing |
| `tree-sitter-javascript` | MIT | JS/JSX parsing |
| `tree-sitter-python` | MIT | Python parsing |
| `ignore` | MIT OR Unlicense | gitignore-aware discovery |
| `blake3` | CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception | Content hashing |
| `ratatui` (with `crossterm`), `rustyline` | MIT | Terminal dashboard and interactive shell |
| `clap`, `serde`, `serde_json`, `toml`, `toml_edit`, `thiserror`, `tracing`, `tracing-subscriber`, `uuid`, `time`, `schemars`, `ctrlc`, `wait-timeout` | MIT and/or Apache-2.0 | CLI, serialization, config, errors, logging, IDs, time, schemas, signals, process timeouts |

## Optional external programs (not distributed)

| Program | License | Use |
|---|---|---|
| codebase-memory-mcp | MIT (its embedded vectors and vendored grammars carry their own licences) | Optional read-only knowledge backend. Barnhouse only runs a copy the user installed; it is not bundled, so no notices are redistributed. Bundling it would require carrying its THIRD_PARTY notices and Apache-2.0 NOTICE |
