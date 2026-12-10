# 37f — Session primer (on hold until 37d shows a signal)

Do not start unless the orchestrator says 37d's replay showed a signal.

## Idea

At `SessionStart`, a short, stable list (≤ 15 lines, ≤ ~300 tokens) of the
workspace's most-used files and most-delivered memories (titles + ids),
from 37c/37d's counts. Stable across sessions of a day so prompt caching
holds; opt-in `[context] session_primer = false`.

## Where things would go

- SessionStart handling: `crates/barnhouse-application/src/agent.rs:818-830`
  (`SessionStarted`, `ContextInjected`), delivery via
  `crates/barnhouse-application/src/edit_context.rs` (`deliver`, `Moment`).
- Untrusted text (titles, paths) must go through `one_line`
  (`edit_context.rs`).

## Measurement

Tokens added per session (certain cost) vs the 37d replay's hit rate of the
listed files in the following tool calls. No benefit claimed without a live
A/B.
