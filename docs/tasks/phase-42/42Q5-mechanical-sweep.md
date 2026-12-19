# 42Q5 — Mechanical sweep

Model: **Haiku** (`janitor`). Size S. Depends on 42Q2 merged. Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

Every item is behaviour-neutral, and the compiler and existing tests prove it. **One commit per item**, with the gate green after each. If an
item does not compile cleanly after **two** attempts, revert that item, skip it and report it. Do not improvise a different fix. Never change a
test's assertions.

## Items
1. **`#[allow]` → `#[expect]`.** Replace every `#[allow(clippy::...)]` in non-test code with `#[expect(clippy::..., reason = "...")]`
   (`grep -rn "allow(clippy" crates apps --include=*.rs`). If clippy then reports an `unfulfilled_lint_expectations` warning, delete that
   attribute: it was stale. Expected stale ones (verify):
   - `parsers/src/go.rs` `push_symbol`
   - `indexer/src/pipeline.rs` `run`

   Leave `#[allow]` in test code (`clippy.toml` allows unwrap there).
2. **Duplicate dependency.** `apps/barnhouse-cli/Cargo.toml` lists `serde_json` in both `[dependencies]` and `[dev-dependencies]`.
   Remove the dev entry.
3. **`hash_hex`.** Add `pub fn hash_hex(bytes: &[u8]) -> String { blake3::hash(bytes).to_hex().to_string() }` to `barnhouse-shared`, but
   only if `barnhouse-shared` already depends on `blake3` (check its `Cargo.toml`; if not, **skip this item**). Replace the identical
   expressions `blake3::hash(X).to_hex().to_string()` only where the crate already depends on `barnhouse-shared`.
4. **`mtime_nanos`.** Find the copies converting `SystemTime` to Unix nanoseconds (`grep -rn "UNIX_EPOCH" crates --include=*.rs`). Only if
   they are textually identical in behaviour (same type, same fallback on error), add one helper in `barnhouse-shared` and use it. Otherwise
   list them and skip.
5. **Discovery tests.** Move the inline `#[cfg(test)] mod tests { ... }` from `crates/barnhouse-indexer/src/discovery.rs` to
   `discovery_tests.rs`, the way other crates do it (`#[cfg(test)] #[path = "discovery_tests.rs"] mod tests;`). Check first how the test
   re-executes its own binary as a child process; it must still find itself.
6. **Split `ports.rs`.** Turn `crates/barnhouse-domain/src/ports.rs` into `ports/mod.rs` plus one file per trait group:
   `store`, `index`, `search`, `memory`, `context`, `agent`, `git`, `maintenance`. Use `pub use` so every existing path
   (`barnhouse_domain::ports::X`) still resolves. **No** item may change signature or doc comment.

## Done when
Gate green after the last commit. Board row `committed`. Report: one line per item (done / skipped and why), and each commit's id.
