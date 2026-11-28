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
| `ignore` | MIT OR Unlicense | gitignore-aware discovery |
| `blake3` | CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception | Content hashing |
| `clap`, `serde`, `serde_json`, `toml`, `toml_edit`, `thiserror`, `tracing`, `tracing-subscriber`, `uuid`, `time`, `schemars`, `ctrlc`, `wait-timeout` | MIT and/or Apache-2.0 | CLI, serialization, config, errors, logging, IDs, time, schemas, signals, process timeouts |
