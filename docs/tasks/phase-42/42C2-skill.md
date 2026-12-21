# 42C2 — A Barnhouse skill, installed by `setup --skill`

Model: **Sonnet** (`implementer`) builds; **Opus** (`architect`) reviews the skill text before merge. Size S. Depends on 42C1.
Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why
The Phase 27 pilot saw agents not calling Barnhouse at all. Two mechanisms put Barnhouse in front of the agent:
- **The rules block (`setup --instructions`) costs context in every session**, used or not.
- **A skill costs only its name and description up front**; the body loads when the agent decides it is relevant.

Both Claude Code and OpenCode load skills, and OpenCode also reads `.claude/skills/` (OpenCode docs, Skills → Discovery, read 2026-12-19).
So **one `SKILL.md` under `.claude/skills/barnhouse/` serves both.** The benefit is **unmeasured**: say so everywhere.

## Premise check (first)
1. Re-read the current Claude Code skills docs and https://opencode.ai/docs/skills/. Confirm:
   - the frontmatter fields (`name`, `description`)
   - the project and user locations (`.claude/skills/<id>/SKILL.md`, `~/.claude/skills/<id>/SKILL.md`)
   - that OpenCode reads them

   Report the dates you read them.
2. Read the rules block text (`crates/barnhouse-application/src/setup_instructions.rs`) and the MCP server instructions
   (`grep -n "instructions" crates/barnhouse-mcp/src/server.rs`). The skill must not contradict either.

## Task
1. Add the skill text as an asset (`crates/barnhouse-claude-code/assets/skill/SKILL.md`, `include_str!`):
   - **Description:** at most 300 characters. Say *when* to use it: starting a task in an unfamiliar area, before editing a file, finding
     callers/impact, recovering after compaction.
   - **Body:** at most 60 lines. Give the MCP tool to call for each situation, with one example call each. Say that the CLI equivalents exist
     when MCP is not connected.
2. `setup <agent> --skill` (Claude Code and OpenCode only; other agents → error with a hint):
   - Write `.claude/skills/barnhouse/SKILL.md` (project) or `~/.claude/skills/barnhouse/SKILL.md` (user).
   - Support `--remove` and `--dry-run`.
   - Never overwrite a `SKILL.md` that differs from the last one Barnhouse wrote, unless `--force`. Detect "ours" by a marker comment in
     the file.
3. `doctor`: if the skill file exists and differs from the shipped text, warn "skill outdated: run `barnhouse setup <agent> --skill`".

## Correctness bar
- Tests:
  - write
  - idempotent rewrite
  - refuse to overwrite a user-edited file
  - `--force`
  - `--remove`
  - the user-scope path
  - the doctor warning
  - an unsupported agent
- A test caps the description length (≤ 300 characters) and the body length (≤ 60 lines).

## Review
Before merge, the orchestrator sends the skill text to the `architect` with the question: "Does this text make an agent call Barnhouse at
the right moments without contradicting the rules block or the server instructions?" Apply its text edits.

## Done when
Gate green; `changelog.d/42C2.md` (Added: "`setup --skill` installs a Barnhouse skill for Claude Code and OpenCode"); board row `committed`.

## Architect review of the skill text (2026-12-21)

**Verdict: approve with these exact changes** (four line edits in `crates/barnhouse-claude-code/assets/skill/SKILL.md`; the line count does not change: 40 body lines, under the 60-line cap; the description is unchanged at 244 characters).

Checked against the code (not the docs alone):
- MCP arguments are all valid today: `ContextCompileArgs` has `task: String` and `token_budget: Option<u32>`. `FileContextArgs.path` accepts "`repo:path` or an absolute path". `TraceToolArgs.targets` is a list; `TraceDirection` is `outgoing|incoming|both|impact`. `SearchArgs.query` is fine. `TaskRefArgs` takes `{}`. `TaskCheckpointArgs` has `summary` and `next_steps: Vec<String>`. All of them use `deny_unknown_fields` and the examples add no extra keys.
- Every CLI line parses: `context compile <task…> --budget`, `context file <path>`, `impact <targets…>`, `search <query…>`, `task recover [id]`, `task checkpoint [id] --summary --next` (repeatable).
- Consistency: the triggers and wording match `AGENT_RULES` (`crates/barnhouse-mcp/src/rules.rs`) and `INSTRUCTIONS` (`crates/barnhouse-mcp/src/server.rs`), with no contradictions. The skill repeats them on purpose because it loads only on demand and adds the example calls and the CLI fallbacks. "Nothing here modifies source files, Git state or configuration" matches the server text and stays true for `context_compile`, which is `ReadStoring` (readOnlyHint true since 42C5).

Why each change:
1. `{}` for `task_recover`/`task_checkpoint` fails with NotFound when no task is focused. `agent.rs` returns "no task is focused; give a task id or start one", and `agent_tests.rs` `task_lifecycle_and_focus` covers it. The skill should say so up front, so the agent does not read the failure as "Barnhouse is broken".
2. "Only a human can approve a memory" is false for an agent that has a shell: `barnhouse memory approve` and `memory propose --approve` exist in `cli.rs`. Turn it into an instruction, and also discourage proposing by reflex.
3. "not ground truth" is honest but does not mention staleness, which is the real risk. Name it.
4. The trace section is headed "Who calls or imports X" but shows only `impact`. Add `incoming`.

Exact replacements:

Replace
```
`barnhouse_trace` follows the call and import graph across repositories (comments and strings do not count).
```
with
```
`barnhouse_trace` follows the call and import graph across repositories (comments and strings do not count); `"direction": "incoming"` gives direct callers and importers, `"impact"` everything that depends on X.
```

Replace
```
`barnhouse_task_recover` returns the latest checkpoint, files changed since, and Git drift.
```
with
```
`barnhouse_task_recover` returns the latest checkpoint, files changed since, and Git drift. It and `barnhouse_task_checkpoint` act on the focused task; with none, pass `task_id` or start a task first.
```

Replace
```
`barnhouse_task_checkpoint` saves progress and next steps; `barnhouse_memory_propose` proposes what was learned.
Only a human can approve a memory.
```
with
```
`barnhouse_task_checkpoint` saves progress and next steps. Use `barnhouse_memory_propose` only for a durable decision, constraint or bug you can cite sources for.
Only a human approves a memory: never run `memory approve` or `--approve` yourself.
```

Replace
```
Results are evidence from an index, not ground truth: verify against the files before relying on one.
```
with
```
Results come from the last index and can be stale or incomplete: read the files before relying on one.
```

The approval line leaves out the program name on purpose. The test `skill_text_fits_its_limits` rejects any line containing `` `barnhouse `` (a backtick followed by `barnhouse `), because the CLI must always go through `{{cli}}`.

Uncertain: whether the skill makes agents call Barnhouse more often is unmeasured, and so is whether it picks the right moments. The 300-character description gives good triggers, but skill selection has not been observed in a live session.
