# 40i — Graph building for Python and Go

Agent: **Sonnet**. Size S–M. No migration. Needs 40h's baseline for timing.
Read [README](README.md) first.

**Results must be identical** — this is a speed change only. Prove it with
differential tests (old function kept in the test module as the oracle).

## Items (one commit each)

1. **Python absolute imports: suffix map.**
   `crates/barnhouse-knowledge/src/resolve.rs`, the absolute branch of the
   Python resolver:
   ```rust
   for take in (1..=parts.len()).rev().take(2) {
       let wanted = parts[..take].join(".");
       let suffix = format!(".{wanted}");
       let mut matches: Vec<&String> = files.iter()
           .filter(|f| python_module(f).is_some_and(|m| m == wanted || m.ends_with(&suffix)))
           .collect();
       matches.sort_by_key(|f| (f.len(), (*f).clone()));
   ```
   This scans every file (allocating a module string each) up to twice per
   import binding; stdlib imports always pay both scans.
   - Build once per graph a `HashMap<String, Vec<&String>>` from every dotted
     suffix of each file's module (`a.b.c` → `c`, `b.c`, `a.b.c`) to files,
     each list sorted by `(len, path)`; lookup = first element.
   - Thread it through the callers in
     `crates/barnhouse-knowledge/src/native.rs` (`build_graph`, the
     `resolve_python` calls per `from pkg import a, b` binding).
   - Differential test: random/fixture file sets and specifiers, old vs new.
2. **Split-row cleanup.** In `build_graph` (`native.rs`),
   `split.iter().any(|s| s.path == r.path && s.line == r.line)` is rows ×
   split. Use a `HashSet<(&str, u32)>` (match the real field types).
3. **Go: read symbols once.** `native.rs` `build_graph` calls
   `self.store.current_symbols(repository)` only to find `go.mod` modules;
   `call_index` reads them all again. Pass the already-read symbols to the
   call index (preferred, no store change), or add a narrow store query.
4. **`CallIndex::outgoing`.** `crates/barnhouse-knowledge/src/calls.rs`:
   `self.calls.iter().enumerate().filter(|(_, c)| c.path == from.path && …)`.
   Add a `by_path` map built in `CallIndex::new` (as `by_callee` is for
   `incoming`).

## Measure

- 40h's Python and Go `--repo` runs, old vs new binary, order
  before/after/after/before, idle machine. Report after-edit hook,
  `trace`/`impact` latency per language.
- `eval-at-parent.py` on `public-py.json` and `public-go.json` at 8,000
  tokens, old vs new binary: scores must be **identical** (not "no
  significant change"). Any difference = bug.

## Check

Gate (README). No CHANGELOG entry unless the speed-up is measured (then
one line with the number).
