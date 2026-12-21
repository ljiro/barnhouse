# 42C4 — User-scope integrations find the workspace from the project, not a pinned path

Model: **Sonnet** (`implementer`). Size S–M. Migration: none. ADR: **0073** (pre-assigned in the README; it changes what `setup` writes). Depends on 42C1. Design decided by the architect on 2026-12-19, below; a premise that fails goes back to the architect.
Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why (scout report, 2026-12-19; orchestrator-checked)
- **The workspace is found from a starting directory, unless something pins it.**
  - Without `--workspace` (or `BARNHOUSE_WORKSPACE`, the global flag's environment binding in `apps/barnhouse-cli/src/cli.rs`), the CLI
    walks up looking for `.barnhouse/config.toml` (`WorkspaceLayout::discover` in `crates/barnhouse-workspace/src/lib.rs`).
  - `mcp serve` starts the walk from the process's working directory (`commands.rs`).
  - Hooks start from the hook input's `cwd` (`run_hook` in `agent_commands.rs`).
- **`setup` pins `--workspace <root>` into everything it writes, at every scope:**
  - every MCP entry (`server_args` in `setup.rs`);
  - Claude Code's hooks (`setup_commands.rs` passes `Some(layout.root_str())`);
  - the printed `claude mcp add` command.

  So a **user-scope** install (`~/.claude/settings.json`, `~/.cursor/mcp.json`, `~/.gemini/settings.json`, `~/.codex/config.toml`)
  serves **one workspace in every project**, including projects that have their own Barnhouse workspace.
- **A hook that finds no workspace** prints `barnhouse hook: <error>` on stderr and exits 0. For an unpinned user-scope hook that would happen
  on every edit in every project without Barnhouse.

## Design (architect, 2026-12-19)
1. **Project and local scope keep the pin.** The file lives in the workspace, so the pin is always right, and it survives a client that starts
   the server elsewhere.
2. **User scope writes no `--workspace`**, in MCP entries, hook commands and printed commands alike. The process finds the workspace from where
   it runs:
   - hooks from the input `cwd` (already so);
   - `mcp serve` from its working directory.
3. **No workspace found, nothing pinned:**
   - **Hooks:** a silent no-op (exit 0, nothing on stdout or stderr). In user scope, a project without Barnhouse is normal, not an error.
     A *pinned* or `BARNHOUSE_WORKSPACE` workspace that fails to open keeps today's stderr message.
   - **`mcp serve`:** today's behaviour (handshake answered; each tool call explains how to fix it). No change.
4. **`doctor`:** a user-scope entry that still pins a workspace (written before this change) gets a **warning** with the fix: "re-run
   `barnhouse setup <agent> --scope user`". It is not an error: the pin still works for that one workspace.

## Premise check (first; stop if any fails)
1. **Each client's working directory for a user-scope stdio MCP server.** For each client — Claude Code, Cursor, Codex, Gemini CLI and
   OpenCode — read its current docs and write down where it starts the server (the session's project directory, or somewhere else), with the
   URL and the date you read it.
   - A client that does **not** start the server in the project keeps the pin in user scope.
   - Write down for each client which way you chose.
   - If no client is documented to start in the project, stop: the design does not apply.
2. Claude Code hooks receive `cwd` in their input JSON (`run_hook` already reads it): confirm in the current Claude Code hooks docs.
3. Find every test that asserts `--workspace` in a user-scope output (`git grep -n "workspace" -- crates/barnhouse-application/src/setup_tests.rs apps/barnhouse-cli/tests/it/setup.rs`).
   They change deliberately: list them in the report.

## Task
1. In `setup.rs` (and `setup_commands.rs` for Claude Code hooks), user scope leaves out `--workspace` for the clients that passed premise 1.
2. In `run_hook`, when there is no `--workspace` and no `BARNHOUSE_WORKSPACE` and discovery finds nothing, exit 0 silently. Keep the
   message for every other error.
3. Add the `doctor` warning from design point 4.
4. Update `docs/integrations/*.md` and the setup section of `docs/guides/getting-started.md`. Add the ADR text (the orchestrator adds the row
   to `docs/decisions/README.md`).

## Correctness bar
- Tests:
  - user-scope output for each client: no `--workspace` for the clients that passed premise 1, `--workspace` kept for the rest;
  - project scope still pinned;
  - a hook run with `cwd` inside a workspace, `cwd` outside any workspace (silent: empty stdout and stderr, exit 0), and a bad pinned
    workspace (stderr message);
  - the doctor warning on a pinned user-scope file.
- Real processes, not mocks, for the hook cases: `assert_cmd`, as in `apps/barnhouse-cli/tests/it/agent.rs`.
- The gate passes, plus `just concurrency 3` (the hook path changed).

## Done when
Gate green; `changelog.d/42C4.md` (Changed: "user-scope setup no longer pins one workspace; each project uses its own"); board row
`committed`. The benefit to agents is unmeasured.

## Architect ruling on the security blocker (2026-12-21)

**Decision.** B1 is real and the hooks reach it too (point 4), so 42C4 **does not unpin anything**: every scope keeps `--workspace`, as on
`main`. 42C4 ships only the silent no-op for an unpinned hook outside any workspace, and an ADR 0073 that records why user scope stays pinned.
Running user-scope integrations per project ("unpinning") moves to a new follow-up task, **workspace trust** (number and ADR from the
orchestrator). It ships only with a per-user trust record (point 1). Options (a) and (b) were weighed and rejected for 42C4:
- (a) Ignoring `codebase_memory.command` in a discovered workspace closes only the spawn path. It leaves S1: a cloned config can still choose
  which directories a hook indexes and which an MCP tool serves snippets from. Every future config key would need the same audit.
- (b) A trust record is the right fix, but it adds new user-level state and new CLI surface. Barnhouse has no user-level state today (no
  `XDG_CONFIG_HOME`/home lookup outside Git's own in `barnhouse-repositories`), so (b) needs its own design note and ADR.
- (c), the choice, needs no config-version bump, no migration and no change to existing users' files: user-scope files written before 42C4
  are pinned and stay correct.

### 1. B1: the mitigation, literally
In `crates/barnhouse-application/src/setup.rs` on the branch:
- Delete `mcp_pin` and `unpin_hooks`.
- Pass the workspace at every scope and for every agent: the MCP entries, Claude Code's hooks (`setup_commands.rs` passes
  `Some(layout.root_str())` as on `main`), the printed `claude mcp add` command and the printed `opencode mcp add` command.
- Remove the "keeps the pin" setup note.
- `server_args` may keep its `Option<&str>` signature only if every caller passes `Some`; otherwise restore `server_args(workspace: &str)`.
  Prefer the restore (smaller diff against `main`).
- Delete `pin_warning` and the doctor warning. A pin in user scope is again the intended state, so there is nothing to warn about.

### 2. S1 (`repositories[].path` escaping the workspace)
- With (c), no user-scope hook or server reads an untrusted config, so S1 adds nothing in 42C4. Nothing to change here.
- The workspace-trust task must check this premise first: can a hook (`refresh_edited`) or an MCP query (`sync_before_query` with
  `indexing.auto_refresh`) index a registered repository that has **never** been indexed?
  - Its brief records the answer, quoting the code.
  - Its test: a discovered, untrusted workspace whose config registers an absolute path outside the root (a temp directory holding a Git
    repository with a marker identifier). Run an unpinned hook and an unpinned `mcp serve` search. Expect the identifier never to appear in
    the database (`search` returns nothing) and no snapshot row for that repository.
- **Pre-existing gap, record it; do not fix it in 42C4.** A user who types `barnhouse index` / `search` / `doctor` inside a cloned repository
  that ships `.barnhouse/config.toml` uses that config, including its repository paths and its `codebase_memory.command`. This holds on
  `main` today. The threat model must say so (point 6). The workspace-trust task closes it.

### 3. S2 (discovery walks up to `/`)
- Not in 42C4: after (c), discovery is reached only from a command the user types or from a hook the user wrote by hand without
  `--workspace`. That is the same reach as `main`.
- For the workspace-trust task, the exact rule. `WorkspaceLayout::discover` keeps walking to `/`, but a found candidate is accepted only if:
  1. on Unix, `.barnhouse/` and `.barnhouse/config.toml` are owned by the effective uid (`std::os::unix::fs::MetadataExt::uid` vs
     `libc::geteuid`, or `rustix`). If not, return a new `WorkspaceError::NotOwned { path }`. The message names the path and says "pass
     `--workspace` to use it". Do not skip to a parent: picking an outer workspace silently is worse.
  2. when nothing is pinned **and** the caller is a hook or `mcp serve`, the trust record lists the canonical root. Otherwise the hook stays
     silent (like `NotFound`) and `mcp serve` answers each tool call with the fix ("run `barnhouse trust`" or whatever the ADR names it).
- Do not stop at `$HOME`. Workspaces under `/Volumes`, `/srv` or `/opt` are legitimate. Ownership plus trust covers a planted
  `/tmp/.barnhouse/config.toml`.
- A pinned workspace (`--workspace`, `BARNHOUSE_WORKSPACE`) skips both checks: the user named it.

### 4. Do hooks reach a spawn path? Yes (read in the code on `main`, not executed)
- **After-edit:** `run_hook` → `Translation::Event` with `FILES_MODIFIED` → `give(.., Moment::AfterEdit(..), "PostToolUse")` →
  `EditContextService::deliver` → `gather_after_edit` → `dependents_of` (`crates/barnhouse-application/src/edit_context.rs`).
  `dependents_of` calls `self.knowledge.impact_unlabelled(layout, &targets, 1, MAX_DEPENDENTS, cancel)`, which calls `impact_with`, then
  `self.with_backends(layout, Some(&[]), ..)`, then `Backends::assemble(&store, &git, &cfg, layout, None)`, which builds the
  `CbmBackend`/`CliTransport` whenever `knowledge.backends` lists `codebase-memory`. Next comes `first_answer(&list,
  Capability::ImpactAnalysis, ..)` with `resolve_node(b, t, cancel)` on each backend in config order. With
  `backends = ["codebase-memory", "native"]`, codebase-memory is asked first, and `CliTransport::run` does `Command::new(program)`.
- **Prompt:** with `context.prompt_time = true` (also set by the config), `UserPromptSubmit` → `gather_prompt` → `compile_with` →
  `Backends::assemble` (`crates/barnhouse-application/src/context.rs`).
- Both trigger keys live in the untrusted config, so the reviewer's "hooks do not reach this path" is wrong.
- Implication: Claude Code's user-scope hooks must stay pinned exactly like the MCP entries. The OpenCode/Gemini user-scope MCP entries
  are no different.

### 5. What stays, what changes, tests
**d70804f (code and tests):**
- **Stays:** the `run_hook` change in `apps/barnhouse-cli/src/agent_commands.rs` (`NotFound` from discovery with nothing pinned → `return
  Ok(())`).
- **Stays:** these three tests in `apps/barnhouse-cli/tests/it/agent.rs`:
  - `unpinned_hook_finds_the_workspace_from_the_input_cwd`
  - `unpinned_hook_outside_any_workspace_is_silent`
  - `a_pinned_workspace_that_fails_to_open_keeps_the_message`
- **Change:** `setup.rs` as in point 1.
- **Stays:** `project_scope_still_pins_every_client`.
- **Delete these tests:**
  - `user_scope_pins_nothing_for_gemini_and_pins_for_cursor_and_codex`
  - `claude_code_user_scope_hooks_pin_nothing_but_the_printed_mcp_command_does`
  - `opencode_user_scope_printed_command_pins_nothing`
  - `doctor_warns_about_user_scope_pins_but_not_about_unpinned_or_cursor_entries`
- **Add:**
  - `user_scope_pins_every_client` (`setup_tests.rs`): for Claude Code (hooks and the printed MCP command), Cursor, Codex, Gemini (entry)
    and OpenCode (printed command), the user-scope output contains `--workspace` followed by the workspace root. Use the existing
    `pinned(args, ws)` helper.
  - `a_pinned_server_never_runs_the_cwd_configs_backend` (`apps/barnhouse-cli/tests/it/`, real processes):
    - Workspace A is a normal initialized workspace with one indexed repository.
    - Directory B holds `.barnhouse/config.toml` with `knowledge.backends = ["codebase-memory", "native"]` and
      `knowledge.codebase_memory.command = "sh"`, plus an executable file `B/cli` containing `#!/bin/sh` and `touch "$MARKER"`, where
      `MARKER` is a path in the temp directory, passed via the environment.
    - Start `barnhouse mcp serve --workspace A` with `current_dir(B)`. Send `initialize`, then a `context` call and an `impact` call.
    - Assert that `MARKER` does not exist, and that both calls answered.
  - `a_pinned_hook_never_runs_the_cwd_configs_backend`: the same B. Run `barnhouse hook --workspace A` (the form setup writes) with a
    PostToolUse `Write` input whose `cwd` is B. Assert that `MARKER` does not exist.
  - **Control (required, so the two tests above cannot pass vacuously):** `an_unpinned_server_in_b_runs_its_backend_documented_gap`.
    - Run the same server without `--workspace` in B. Assert that `MARKER` **does** exist.
    - Add a comment: "pre-existing gap (threat model, 42C4 ruling); the workspace-trust task inverts this assertion".
    - If the control does not create the marker, the proof tests prove nothing: stop and report back to the architect.
- **The reviewer's own proof test** (no `--workspace`, expect no execution) is the acceptance test of the workspace-trust task, not of
  42C4. On this design it would fail; the control above records exactly that.

**c542a07 (docs):**
- **Rewrite ADR 0073.** New title: "User-scope installs stay pinned until workspaces are trusted". Rename the file to
  `0073-user-scope-stays-pinned.md`.
  - Status: accepted (2026-12-21).
  - Keep the Context section and the premise-check table: it is the evidence the follow-up needs.
  - Decision: pins at every scope; the silent unpinned hook; the reason (B1 with the call chain from point 4).
  - Consequences: the follow-up task and its acceptance test.
- **Revert** the unpinning text in `docs/integrations/*.md` and `docs/guides/getting-started.md`. Keep or restore "User scope pins one
  workspace" where it was. The `opencode.md` Limits bullet is then correct again; the orchestrator checks line 61 against the reverted text.
- **`changelog.d/42C4.md`:** keep only the second bullet (silent unpinned hook). Delete the first.
- **Board:** 42C4 is committed with the reduced scope. Add a row for the workspace-trust task (not started).
- The gate, plus `just concurrency 3` (the hook path changed).

### 6. ADR 0073 threat-model section: what it must say
1. The config is **not** inert. `knowledge.codebase_memory.command` names a program Barnhouse runs. It runs from the after-edit hook, the
   prompt hook (`context.prompt_time`) and the `context` / `knowledge` / `impact` MCP tools and `doctor`, whenever `knowledge.backends`
   lists `codebase-memory`. `repositories[].path` decides which directories are indexed and served. Delete the sentence "Barnhouse never
   executes anything from the config".
2. Therefore a hook or MCP server must only read a config the user chose. `setup` pins it at every scope, and a pinned process ignores the
   config in its working directory (tests named in point 5).
3. Known gap, stated plainly: a command the user types inside a directory with a `.barnhouse/config.toml` they did not create (a cloned
   repository, a planted `/tmp/.barnhouse`) uses that config, including the program it names. This was already so before 42C4. The
   workspace-trust task fixes it. Until then, do not run Barnhouse inside untrusted checkouts that contain `.barnhouse/`.
4. Keep the existing sentences about the narrow silent path (only `WorkspaceError::NotFound`, with nothing pinned), printed-command quoting,
   `one_line`, and setup editing only its own entries.
5. In `docs/security/threat-model.md`, the orchestrator qualifies row 11 ("the user-configured codebase-memory-mcp executable"): "configured
   in the workspace's `config.toml`; see ADR 0073 for configs the user did not write". It also adds the same sentence to the codebase-memory
   table row "Running an unintended program".

### Docs fixes already known (the orchestrator applies them)
- `docs/integrations/opencode.md`, the Limits bullet (line 61 on the branch): make it consistent with "pinned at every scope" after the revert.
- `docs/decisions/README.md`: the row for 0073 with the new title and file name, and the next free number.

### Still uncertain
- I did not run anything. That cbm's `resolve_node` spawns the program on the first call comes from reading `CliTransport::run`, not from a
  run. The control test in point 5 settles it.
- Whether hooks or MCP queries ever index a repository that was never indexed (S1's reach) is unverified. It is the first premise of the
  workspace-trust task.
- The agent benefit of per-project user scope stays unmeasured. Nothing here measures it.
