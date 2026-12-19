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
