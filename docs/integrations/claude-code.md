# Claude Code hooks (optional)

Barnhouse can follow Claude Code sessions through
[hooks](https://code.claude.com/docs/en/hooks), so work survives context
compaction, `/clear`, restarts and new sessions. Hooks are optional and
independent of the [MCP server](../api/MCP_TOOLS.md); use either or both.

## What it does

| Hook | Barnhouse |
|---|---|
| `PreToolUse` for `Write`, `Edit`, `MultiEdit`, `NotebookEdit` | Adds **approved memories that cite the file** or its symbols (decisions, constraints, known bugs) before the edit; at most 2,500 characters. Never allows, denies or asks: the permission flow is unchanged ([ADR 0016](../decisions/0016-edit-time-context.md)) |
| `SessionStart` (startup, resume, clear, compact, fork) | Records the session. With no task focused, prints a two-line orientation (how many repositories Barnhouse indexes, which are not yet indexed, and the MCP tool names; about 60 `o200k_base` tokens once per session; off with `[context] session_orientation = false`). If a task is focused, adds its **recovery brief** to the session context: latest checkpoint and next steps, files changed since, how the repositories moved, task memories. At most 9,000 characters (Claude Code caps hook context at 10,000). After `compact`, memories given earlier in the session are given again at the next edit (ADR 0024) |
| `PostToolUse` for `Write`, `Edit`, `MultiEdit`, `NotebookEdit` | Records the file path, attributed to the focused task, re-indexes the file, and adds **what depends on it**: importers, callers of the symbols whose definition changed, HTTP clients of its routes, and imports and calls still naming a removed or renamed definition (matched by name, marked inferred), one line per directory; at most 3,000 characters. After 12 files in a session, a count and `barnhouse impact <file>` instead of the list (ADR 0028). Paths outside registered repositories are ignored |
| `PreCompact` (manual, auto) | Prints, as instructions for the compaction summary, the Barnhouse references of the session to keep by id: its task, approved memories given, context packets compiled, files edited (nothing for a session Barnhouse has not seen). Each can be fetched again after compaction (`barnhouse_task_recover`, `barnhouse_memory_get`, `barnhouse_context_explain`). Read-only (ADR 0031) |
| `PostToolUse` for `Read` (in the background, as for the next two) | Adds the file path to the [activity timeline](../decisions/0012-agent-activity.md) (never its contents) |
| `PostToolUse` for `Grep`, `Glob` | Adds the directory searched to the timeline (never the pattern) |
| `PostToolUse` for `Bash` | Records that a command ran (never the command text) |
| `SessionEnd` | Marks the session ended |
| `Stop` (**only with `context.session_end_nudge = true`**) | Once per session that changed files, asks Claude to checkpoint and propose memories (through the Barnhouse MCP tools) before finishing. Never while Claude is already continuing because of a Stop hook; never reads the last message or transcript ([ADR 0018](../decisions/0018-knowledge-capture.md)) |
| `UserPromptSubmit` (**only with `context.prompt_time = true`**) | Adds approved memories and code matching the prompt; at most 4,000 characters. The prompt is used in memory only and never stored or logged |

MCP tool calls are tied to the session too: the SessionStart hook records
the Claude Code process, and the Barnhouse MCP server it starts attributes
its calls (and memory proposals) to that session
([ADR 0022](../decisions/0022-graph-view-and-session-attribution.md); Unix;
not yet checked in a live session).

Each piece of context is given once per session unless it changed, and every
delivery appears on the activity timeline. A subagent has its own
conversation: Claude Code names it in hook input (`agent_id`), and the parent
and each subagent are given a piece of context once each (a subagent's
session therefore uses more context tokens by design). Hook input without
`agent_id` is the main agent ([ADR 0060](../decisions/0060-subagent-aware-deliveries.md)). Turn the edit context off with
`edit_time = false` under `[context]` in `.barnhouse/config.toml`; turn prompt
context on with `prompt_time = true` there, then re-run `barnhouse hooks
claude-code settings` (it adds the `UserPromptSubmit` hook only then). The
same goes for `session_end_nudge = true` and the `Stop` hook.

Unless prompt context is on, it never reads prompts. It never reads
transcripts (`transcript_path`), tool output, file contents, search patterns
or command text, and stores none of them. Watch
the timeline live in `barnhouse ui` (view `7`) or with
`barnhouse activity --follow`. It never blocks Claude Code: the command
always exits 0 and reports problems on stderr.

## Setup

1. Register repositories and create a task to focus work on:

   ```sh
   barnhouse task create "Add pagination to the users API" --repo api --start
   ```

2. Let Barnhouse add the MCP server and hooks: `barnhouse setup claude-code`
   shows the exact change to `.mcp.json` and `.claude/settings.json`, writes
   only after you confirm, keeps a backup, and `--remove` undoes it
   (`--scope local` or `user` for the other settings files). Or do it by
   hand: print the hook settings (nothing is written):

   ```sh
   barnhouse hooks claude-code settings
   ```

   The output uses the exec form (`command` + `args`), so no shell is
   involved, and pins `--workspace` to the workspace it was run in:

   ```json
   {
     "hooks": {
       "SessionStart": [{ "hooks": [{ "type": "command", "command": "/usr/local/bin/barnhouse",
         "args": ["hooks", "claude-code", "run", "--workspace", "/path/to/workspace"], "timeout": 15 }] }],
       "PreToolUse": [{ "matcher": "Write|Edit|MultiEdit|NotebookEdit", "hooks": [{ "…": "same handler", "timeout": 10 }] }],
       "PostToolUse": [
         { "matcher": "Write|Edit|MultiEdit|NotebookEdit", "hooks": [{ "…": "same handler", "timeout": 10 }] },
         { "matcher": "Read|Grep|Glob|Bash", "hooks": [{ "…": "same handler", "timeout": 10, "async": true }] }
       ],
       "SessionEnd": [{ "hooks": [{ "…": "same handler", "timeout": 5 }] }],
       "PreCompact": [{ "hooks": [{ "…": "same handler", "timeout": 10 }] }]
     }
   }
   ```

3. Merge it yourself into a Claude Code settings file: `~/.claude/settings.json`
   (all projects), `.claude/settings.json` (shared with the project) or
   `.claude/settings.local.json` (yours only). Claude Code holds hooks back
   until the folder is trusted.

## Skill (optional)

`barnhouse setup claude-code --skill` writes `.claude/skills/barnhouse/SKILL.md` (project) or `~/.claude/skills/barnhouse/SKILL.md`
(`--scope user`). Claude Code loads it on demand (it also picks up edits during a session; `/reload-skills` if a new one does not appear). A skill costs only its name and description in every session; the body loads when the agent finds it relevant,
unlike the instructions block, which is always in context. **Whether it makes agents call Barnhouse more or work better is unmeasured.**
The text names one MCP tool per situation (a new task, before an edit, callers and impact, definitions, recovery after compaction,
checkpoints) with an example call, and the CLI equivalent for when the MCP server is not connected. The CLI lines are pinned with
`--workspace <root>` and the program path, also at user scope (ADR 0073): nothing in it finds a workspace from the working directory.

The file carries a marker line with a hash of its text. Setup rewrites an unedited file of its own (a newer text, another program or
workspace) without asking for more than the usual confirmation, but refuses a `SKILL.md` that Barnhouse did not write or that you edited,
unless you pass `--force` (the previous contents are backed up first). `--skill --remove` deletes it (and its directory when empty);
a plain `--remove` deletes it only when unedited. Only claude-code and opencode have `--skill`; there is no local scope.
`barnhouse doctor` warns "skill outdated: run `barnhouse setup claude-code --skill`" when the file differs from what setup would write now.

## Instructions block (optional)

`barnhouse setup claude-code --instructions` also writes a short "when to use
Barnhouse" block (about 900 characters: who-calls and impact questions go to
`barnhouse_trace`, `barnhouse_file_context` before editing a file,
`barnhouse_context_compile` for a new task, `barnhouse_search` for
definitions) into `CLAUDE.md`. It is off unless you pass the flag, and it shows
the diff and asks like the rest of setup (`--dry-run` shows it only). The text
is the same as the MCP server's instructions
(`crates/barnhouse-mcp/src/rules.rs`; a test keeps the tool names aligned).

| Agent | Project scope (workspace root) | User scope |
|---|---|---|
| `claude-code` | `CLAUDE.md` (`--scope local`: `CLAUDE.local.md`) | `~/.claude/CLAUDE.md` |
| `codex` | `AGENTS.md` | `~/.codex/AGENTS.md` |
| `gemini` | `GEMINI.md` | `~/.gemini/GEMINI.md` |
| `cursor` | `.cursor/rules/barnhouse.mdc` (front matter `alwaysApply: true`) | none: Cursor keeps user rules in its settings |

The block sits between `<!-- barnhouse:begin … -->` and
`<!-- barnhouse:end -->` lines. Setup never edits text outside them, replaces
the block (after showing the diff) when its text changed, says "already
present" when it is current, refuses files over 4 MiB or with unbalanced or
repeated markers, and backs the file up to `.barnhouse/backups/setup/`.
`setup <agent> --remove` removes the block (and the file, when it held only
what setup wrote, such as the Cursor rule); without `--instructions` it
silently skips a rules file it cannot read.

Things to know: Claude Code reads a project's `AGENTS.md` only when no
`CLAUDE.md` exists, so creating one hides it (setup notes this; `@AGENTS.md`
inside the new file keeps both). Codex prefers `AGENTS.override.md` over
`AGENTS.md` in a directory, and reads `CODEX_HOME` instead of `~/.codex` when
set; setup writes to `~/.codex`. Codex project files are found from the Git
root down, so run setup in a workspace that is the Git root, or move the
file. Claude Code, Codex and Gemini treat the text as context, not as enforced
configuration. Whether the block changes what agents do is not measured.

To give the agent Barnhouse's MCP tools as well, add the server to the
project's `.mcp.json` (see [MCP_TOOLS.md](../api/MCP_TOOLS.md)). Claude Code
ignores `permissions.allow` in a project's `.claude/settings.json` until the
folder is trusted: accept the trust dialog once in an interactive session,
or pass `--allowedTools mcp__barnhouse` to headless `claude -p` runs.
Hooks themselves ran in an untrusted folder with `claude -p`.

If your Claude Code version does not support exec-form `args`, use a single
`command` string instead, quoting the workspace path:
`"/usr/local/bin/barnhouse hooks claude-code run --workspace '/path/to/workspace'"`.

A hook run without `--workspace` (and without `BARNHOUSE_WORKSPACE`) that finds no workspace from the session's `cwd` exits 0 silently
([ADR 0073](../decisions/0073-user-scope-stays-pinned.md)); a pinned workspace that fails to open still prints `barnhouse hook: …` on stderr. The same silence applies to a workspace it finds that you do not own or have not trusted (`barnhouse workspace trust`, [ADR 0075](../decisions/0075-workspace-trust.md)): nothing of it is read or run.

**Background hooks:** reads, searches and commands are only recorded, so
their hook has `async: true` and Claude Code does not wait for it
([ADR 0042](../decisions/0042-background-activity-hooks.md)). The last of
them can be lost at the end of a `claude -p` run. Use Claude Code 2.1.119 or
later; which version introduced `async` is not documented.

**Upgrading from an earlier Barnhouse:** older settings keep working. Run
`barnhouse setup claude-code` again (or replace the `PostToolUse` and
`PreToolUse` entries with the printed ones) to record reads and searches
without waiting and to get context before edits.

**Upgrading from 0.1.0 to 0.2.0** (full guide: [upgrading](../guides/upgrading.md)):

1. Install the new binary and, with no agent running, run `barnhouse index`
   once. It backs up and migrates the database (the backup is a copy the
   size of the database), then records which files Git can vouch for, so
   queries stop comparing every file with the working tree.
2. Run `barnhouse setup claude-code` again (with the same `--scope`) and
   accept the diff: read, search and command hooks become `async`.
   `barnhouse doctor` reports hooks that are out of date. Use Claude Code
   2.1.119 or later.
3. The 11 MCP tool names merged in 0.1.0 are gone: change
   `permissions.allow` entries and scripts to `mcp__barnhouse__barnhouse_status`,
   `…_search`, `…_trace` and `…_task_update` (see
   [MCP_TOOLS.md](../api/MCP_TOOLS.md#removed-names)).
4. Packets are shorter and ordered differently by default; see the
   [changelog](../../CHANGELOG.md) upgrade notes for the opt-outs and for
   rolling back.

## Working with it

```sh
barnhouse task checkpoint --summary "Route accepts ?page; cursor encoding done" \
  --next "Add tests for the last page" --next "Update the API docs"
barnhouse task recover          # the brief Claude Code would get
barnhouse task show             # checkpoints, sessions, changed files
barnhouse session list --active
barnhouse ui                    # Overview lists sessions; Tasks shows each brief
barnhouse task update <id> --status done --outcome "Merged in #42"
```

Agents can do the same through MCP (`barnhouse_task_checkpoint`,
`barnhouse_task_recover`, …). Checkpoints are written by you or the agent;
Barnhouse never summarizes transcripts.

### Slash commands (MCP prompts)

The MCP server offers four prompts that Claude Code lists as slash
commands. Type one to bring Barnhouse in without waiting for the agent to
choose a tool:

| Command | Argument | Asks the agent to |
|---|---|---|
| `/mcp__barnhouse__recover` | — | call `barnhouse_task_recover` and continue from its brief |
| `/mcp__barnhouse__checkpoint` | `note` (optional) | call `barnhouse_task_checkpoint` |
| `/mcp__barnhouse__start-task` | `task` | call `barnhouse_context_compile`, then read the packet before editing |
| `/mcp__barnhouse__before-edit` | `path` | call `barnhouse_file_context` and respect its memories |

See [MCP_TOOLS.md](../api/MCP_TOOLS.md#prompts) and
[ADR 0072](../decisions/0072-mcp-prompts.md).

## Limits

- One focused task per workspace; work is attributed to the task focused
  when it is reported.
- Only file writes made through Claude Code's file tools are seen; changes
  made by shell commands show up in the brief's Git state, not as file
  entries.
- Verified against the hooks reference on 2026-11-30 and run live on
  2026-11-30 with Claude Code 2.1.331 (headless `claude -p`, project-level
  settings): the brief was injected at session start, an `Edit` was
  recorded, `SessionEnd` closed the session, and MCP checkpoints and
  memory proposals were attributed to `agent:claude-code`. Interactive
  sessions were not tested.
