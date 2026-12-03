# Terminal interfaces

Two interactive ways to look at a workspace, both local and model-free
([ADR 0011](../decisions/0011-workspace-map-and-terminal-interfaces.md)).
They act as you, the local human, like the CLI: you can approve or reject
memories that agents proposed. Everything else they do is read-only, apart
from compiling context packets.

## `barnhouse ui` — dashboard

Full-screen; needs an interactive terminal (use `barnhouse map --json` or
`barnhouse shell` in scripts).

| View | Shows | Keys |
|---|---|---|
| `1` Overview | Workspace and schema, each repository's branch, head, uncommitted changes, index freshness, files and symbols; knowledge backends; memory and task counts; links between repositories; recent agent sessions | — |
| `2` Map | Links between repositories (package imports, HTTP calls); the selected link's evidence and the repository list | `↑` `↓` select |
| `3` Explore | Symbol search results; the selected symbol's dependencies | `/` search · `Enter` trace outgoing · `i` trace incoming |
| `4` Memory | Proposals awaiting approval (count in the tab title), or approved memories; the selected memory with sources and history | `a` then `y` approve · `x` reject (asks for a reason) · `t` proposals ↔ approved |
| `5` Tasks | Open tasks (`*` focused); the selected task's recovery brief | `↑` `↓` select |
| `6` Context | Recent context packets, compiled by you or by agents; the selected packet's items with scores and reasons | `↑` `↓` select · `/` describe a task, `Enter` compile |
| `7` Activity | Live timeline of agent work, newest first: MCP tool calls, context given at session start, files read and edited, searches and commands. The selected entry in full; for a call that produced a packet, every item the agent was given and why | `↑` `↓` select · `p` pause or resume live updates |
| `8` Graph | The neighbourhood of a file or symbol, two steps each way: what uses it and what it uses. Open it with `g` on an Explore result; without one, the repository graph | `↑` `↓` select a neighbour · `Enter` re-centre on it · `Backspace` back |

Everywhere: `1`–`8`, `Tab`/`Shift-Tab` or `←`/`→` switch views · `↑`/`↓`
(`k`/`j`) select · `PgUp`/`PgDn` scroll the right pane · `r` reload ·
`q`, `Esc` or `Ctrl-C` quit. While typing: `Enter` submits, `Esc` cancels.

Data is loaded when the dashboard opens; press `r` after indexing to see new
state. The Activity view (and the activity on the Overview) updates by
itself about once a second while the dashboard is open.

Labels in the timeline: `start` / `end` a session, `given` context Barnhouse
added at session start, `call` a Barnhouse MCP tool call, `read` / `edit` a
file, `used` another tool (search or shell command; never its pattern or
command text). Times are UTC.

## `barnhouse shell` — prompt

Type commands and read the results inline. Plain text without a slash
searches symbols. `Tab` completes commands; `Ctrl-C` clears the line;
`Ctrl-D` or `/quit` leaves. History lasts for the session only and is never
written to disk.

| Command | Does |
|---|---|
| `/overview` | Workspace, repositories, index freshness, backends |
| `/map [--evidence]` | Repositories and the links between them |
| `/link <from> <to>` | Evidence for the links from one repository to another |
| `/search <text>` · `/files <text>` | Search symbols · file paths |
| `/trace <target> [in\|out\|both]` · `/impact <target>` | Dependencies · dependents (`repo:path`, `repo:path#Symbol`) |
| `/memories [pending\|approved\|all]` · `/memory <id>` | List memories · show one with sources and history |
| `/approve <id> [reason]` · `/reject <id> <reason>` | Decide a proposal |
| `/tasks` · `/task [id]` · `/recover [id]` | Open tasks · a task's checkpoints and changed files · its recovery brief |
| `/sessions` | Agent sessions reported by hooks or `events ingest` |
| `/activity [n]` | The last `n` (default 30) timeline entries, oldest first |
| `/packets` · `/packet <id>` | Recent context packets · what one handed over, item by item, and why |
| `/context <task>` · `/explain <packet>` | Compile a context packet · explain one (same as `/packet`) |
| `/ui` | Open the dashboard (returns to the prompt when you quit it) |
| `/clear` · `/help` · `/quit` | Clear the screen · list commands · leave |

With piped input the shell runs one command per line, without a prompt or
colours, and stops at `/quit`:

```sh
printf '/map\n/memories pending\n' | barnhouse shell
```
