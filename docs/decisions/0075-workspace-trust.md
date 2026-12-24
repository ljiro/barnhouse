# ADR 0075: A workspace found from the working directory is used only if it is owned and trusted

- Status: accepted (2026-12-23; the user approved the design and answered its five questions the same day). 42C8a (trust core) is implemented;
  42C8b (opt-in unpinning of user scope) is implemented (2026-12-24). Windows has no owner check. Agent benefit: not applicable (a safety change); the cost of the
  unpinned hook is unmeasured.
- Date: 2026-12-23
- Phase: 42 (task 42C8; follows ADR 0073)

## Context

1. **A discovered config is not inert.** ADR 0073 (Threat model, point 1): `knowledge.codebase_memory.command` names a program Barnhouse runs,
   from the after-edit hook, the prompt hook (`context.prompt_time`), the `context` / `knowledge` / `impact` MCP tools and `doctor`, whenever
   `knowledge.backends` lists `codebase-memory`; `repositories[].path` decides which directories are indexed and served. The call chain is
   quoted in ADR 0073, Decision point 3.
2. **Discovery accepted any directory holding `.barnhouse/config.toml`** (`WorkspaceLayout::discover`), with no owner check and no record of
   which workspaces the user chose. It is used by `locate` (almost every command and `mcp serve`), `run_hook`, the Claude Code `settings`
   command and the first-run guide.
3. **The gap was recorded by passing tests** (`an_unpinned_server_in_b_runs_its_backend_documented_gap`, `an_unpinned_hook_in_b_runs_its_backend_documented_gap`)
   and by the threat-model row "Open until workspace trust (42C8)".
4. **ADR 0073's premise, answered from the code (premise P1 of the brief).** "Can a hook (`refresh_edited`) or an MCP query (`sync_before_query`)
   index a repository that was never indexed?" No: `drain` ends with "never indexed; run `barnhouse index`" and `sync_one` with "never indexed"
   when the database has no current snapshot. But that is not a defence: the database path comes from the same config, and a repository can
   ship `.barnhouse/state/barnhouse.db` with a current snapshot for an absolute path outside the root; both functions then re-walk it when the
   commit differs, and the MCP tools serve snippets read from that path. Opening the database is itself a write for an older schema:
   `OpenMode::ExistingOnly` applies pending migrations (after a pre-migration backup). After this ADR neither can happen for a workspace that is
   not trusted.

## Decision

1. **A per-user trust record** outside every workspace, `trusted-workspaces.toml` (format version 1), in this directory, in order:
   `$BARNHOUSE_CONFIG_DIR` (absolute, else an error); on Unix `$XDG_CONFIG_HOME/barnhouse` (when absolute) else `$HOME/.config/barnhouse`
   (macOS included, as XDG, not `~/Library`); on Windows `%APPDATA%\barnhouse`. No place available: nothing is trusted and the reason is
   reported. It lists canonical roots (`WorkspaceLayout::root_str`, compared byte for byte) with an informational `trusted_at`, sorted, without
   duplicates. It is never stored in `config.toml` or the database (both live in the workspace being judged), and
   `barnhouse_config::edit` / `lock_config` are not used for it.
2. **Resolution.** Without `--workspace` or `BARNHOUSE_WORKSPACE`, a discovered workspace is used only if it passes the owner check (Unix) **and**
   its canonical root is in the record. The check is one function (`WorkspaceLayout::discover_trusted`), used by every unpinned caller:
   typed commands (`locate`, answer A to the brief's Q1), `run_hook`, `mcp serve`, `hooks claude-code settings` and the first-run guide.
   `discover_owned` (owner check, no trust check) is used only by `workspace trust`, `config validate` and `config path`, which read a file or
   print a path and never open the database or run a program. A failing candidate is never replaced by an outer workspace. A pinned workspace
   skips both checks and never reads the record (so `setup`-written integrations are unchanged).
3. **The owner check** (Unix): with `symlink_metadata`, neither `<root>/.barnhouse` nor `<root>/.barnhouse/config.toml` may be a symbolic link;
   both must be owned by the effective uid (`rustix::process::geteuid`, no `unsafe`); neither may be writable by others. Group-writable passes
   (user-private-group systems). Under `sudo` user-owned workspaces fail, by design.
4. **What each caller does when the candidate fails:** a typed command exits **16** with kind `untrusted_workspace` and a fixed hint; the hook
   (`run_hook`) exits 0 and prints nothing (`tracing::debug!` only), like the no-workspace case of ADR 0073; `mcp serve` completes the handshake and
   answers every tool call with `untrusted_workspace` (text: the workspace is not trusted, ask the user to review its config and run
   `barnhouse workspace trust` or start the server with `--workspace`, **do not run the trust command yourself**; the tools are never touched);
   `hooks claude-code settings` treats it as "no workspace".
5. **Commands** (names as recommended in the brief): `barnhouse workspace trust [PATH] [--yes]`, `untrust [PATH]`, `trusted`.
   `trust` first requires an initialized workspace the user owns (no override), reads its config with the bounded reader (a config that does not
   validate is refused), prints a review (root, config path, every repository with its resolved path flagged when outside the workspace, the
   codebase-memory program when it is a backend, the prompt hook), and asks; without a terminal it needs `--yes`. `untrust` asks nothing and
   works for a root that no longer exists. `init` trusts the workspace it just created or resumed (Q2); a failure to record it is a warning, never
   a failed `init`, and an already initialized directory (`AlreadyInitialized`) records nothing. **Trust goes to the directory `init` acted on**
   (`WorkspaceLayout::open_existing` of the path it was given), never to a root read back from the database: a resumed `init` reuses a database that
   may name another root. A resumed `init` still trusts (the user's answer to Q2 says "new or resumed") and adds a warning that the database was
   reused as it is, with the way out. Trust governs `config.toml`, which a resumed `init` writes fresh (no repositories, no backends); it never
   vouched for the database, which is used as found under `--workspace` as well. `workspace trust`'s review therefore shows the database line
   (exists: used as it is / not created yet). `doctor` has a `workspace.trust` check.
6. **Writing the record** is done by `trust`, `untrust` and `init` only; never by hooks, MCP or `setup`. It creates its directory 0700 and the
   file 0600, takes an exclusive lock in the same directory, re-reads under it, and replaces the file atomically (`write_atomic`). A file with a
   problem, including a newer `version`, is never overwritten. An empty file (what an interrupted first write leaves) trusts nothing and is not a
   problem.
7. **Reading the record** fails closed. One open handle is checked: a regular file of at most 1 MiB, on Unix owned by the effective uid and not
   writable by group or others; its directory (symbolic links followed, since dotfile managers link `~/.config`) likewise. The file is opened
   non-blocking so a FIFO cannot hang a hook. Any failure gives an empty list and a one-line, capped problem string that is shown by `doctor`,
   `workspace trusted` and the untrusted error.
8. **Untrusted text** (the root, repository paths, the configured command, the trust-file problem) goes through `untrusted_line` wherever it is
   printed: `one_line`, then `visible` (zero-width and bidirectional characters, U+200B–U+200F, U+202A–U+202E, U+2060–U+2064, U+2066–U+2069,
   U+FEFF, U+E0000–U+E007F, are written as `\u{XXXX}`), then a 300-character cap. Printed in the review, errors, MCP text, `workspace trusted`,
   `doctor` and the first-run guide. The MCP text for a workspace that is not owned is built from its parts, not from the error's `Display`,
   and tells the agent not to change ownership or permissions; the CLI hint for it does not point at `workspace trust`, which refuses it.
   The hint for an untrusted workspace says an agent must ask the user before trusting. A trust directory that others can write to is refused
   before the lock file is created in it.
9. **Opt-in unpinning (42C8b):** `setup gemini|opencode --scope user --per-project` writes Gemini's entry, or prints OpenCode's command, without
   `--workspace`. The plan shows the workspace review and `trust: <root>`, and records that root only after the user confirms or passes `--yes`;
   any other agent or scope is refused. Claude Code, Cursor and Codex stay pinned (ADR 0073's table). Nothing `setup` writes changes by default.
   Like `workspace trust`, the confirmation checks only that stdin is a terminal: an agent with a pseudo-terminal could answer it (the host's
   permission model applies, as for `workspace trust --yes`).
10. **Options weighed.** (2) Trust bound to the config content (`direnv allow` style): also catches a trusted checkout whose tracked config changes
    on `git pull`, but every `repo add` and config edit would have to re-record the hash and a hand edit would silently turn hooks off; rejected, the
    residual risk is recorded below. (3) Ignoring program-running keys in discovered configs: rejected in ADR 0073 (4a).

## Threat model

See [docs/security/threat-model.md](../security/threat-model.md), "Workspace trust (42C8)": planted `/tmp/.barnhouse`, a cloned repository, a
shipped database, a symlinked `.barnhouse`, a tampered trust file, an agent granting trust, terminal escapes, and what is not covered.

**Residuals, stated plainly**
- **Path-only trust.** A trusted checkout whose `.barnhouse/config.toml` is tracked by Git can change on `git pull` and stays trusted. The
  `.barnhouse/.gitignore` (`*`) makes that unusual, not impossible. Content-bound trust is the fix if this matters.
- **Check then use.** The owner check runs once, at resolution; services re-open `config.toml` by path later. An attacker would need write access
  to `.barnhouse/` to swap it in between. A group member with write access to `.barnhouse/`, and anyone with write access to the root directory,
  are not covered (the same assumption as for backup pruning).
- **Windows has no owner check.** The record is enforced as on Unix; `%APPDATA%` is assumed private by its default ACL (stated, not tested).
- **Case-insensitive file systems.** If `fs::canonicalize` returns a different case for the same directory, a trusted root reads as untrusted. That
  direction is safe; it is not tested.
- **An agent with a shell** can run `barnhouse workspace trust --yes`. That is the host's permission model, as for the CLI acting as the human for
  memory approvals. The MCP and hook text never tells an agent to do it.
- **Planted database contents.** A workspace's database is used as found, trusted or pinned: trust vouches for `config.toml`, not for the memory
  and symbol rows in `.barnhouse/state/barnhouse.db`. A `doctor` check comparing `workspaces.root_path` with the root is a candidate follow-up.
- **Group and gid.** No gid check: it would change the owner rule, and on macOS every local user's primary group is `staff`, so it would
  defend nothing there. A group-writable `.barnhouse/` stays not covered (above).
- **`visible` for hook and packet text.** Hook text and packets still use `one_line` only: `visible` would change hook text and delivery
  fingerprints and needs `scripts/edit-context-benchmark.py`.
- **Pinned means trusted by the user's act.** A workspace given with `--workspace` or `BARNHOUSE_WORKSPACE` (including one set by a script in the
  environment) is the user's choice and is not checked, exactly as before.

## Consequences

- "Configs the user did not write" is closed for every process started without `--workspace`: the two `*_documented_gap` controls are inverted
  (`an_unpinned_server_in_an_untrusted_b_never_runs_its_backend`, `an_unpinned_hook_in_an_untrusted_b_never_runs_its_backend`), each with a
  trusted positive control so they cannot pass vacuously.
- **Upgrade friction (Q1 = A):** the first command typed in each existing workspace without `--workspace` exits 16 with a hint to run
  `barnhouse workspace trust`; `setup`-written integrations pin `--workspace` and keep working. The changelog and the getting-started guide say so.
  This friction is a judgement, not measured user feedback.
- New state outside the workspace (one small file) and a new exit code (16) and error kind (`untrusted_workspace`).
- An unpinned hook does one bounded read of a file usually under 1 KiB and two `lstat`s; a pinned hook does nothing new. **Unmeasured.**
- Tests and scripts set `BARNHOUSE_CONFIG_DIR` (every test binary has its own; the benchmark scripts that run `init` point it at a private
  directory) so that they never touch the developer's real file. Do not use `XDG_CONFIG_HOME` for that: Git also reads it.
- 42C8b (unpinning Gemini CLI and OpenCode user scope, opt-in) followed, with its own security review (point 9).
