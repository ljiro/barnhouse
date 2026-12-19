# 42Q1 — Content-search errors are not silently dropped

Model: **Sonnet** (`implementer`). Size S. Migration: none. ADR: none. Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why
In `crates/barnhouse-application/src/context/candidates.rs`, symbol search and file search propagate their errors with `?`, but content search
ends in `.ok()`:
```rust
let content = |text: String, limit: u32| {
    ...
    first_answer(backends, Capability::TextSearch, None, |b| { ... })
    .ok()
};
```
A database error, a backend failure or a cancellation then gives a packet with no content hits and no warning. Packets are the main product.

## Premise check (first, and it may end the task)
1. `git log -L '/let content = |text/,+15:crates/barnhouse-application/src/context/candidates.rs'` (or `git log -S ".ok()" -- <file>`).
   Read the commit that introduced `.ok()` and any ADR it cites.
2. Find what `first_answer` returns when **no backend supports** text search, or when the query has no FTS terms (an FTS syntax error).
   If `.ok()` exists to tolerate either case, the fix must keep tolerating exactly that case.
3. Find how the packet records warnings today (`grep -n "warning" crates/barnhouse-application/src/context*.rs crates/barnhouse-context/src/*.rs`).

If `.ok()` is deliberate for every error it can see, stop and report; the orchestrator closes the task as "premise false".

## Task
1. Match on the result instead of `.ok()`:
   - **Cancellation** propagates (the same as symbol search: `AppError::Backend("cancelled")` or what `cancel` produces).
   - **Unsupported or no-terms** cases stay `None` (the tolerated cases from the premise check).
   - **Every other error** adds a packet warning through the existing warning mechanism, and logs `tracing::warn!`, then continues without
     content hits.
2. If the existing warning mechanism puts text **above the packet footer**, stop and escalate to the architect. Text above the footer must
   stay byte-identical for unchanged inputs (prompt caching), so a new warning there is a design decision.

## Correctness bar
- Unit tests with a fake backend whose `search_text` returns: (a) a storage error → warning present, other hits intact; (b) cancellation → the
  compile returns the cancellation error; (c) unsupported → no warning, as today.
- A differential test: the same packet on the happy path is byte-identical to before (compile with a working backend, and compare with the
  rendering from `main`, or assert against a fixture captured before the change).

## Done when
Gate green; `changelog.d/42Q1.md` (Fixed: "a failing content search now shows a packet warning instead of silently returning fewer
results"); board row `committed`.
