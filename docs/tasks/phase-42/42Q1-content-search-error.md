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

## Architect ruling (2026-12-20)

**Decision.** Proceed. Replace `first_answer(..).ok()` in the `content` closure (`candidates.rs`, `search_hits`) with `any_answer(..)`
plus an interception of two `BackendError` kinds inside the closure, before `attempt`. A failure adds one static line to the existing
`## Warnings` section. No new port method, no new `AppError` variant, no change to `backends.rs` or `render.rs`.

**(1) Caching.** Acceptable. The rule is "identical text above the footer for unchanged inputs"; a failed content search is a different
outcome, exactly like the existing degraded-backend and stale warnings in the same section (`render.rs`: `if !p.warnings.is_empty() {
.. "\n## Warnings" ..}`, rendered last before `"\nPacket `{}` · ~{} of {} tokens"`). Because the text is static, two failing compiles of
the same task still render identically. Successful compiles push nothing, so their text is unchanged — the differential test proves it.

**(2) Tolerated vs real error.** The tolerated set is exactly what `.ok()` hid on purpose:
- every backend passed / none supports `TextSearch` → `any_answer` already returns `Ok(Err(last_pass))` ("nothing to add"); map to `None`.
- `BackendError::InvalidRequest` from `search_text` — native returns it for `"the query has no searchable words"` (`native.rs`,
  `if terms.is_empty() { return Err(BackendError::InvalidRequest(..)) }`). The per-term coverage loop (`content(term.clone(), ..)`) can
  hit this for a word the task tokenizer keeps but `search_tokens` drops. Match it in the closure (`Err(BackendError::InvalidRequest(_))
  => Ok(Attempt::Pass(..))` or return `None` directly) and `tracing::debug!` it; no warning.
Everything else (`Unavailable`, `Timeout`, `Contract`, `Backend`, store errors) → warning + `tracing::warn!` (the error may be logged;
it never goes into packet text) and the compile continues without content hits. Push the warning **at most once per compile** (a
`content_failed` flag; the closure runs 1 + `terms.words.len()` times); after the first failure skip the remaining coverage calls.
Plumbing: add `warnings` to the `let Self { .. } = self;` destructure in `search_hits` (`Compile.warnings` already reaches
`ContextPacket.warnings`). Touches no port and no fake; existing tests are unaffected except any that asserted silent loss.

**(3) Cancellation.** Yes, propagate, same as symbol search: on `Err(BackendError::Cancelled)` *or* `cancel.is_cancelled()` after any
error, return `Err(AppError::Backend("cancelled".into()))` (the existing form at the top of the term loop). Decide on the kind/token,
never by string-matching the message.

**(4) Wording** (exact, one line, no interpolation):
`content search failed; this packet has no content matches — retry, or run \`barnhouse doctor\``

**Tests that must prove it:** (a) fake `search_text` → `BackendError::Backend(..)`: warning present exactly once, symbol/file hits
intact; (b) `Cancelled`: compile returns the cancellation error; (c) no backend supports `TextSearch`: no warning; (d) `InvalidRequest`
on a single coverage term: no warning, main content hits kept; (e) happy path byte-identical to a fixture captured on `main` before
the change. Benefit to agents is unmeasured; this is a correctness fix.
