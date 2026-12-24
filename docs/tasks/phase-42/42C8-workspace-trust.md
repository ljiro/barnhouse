# 42C8 — Workspace trust: a per-user trust record and an owner check for discovered workspaces

Model: **Sonnet** (agent: implementer; then `reviewer` and **`security`**, both fresh). Size: 42C8a M–L, 42C8b S. Migration: **none**.
Config version: **unchanged (2)**. Schema version: **unchanged (22)**. ADR: **0075** (next free; the orchestrator confirms it and adds the row to
`docs/decisions/README.md`). Depends on 42C4 (done). Design by the architect, 2026-12-23. Approved by the user 2026-12-23.
Read `/Users/liammorales/Projects/barnhouse/CLAUDE.md`, [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Questions for the user (ANSWERED 2026-12-23: every recommendation accepted)

**Answers:** Q1 = A (all commands that find their workspace by walking up); Q2 = yes (`init` trusts what it creates); Q3 = recommended
names (`workspace trust|untrust|trusted`, `BARNHOUSE_CONFIG_DIR`, exit 16, `untrusted_workspace`); Q4 = opt-in `--per-project` (42C8b
stays in scope); Q5 = XDG-style path on all Unix. The design below applies as written.

Each has a recommendation. The design below is written for the recommended answers; where another answer changes a step, the step
says so. Do not start 42C8a until Q1–Q3 and Q5 are answered; Q4 only gates 42C8b.

- **Q1. Which commands need trust?**
  - **A (recommended): every command that finds its workspace by walking up from a directory** (nothing pinned): typed commands,
    hooks and `mcp serve`. This closes the gap ADR 0073 states plainly ("a command the user types inside a directory with a
    `.barnhouse/config.toml` they did not create … uses that config, including the program it names"). Cost: after upgrading, the
    first command typed in each existing workspace without `--workspace` fails once with a hint to run `barnhouse workspace trust`.
  - B: only hooks and `mcp serve` (ADR 0073's Consequences wording). Typed commands keep today's behaviour plus the owner check; the
    typed-command gap stays open and documented.
- **Q2. Does `barnhouse init` record trust for the workspace it creates?** **Yes (recommended)**: the user just created it. Only when
  `init` itself wrote `config.toml` (new or resumed); never when the workspace already existed. With Q1=A and "no", every new user
  must run two commands before anything works.
- **Q3. CLI names.**
  - **Recommended:** `barnhouse workspace trust [PATH] [--yes]`, `barnhouse workspace untrust [PATH]`, `barnhouse workspace trusted`
    (list), under the existing `workspace` group; environment override `BARNHOUSE_CONFIG_DIR`; file
    `trusted-workspaces.toml`; new exit code **16** and error kind **`untrusted_workspace`**.
  - Alternative: top-level `barnhouse trust`, `barnhouse untrust`, `barnhouse trust --list`.
- **Q4. Unpinning user scope (42C8b).**
  - **Recommended: opt-in.** `barnhouse setup gemini|opencode --scope user --per-project` writes the MCP entry (Gemini) or prints the
    command (OpenCode) without `--workspace`. The default stays pinned. Claude Code, Cursor and Codex keep the pin (reasons in design
    point 9).
  - Default-on for Gemini and OpenCode at user scope (a default change).
  - Not in 42C8: drop 42C8b; trust only closes the gap.
- **Q5. Where the trust file lives.** **Recommended:** `$BARNHOUSE_CONFIG_DIR` if set; else on Unix (macOS included)
  `$XDG_CONFIG_HOME/barnhouse/` if set and absolute, else `$HOME/.config/barnhouse/`; on Windows `%APPDATA%\barnhouse\`.
  Alternative: platform directories (`~/Library/Application Support/barnhouse/` on macOS).

## Why

1. **A discovered config is not inert.** ADR 0073, Threat model point 1: "`knowledge.codebase_memory.command` names a program Barnhouse
   runs. It runs from the after-edit hook, the prompt hook (`context.prompt_time`), the `context` / `knowledge` / `impact` MCP tools and
   `doctor`, whenever `knowledge.backends` lists `codebase-memory`. `repositories[].path` decides which directories are indexed and
   served." The call chain is quoted in ADR 0073 Decision point 3.
2. **Discovery accepts any directory holding `.barnhouse/config.toml`.** `crates/barnhouse-workspace/src/lib.rs`:
   ```rust
   pub fn discover(start: &Path) -> Result<Self, WorkspaceError> {
       ...
           if current.join(STATE_DIR).join(CONFIG_FILE).is_file() {
               return Self::at(current);
   ```
   There is no owner check and no record of which workspaces the user chose.
3. **Who discovers.** `apps/barnhouse-cli/src/commands.rs`, used by almost every command and by `mcp serve`:
   ```rust
   pub(crate) fn locate(cli: &Cli) -> AppResult<WorkspaceLayout> {
       match &cli.global.workspace {
           Some(path) => Ok(WorkspaceLayout::open_existing(path)?),
           None => Ok(WorkspaceLayout::discover(&current_dir()?)?),
   ```
   `run_hook` in `apps/barnhouse-cli/src/agent_commands.rs` (`None => match WorkspaceLayout::discover(&start)`), the Claude Code
   `settings` command in the same file (`.and_then(|d| WorkspaceLayout::discover(&d).ok())`) and `first_run_guide` in `main.rs` are the
   other callers.
4. **The gap is recorded by tests that pass today.** `apps/barnhouse-cli/tests/it/mcp.rs`:
   `an_unpinned_server_in_b_runs_its_backend_documented_gap` ("Pre-existing gap (threat model, 42C4 ruling); the workspace-trust task
   inverts this assertion") and `an_unpinned_hook_in_b_runs_its_backend_documented_gap` both assert `marker.exists()`.
5. **Threat model row (codebase-memory, "Running an unintended program"):** "A `.barnhouse/config.toml` the user did not write (cloned
   repository, planted `/tmp/.barnhouse`) can name this program; hooks and `mcp serve` started without `--workspace` use it. Open until
   workspace trust (42C8)".
6. **User scope stays pinned until this exists** (ADR 0073 Consequences: "Per-project use ('unpinning') waits for 42C8").

### The ADR 0073 premise, answered from the code (the implementer re-checks it, premise P1)

"Can a hook (`refresh_edited`) or an MCP query (`sync_before_query` with `indexing.auto_refresh`) index a registered repository that was
never indexed?" **No, if the database has no snapshot for it.** `crates/barnhouse-application/src/index.rs`:
- `drain` (the hook's `refresh`): `let Some(current) = current else { ... result.message = Some("never indexed; run `barnhouse index`".into()); return Ok("skipped"); };`
- `sync_one` (`sync_before_query`): `let Some(current) = store.current_snapshot(&id)? else { skip(result, "never indexed"); return Ok(()); };`

**But that is not a defence.** The database path comes from the same config (`storage.database`), and the store is opened with
`OpenMode::ExistingOnly`. A repository can ship `.barnhouse/state/barnhouse.db` with a current snapshot for a repository whose
`path` is absolute and outside the root. Both functions then re-walk it when the commit differs: `drain` with
`if current.commit_sha != git.head_commit ... index_repository(store, &git.root, ...)`, `sync_one` with `return walk(result);`. The
MCP tools then serve snippets read from that path. The same holds for a workspace the user indexed earlier with `--workspace`. The S1
test therefore needs an arm where a snapshot already exists (Correctness bar, test T5), or it passes without trust.

## Design

**Options weighed (at most three):**
1. **Per-user trust record keyed by canonical root, plus an owner check (chosen).** New user-level state (one small file) and three
   commands. It covers every config key, present and future, with one check at workspace resolution.
2. Trust bound to the config content (a hash of `config.toml`, like `direnv allow`). It also catches a trusted checkout whose tracked
   config changes on `git pull`. Cost: every `repo add` and config edit must re-record the hash, and a hand edit silently turns hooks
   off until the user trusts again. Rejected for 42C8. The residual risk is recorded (Uncertain 1).
3. Ignore program-running keys in discovered configs. Rejected in ADR 0073 (4a): it leaves which directories are indexed and served,
   and every future key needs the same audit.

### 1. Invariants (the tests must prove each)
- **I1.** A pinned workspace (`--workspace` or `BARNHOUSE_WORKSPACE`) skips both checks, exactly as on `main`. No pinned path reads
  the trust file.
- **I2.** Without a pin, a discovered candidate is used only if it passes the owner check (Unix) **and** its canonical root is listed
  in the trust record. Under Q1=B, typed commands need only the owner check.
- **I3.** An untrusted or not-owned candidate is never opened: no `config::load`, no database open, no migration, no `Services`, no
  process spawned. Discovery never falls back to an outer workspace.
- **I4.** Only three things write the trust file: `workspace trust`, `workspace untrust` and `init` (Q2). Hooks, MCP and `setup`
  never write it, except the 42C8b plan, which the user confirms. No MCP tool or prompt exposes trust.
- **I5.** Trust lives outside every workspace. It is never stored in `config.toml`, and `barnhouse_config::edit` and
  `WorkspaceLayout::lock_config` are not used for it: both are in the `.barnhouse/` being judged.
- **I6.** The per-edit cost stays O(1): an unpinned hook adds one bounded read of a small file and two `lstat`s. A pinned hook adds nothing.
- **I7.** Paths printed from an untrusted place (the root, repository paths, the configured command) go through
  `barnhouse_shared::text::one_line` and a length cap, in errors, MCP text and the `workspace trust` summary.

### 2. The trust record
- **Location** (Q5): a directory `D`. In order:
  1. `BARNHOUSE_CONFIG_DIR`, if set and non-empty; it must be absolute, else error;
  2. on Unix, `$XDG_CONFIG_HOME/barnhouse` if `XDG_CONFIG_HOME` is set and absolute;
  3. on Unix, `$HOME/.config/barnhouse`;
  4. on Windows, `%APPDATA%\barnhouse`.

  None available: the trust list is empty (fail closed), and the problem is reported (point 4).
  `BARNHOUSE_CONFIG_DIR` adds no power: whoever sets a process's environment can already set `BARNHOUSE_WORKSPACE`. It exists so that
  tests and scripts never touch the developer's real file. Do not use `XDG_CONFIG_HOME` for that in tests or scripts: Git also reads it
  (`barnhouse-repositories` `lib.rs`).
- **File** `D/trusted-workspaces.toml`, format version 1:
  ```toml
  # Workspaces this user trusts. Without --workspace, Barnhouse uses a workspace's
  # .barnhouse/config.toml only if its root is listed here.
  # Change it with `barnhouse workspace trust` and `barnhouse workspace untrust`.
  version = 1

  [[workspaces]]
  root = "/Users/me/work"
  trusted_at = "2026-12-23T12:00:00Z"
  ```
  - serde `deny_unknown_fields`. A missing `version`, or one above 1, is a problem: "written by a newer Barnhouse".
  - `root` is the canonical root string (`WorkspaceLayout::root_str()`), compared byte for byte. On Windows that is the `\\?\` form
    from `fs::canonicalize` on both sides.
  - Entries are kept sorted by `root`, without duplicates.
- **Reading** (every load):
  - Open the file, then check **on the open handle** (`file.metadata()`): a regular file of at most 1 MiB. On Unix also owned by the
    effective uid, with `mode & 0o022 == 0`.
  - Check the directory `D` with `fs::metadata` (symlinks followed, since dotfile managers link `~/.config`): owned by the effective
    uid and `mode & 0o022 == 0`.
  - Any failure means an empty list plus a problem string. A missing file is an empty list with no problem.
  - Reading never creates anything.
- **Writing** (`trust`, `untrust`, `init`):
  - Create `D` with `std::fs::DirBuilder::new().recursive(true)`; on Unix also `.mode(0o700)` (`DirBuilderExt`).
  - Take an exclusive lock on `D/trusted-workspaces.lock`. Make the existing private `lock_file` in `barnhouse-workspace` `pub(crate)`
    and reuse it, waiting 10 s like `CONFIG_LOCK_WAIT`.
  - Re-read under the lock, change, then write with `write_atomic`.
  - On Unix, if the file does not exist yet, first create it empty with `OpenOptions::new().write(true).create_new(true).mode(0o600)`.
    `write_atomic` copies the mode of the existing file; without this step a umask of `002` makes the file group-writable, and the
    reader would refuse Barnhouse's own file.
  - A load problem (bad mode, newer version) refuses the write with the problem, so a newer file is never overwritten.

### 3. The owner check (Unix; not done on Windows)
- On the candidate root, with `fs::symlink_metadata` (never following links), check both `<root>/.barnhouse` and
  `<root>/.barnhouse/config.toml`:
  - neither may be a symbolic link;
  - both must be owned by the effective uid (`std::os::unix::fs::MetadataExt::uid` against `rustix::process::geteuid().as_raw()`);
  - neither may be writable by others (`mode & 0o002 == 0`).

  Group-writable is allowed: user-private-group systems use umask `002`.
- `rustix` is already in `Cargo.lock` (1.1.6, transitive). Add it to `barnhouse-workspace` as
  `[target.'cfg(unix)'.dependencies] rustix = { version = "1", default-features = false, features = ["process", "std"] }`. `libc` is
  not an option: the workspace sets `unsafe_code = "forbid"`, and `libc::geteuid` is `unsafe`.
- Testability: `fn check_owner_as(root: &Path, euid: u32) -> Result<(), WorkspaceError>`. The public `check_owner` passes the real euid.
- Failure: `WorkspaceError::NotOwned { path, reason }` with reason `"a symbolic link"`, `"owned by uid N"` or `"writable by others"`.
- Under `sudo`, the euid is 0 and user-owned files fail the check. This is intended: the message says to pass `--workspace`.

### 4. Resolution (one function; every unpinned caller uses it)
In `barnhouse-workspace`:
```rust
pub enum Discovered { Trusted(WorkspaceLayout), Untrusted { root: PathBuf }, NotOwned { path: PathBuf, reason: String } }
impl WorkspaceLayout {
    /// discover + owner check; no trust check (for `workspace trust`, `config validate`).
    pub fn discover_owned(start: &Path) -> Result<Self, WorkspaceError>;
    /// discover + owner check + trust check.
    pub fn discover_trusted(start: &Path, trust: &TrustList) -> Result<Self, WorkspaceError>;
}
```
- New `WorkspaceError` variants:
  - `NotOwned { path, reason }`: "{path} is not used as a Barnhouse workspace: it is {reason}; an agent must ask the user before using `--workspace`";
  - `NotTrusted { root, note: Option<String> }`: "the Barnhouse workspace at {root} is not trusted on this computer{; note}".

  Their `Display` passes the paths and the note through `one_line` (I7).
- `NotFound` stays as it is, so the silent hook from 42C4 is unchanged.
- In `barnhouse-application/src/error.rs`:
  - a new `ErrorKind::Untrusted`, `as_str` = `"untrusted_workspace"`, for both new variants;
  - `hint()` = "Barnhouse uses a workspace found from the current directory only if you trust it: review its .barnhouse/config.toml,
    then run `barnhouse workspace trust` (or pass `--workspace <path>`)";
  - exit code `Untrusted = 16` in `apps/barnhouse-cli/src/exit.rs`.

### 5. What each caller does
| Caller | Pinned | Unpinned, trusted | Unpinned, not owned / not trusted |
|---|---|---|---|
| `locate(cli)` (typed commands, `events ingest`, `ui`, `shell`, `watch`, `doctor`, `setup`) | as today | as today | error, exit 16, hint (Q1=B: only `NotOwned` errors; untrusted proceeds) |
| `run_hook` | as today | as today | **silent**: exit 0, nothing on stdout or stderr (same branch as `NotFound`); `tracing::debug!` only |
| `mcp serve` | as today | as today | `Server::without_workspace` with kind `untrusted_workspace` and the message below; tools never touched |
| `hooks claude-code settings` | as today | as today | treated as "no workspace" (`ws = None`) |
| `first_run_guide` | — | as today | the line "Workspace found at {root} (not trusted on this computer): review its .barnhouse/config.toml, then run `barnhouse workspace trust`" |
| `config validate` (no FILE), `config path` | as today | as today | uses `discover_owned`: works without trust (premise P9) |
| `config schema` (no `--install`) | unchanged: `locate(cli).ok()` falls back to the default version | | |
| `init`, `completions` | no discovery; unchanged | | |

**MCP text** (`crates/barnhouse-mcp/src/server.rs`):
- Change `without_workspace(tools, options, message)` to `without_workspace(tools, options, kind: &'static str, message)`. The existing
  caller passes `"not_a_workspace"`, and the call path uses `tools::Output::failure(kind, message)` instead of the literal.
- Change `instructions()` from "Every tool call will fail until a workspace exists; restart the MCP server afterwards." to "Every tool
  call will fail until this is fixed; restart the MCP server afterwards."
- The untrusted message:
  > the Barnhouse workspace at {root} is not trusted on this computer, so its configuration is not used. Ask the user to review
  > {root}/.barnhouse/config.toml and run `barnhouse workspace trust` in that directory, or to start the server with `--workspace <path>`.
  > Do not run the trust command yourself.

  `{root}` goes through `one_line` and is capped at 300 characters. For `NotOwned`, use the error's `Display` followed by
  " Ask the user to fix the ownership or start the server with `--workspace <path>`."
- Both eras: `structuredContent.error.kind == "untrusted_workspace"` (new era) and the text in `content[0].text` (old era).

### 6. CLI surface (Q3 names; `--json` everywhere, as other commands)
- **`barnhouse workspace trust [PATH] [--yes]`**
  - Target: `PATH` (must be an initialized workspace root, `open_existing`), else `--workspace`, else `discover_owned(cwd)`. Then the
    owner check. `NotOwned` is refused (exit 16); there is no override.
  - Already listed: print "Already trusted: {root}", exit 0, no prompt.
  - Otherwise print a review, every value through `one_line` and capped at 300 characters:
    ```
    Workspace      {root}
    Config         {root}/.barnhouse/config.toml
    Repositories   {id}  {resolved path}[  (outside the workspace)]   (one line each; "none")
    Runs programs  codebase-memory: {command}   (only if knowledge.backends lists codebase-memory; else "none")
    Prompt hook    on|off                        (context.prompt_time)
    Hooks and MCP servers started here without --workspace will read this configuration and may run the program above.
    Trust this workspace? [y/N]
    ```
  - Read the config with the 42U5 bounded reader (regular file, at most 1 MiB). A config that fails to parse or validate is refused
    with its diagnostics; nothing is trusted.
  - Confirmation follows `setup`'s pattern: a prompt on a terminal; without a terminal it is refused unless `--yes`.
  - On success: "Trusted {root}. Undo with `barnhouse workspace untrust {root}`." JSON: `{"root": ..., "added": true|false}`.
- **`barnhouse workspace untrust [PATH]`**
  - Target as above, without the owner check, and the path may no longer exist: canonicalize if possible, else use `PATH` as given.
    It must be absolute when it does not exist.
  - Idempotent: exit 0 with "Not trusted: {root}" when it was not listed. JSON: `{"root": ..., "removed": bool}`.
  - No confirmation: untrusting only removes access.
- **`barnhouse workspace trusted`**
  - Lists the entries (`root`, `trusted_at`, whether the root still exists) and the file path, plus the load problem if there is one
    (exit 0, with the problem shown).
  - JSON: `{"file": ..., "problem": null|"...", "workspaces": [{"root", "trusted_at", "exists"}]}`.
- **`init`** (Q2): after `initialize` succeeds (new or `resumed`), add the root. A failure to record trust is a **warning** in the
  output ("could not record trust: …; run `barnhouse workspace trust`"), never a failed `init`. `AlreadyInitialized` stays an error
  and records nothing.
- **`doctor`**: a new check `workspace.trust`.
  - Pass: "trusted on this computer".
  - Pass: "used through --workspace; not in the trust list, so hooks and MCP servers without --workspace ignore it".
  - Warn: "trust file ignored: {problem}".
- `docs/api/cli.md`: the three commands, exit code 16, `BARNHOUSE_CONFIG_DIR`.

### 7. Symlinks, TOCTOU, Windows
- **Symlinks:**
  - discovery canonicalizes the start, so symlinked directories above the root are resolved;
  - `.barnhouse` and `config.toml` must not be links (point 3);
  - the trust file's checks run on the open handle; its directory may be reached through links.
- **TOCTOU:**
  - The owner check runs once, at resolution. Services re-open `config.toml` by path later. An attacker would need write access to
    `<root>/.barnhouse/` to swap the file in between, and the check refuses world-writable. A **group** member with write access to
    `.barnhouse/`, or anyone with write access to the root directory itself, is not covered. This is the same assumption the threat
    model already makes for backup pruning ("assumes no hostile local writer to `.barnhouse/`"). Record it.
  - The trust file is read and checked through one handle, so there is no window there.
- **Windows:** no owner or mode checks (`check_owner` returns `Ok`), recorded as **not covered**. The trust record is enforced as on
  Unix. `%APPDATA%` is per-user by its default ACL (stated, not tested). Gate Unix-only imports with `#[cfg(unix)]` (TEMPLATE rule 7).

### 8. Migration and config impact
None. No database migration and no schema change: trust is not in the database, which lives inside the judged workspace. No
`config.toml` key and no config-version bump. Existing pinned integrations (everything `setup` wrote, at every scope) keep working
unchanged (I1). **Upgrade behaviour under Q1=A:** a typed command in an existing workspace without `--workspace` fails once with exit
16 and the hint. The changelog and getting-started must say so.

### 9. Unpinning user scope (42C8b; only if Q4 ≠ "not in 42C8")
- Only clients documented to start a user-scope server in the project (ADR 0073 table) may go unpinned:
  - **Gemini CLI**: the user-scope `~/.gemini/settings.json` entry;
  - **OpenCode**: the printed `opencode mcp add barnhouse --global -- …` command.
- **Claude Code stays pinned, hooks included.** Its MCP server's working directory at user scope is undocumented (the docs table says
  `~/.claude`). Unpinned hooks with a pinned MCP server would serve two different workspaces in one session. `CLAUDE_PROJECT_DIR` is
  a possible later input (ADR 0073); not here.
- **Cursor and Codex stay pinned.**
- With `--per-project` (Q4=opt-in; under default-on it is the default and `--pin` keeps the old form):
  - `server_args` gains an unpinned variant (`["mcp", "serve"]`) used only for these two clients at user scope;
  - any other agent or scope with `--per-project` is an `InvalidInput` error naming ADR 0073 and 0075;
  - the plan adds a line "trust: {root}" and, after confirmation, records trust for the current workspace (the one `setup` resolved);
  - the plan adds the note "Projects without a trusted Barnhouse workspace get a server that explains how to trust one."
- `integration_problems` / `doctor`: an unpinned Gemini user-scope entry is current, not a problem. `--remove` removes either form.
- The user-scope skill (42C2) keeps its pinned CLI lines: an agent typing commands in a shell is not covered by this design.

## Split decision

**Split into two sub-tasks, in order, one at a time** (both touch the CLI command chain):
- **42C8a, trust core** (M–L): points 1–8, ADR 0075, threat model. Ships the security fix on its own.
- **42C8b, opt-in unpinning** (S): point 9. It starts only after 42C8a is merged and only if Q4 ≠ "not in 42C8". It gets its own
  security review (it changes what `setup` writes).

## Premise check (first step, before any change; stop and report to the architect if one fails)

- **P1.** Quote the two "never indexed" branches in `index.rs` (`drain`, `sync_one`) and confirm that both re-walk a repository
  whose current snapshot is at another commit. Confirm that `repos.open(layout, &cfg, OpenMode::ExistingOnly)` opens a database that
  already exists without creating one. Record whether opening an older-schema database migrates it (that is a write inside an
  untrusted workspace; after this task it can no longer happen unpinned).
- **P2.** List every caller with `grep -rn "WorkspaceLayout::discover\|fn locate\|locate(cli)" apps crates`. The expected callers
  are `locate` (`commands.rs`), `run_hook` and `claude_code` `Settings` (`agent_commands.rs`) and `first_run_guide` (`main.rs`).
  Any other caller is a stop.
- **P3.** In `crates/barnhouse-mcp/src/server.rs`, check every method branch (`initialize`, `tools/list`, `tools/call`, `prompts/*`
  from 42C3, `resources/*`, `ping`, notifications) when `self.unavailable` is `Some`. None may call `self.tools`. `agent()` calls
  `self.tools.session_for_process`: find where it runs and whether it opens the database. If it does for an unavailable server, stop.
- **P4.** On unchanged `main`, run the two `*_documented_gap` tests and the two `a_pinned_*_never_runs_the_cwd_configs_backend`
  tests: all four pass, and the markers are created by the gap tests.
- **P5.** `rustix` 1.x is in `Cargo.lock`, and `rustix::process::geteuid` is available with the `process` feature. The workspace sets
  `unsafe_code = "forbid"` (root `Cargo.toml`).
- **P6.** There is no user-level state yet. `grep -rn "XDG_CONFIG_HOME\|APPDATA\|\"HOME\"" crates apps` finds only `setup_commands.rs`
  `home()` and Git's lookup in `barnhouse-repositories`. Make `home()` `pub(crate)` and reuse it.
- **P7.** `LocalWorkspaceService::initialize` returns `AlreadyInitialized` when `config.toml` exists, and `resumed` only when `init`
  wrote it.
- **P8.** Every integration-test command builder sets the environment in one place: `tests/it/common.rs` `barnhouse()`,
  `tests/it/setup.rs` (line with `cargo_bin!`), the `Client` in `tests/it/mcp.rs`, `tests/it/index.rs` (`cargo_bin!` path), and
  `tests/concurrency.rs`. Any other builder is listed in the report.
- **P9.** `config validate` without FILE never spawns a program (it only resolves `codebase_memory.command` on `PATH`). If it spawns,
  it uses `discover_trusted` like every other command.

## Task (42C8a)

Commits in this order. Make a WIP commit at every green run.
1. **"Add the per-user trust record and the owner check (42C8)"**
   - `crates/barnhouse-workspace/src/trust.rs` (new): `TrustStore` (`at(dir)`, `load() -> (TrustList, Option<String>)`,
     `add(root) -> bool`, `remove(root) -> bool`, the file and lock paths). Add `TrustList::contains(&Path)`.
   - In `lib.rs`: the two error variants, `check_owner` and `check_owner_as`, `discover_owned` and `discover_trusted`.
   - `Cargo.toml`: `rustix` (unix), plus `serde` and `toml` (workspace dependencies).
   - Unit tests T1–T3.
2. **"Require trust for discovered workspaces (42C8)"**
   - `error.rs`: the kind and the hint.
   - `exit.rs`: 16.
   - `commands.rs`: `locate` and the `mcp serve` branch.
   - `agent_commands.rs`: `run_hook` and `Settings`.
   - `main.rs`: `first_run_guide`.
   - `server.rs`: `without_workspace` kind and the instructions text.
   - The config-dir lookup lives in one CLI function, `trust_dir()`, in a new `apps/barnhouse-cli/src/trust_commands.rs`.
   - Test environment: every builder from P8 sets `BARNHOUSE_CONFIG_DIR` to a per-binary directory (`OnceLock<TempDir>` in
     `common.rs`; the same idea in `concurrency.rs`). Tests that need an empty record pass their own.
   - Invert the gap tests (T4) and add T5 and T6.
3. **"Add workspace trust, untrust and trusted; init trusts what it creates (42C8)"**
   - `cli.rs`: the `WorkspaceCommand` variants.
   - `trust_commands.rs`: the commands and the review text.
   - `repo_commands.rs`: dispatch and `init`.
   - The doctor `workspace.trust` check (`commands.rs`).
   - Tests T7–T10.
4. **"Keep benchmark scripts off the user's trust file (42C8)"**
   - Every script in `scripts/` that runs `barnhouse init` (at least `claude-tokens.py`, `freshness-benchmark.py`, `live-ab.py`,
     `paired-bench.py`, `edit-context-benchmark.py`, `eval-at-parent.py`, `scale-benchmark.py`; `grep -n "init" scripts/*`) sets
     `BARNHOUSE_CONFIG_DIR` to a directory inside its own work directory, in the environment of **every** Barnhouse subprocess.
   - Older binaries ignore the variable, so paired runs are unaffected.
   - Check with `python3 -I -B -m py_compile` and delete `scripts/__pycache__/`.
5. **Docs commit "Document Phase 42: ADR 0075 workspace trust"** (clerk or implementer):
   - `docs/decisions/0075-workspace-trust.md`: Context = this Why. Decision = points 1–8 and the user's answers. Threat model = point 7
     and the residuals in Uncertain. Consequences = 42C8b, and that "configs the user did not write" is closed for unpinned processes.
   - `docs/security/threat-model.md`:
     - the codebase-memory row "Running an unintended program": replace "Open until workspace trust (42C8)" with "Closed for processes
       started without `--workspace` (ADR 0075): only trusted, owned workspaces are used. A trusted workspace's config is the user's
       responsibility";
     - row 11 likewise;
     - a new section "Workspace trust (42C8)" with a Threat | Mitigation | Tests table (planted `/tmp/.barnhouse`, cloned repository,
       shipped database, symlinked `.barnhouse`, tampered trust file, agent granting trust, terminal escapes in paths, Windows not covered).
   - `docs/api/cli.md`, `docs/api/MCP_TOOLS.md` (kind `untrusted_workspace`), `docs/guides/getting-started.md` (the upgrade note),
     `IMPLEMENTATION_STATUS.md`, `MODULE_CONTRACTS.md` (`barnhouse-workspace` trust API).
   - ADR 0073: the orchestrator adds "Gap closed by ADR 0075" to its status line.
6. `changelog.d/42C8a.md`:
   - Added: the three commands and `BARNHOUSE_CONFIG_DIR`.
   - Changed: commands, hooks and MCP servers without `--workspace` use a discovered workspace only if it is trusted and owned by you;
     `init` trusts what it creates; existing workspaces need `barnhouse workspace trust` once.
   - Security: closes ADR 0073's gap.

**Files owned (42C8a):**
- `crates/barnhouse-workspace/{src/lib.rs, src/trust.rs, Cargo.toml}`
- `crates/barnhouse-application/src/error.rs`
- `crates/barnhouse-mcp/src/server.rs`
- `apps/barnhouse-cli/src/{cli.rs, commands.rs, agent_commands.rs, main.rs, exit.rs, repo_commands.rs, setup_commands.rs (only
  `home()` visibility), trust_commands.rs}`
- `apps/barnhouse-cli/tests/it/{common.rs, mcp.rs, agent.rs, setup.rs, index.rs, trust.rs (new)}` and `apps/barnhouse-cli/tests/concurrency.rs`
- the scripts in step 4
- `Cargo.lock`
- the docs in step 5

**Files owned (42C8b):**
- `crates/barnhouse-application/src/setup.rs` (`server_args` and the Gemini/OpenCode user-scope branches, `integration_problems`) and
  `setup_tests.rs`
- `apps/barnhouse-cli/src/{cli.rs (`SetupArgs` flag), setup_commands.rs}`
- `apps/barnhouse-cli/tests/it/setup.rs`
- `docs/integrations/{gemini,opencode}.md`
- `changelog.d/42C8b.md`

## Correctness bar

Real processes (`assert_cmd`) for every hook, server and CLI case, as in `tests/it/mcp.rs`. Unix-only tests are `#[cfg(unix)]`. A
Windows-runnable variant exists for T7 and T8.

- **T1 (unit, trust file):**
  - round trip (add, add again (no duplicate), remove, remove again);
  - sorted output;
  - a missing file is an empty list with no problem;
  - `version = 2` → a problem, and `add` refuses without changing the file;
  - an unknown field → a problem;
  - over 1 MiB → a problem;
  - Unix: file mode 0666 → a problem; directory 0777 → a problem; a new file is created with 0600 under umask 002 (set it with
    `rustix::process::umask` inside the test, then restore it);
  - a FIFO at the file path → a problem without blocking (run the load in a thread with a 5 s timeout).
- **T2 (unit, owner check):** with `check_owner_as`:
  - a wrong euid → `NotOwned` "owned by uid";
  - `.barnhouse` as a symlink → "a symbolic link";
  - `config.toml` as a symlink → the same;
  - `config.toml` mode o+w → "writable by others";
  - group-writable passes;
  - the real euid passes.

  Skip when running as root.
- **T3 (unit, resolution):**
  - `discover_trusted` returns `NotTrusted` for an owned, unlisted candidate and `Ok` once listed;
  - it never returns an outer workspace when the inner one fails (nested workspaces: an untrusted inner one inside a trusted outer
    one → `NotTrusted` for the inner one).
- **T4 (inverted controls; `tests/it/mcp.rs`):**
  - Rename and invert `an_unpinned_server_in_b_runs_its_backend_documented_gap` → `an_unpinned_server_in_an_untrusted_b_never_runs_its_backend`:
    run with an empty `BARNHOUSE_CONFIG_DIR`; assert `!marker.exists()` and that both calls answered with `isError` and
    `structuredContent.error.kind == "untrusted_workspace"`.
  - Same for the hook → `an_unpinned_hook_in_an_untrusted_b_never_runs_its_backend`: exit 0, empty stdout **and** stderr, no marker.
  - **New positive controls** (so the inverted tests cannot pass vacuously): `an_unpinned_server_in_a_trusted_b_runs_its_backend` and
    `an_unpinned_hook_in_a_trusted_b_runs_its_backend`. Trust B with `workspace trust --yes` in a fresh `BARNHOUSE_CONFIG_DIR`, then
    assert `marker.exists()`. If a control does not create the marker, stop and report to the architect.
  - `a_pinned_*_never_runs_the_cwd_configs_backend` stay unchanged and green.
- **T5 (S1, outside repository; `tests/it/trust.rs`):**
  - Setup:
    - O is a Git repository in its own temp directory, outside B, with commit C1 holding `export function outsideMarkerAlpha() {}`;
    - B is a workspace with `repo add <O> -w B`;
    - run `barnhouse index -w B` (pinned), so O has a current snapshot at C1;
    - commit C2 in O adding `export function outsideMarkerBeta() {}`.
  - **Untrusted arm** (empty `BARNHOUSE_CONFIG_DIR`, B not listed):
    - run an unpinned PostToolUse hook (`cwd` = B, `file_path` = O's new file);
    - run an unpinned `mcp serve` in B with a `barnhouse_search` (or `barnhouse_context_compile`) call for `outsideMarkerBeta`;
    - then `barnhouse index status -w B --json` (status reads, never syncs) must show O's current snapshot still at C1;
    - the server's reply must not contain `outsideMarkerBeta`.
  - **Trusted control arm** (B trusted): the same unpinned server call moves O's current snapshot to C2. This proves the path is
    reachable.
  - **Never-indexed arm:** a fresh B2 with O registered and never indexed. Unpinned hook and server, untrusted: there is no snapshot
    row for O (`index status` → `current` is null).
- **T6 (planted `/tmp`-style candidate, unit or integration):** an owned but unlisted parent workspace above the start directory gives:
  - a typed `search` without `-w` → exit 16, `error.kind == "untrusted_workspace"`, the hint present;
  - the same with `-w` → works;
  - `BARNHOUSE_WORKSPACE` set → works (I1).
- **T7 (CLI):**
  - `workspace trust` without a terminal and without `--yes` → refused, nothing written;
  - with `--yes` → added, JSON `added: true`; again → `added: false`;
  - `trusted` lists it with `exists: true`;
  - `untrust` → removed; again → `removed: false`, exit 0;
  - untrust of a deleted root works.
  - The review output: a repository outside the root is flagged; the codebase-memory command is shown; a directory name containing
    `\x1b` and `\n` (Unix) is printed on one line with no escape byte.
- **T8 (init):**
  - `init` adds the root (`trusted` shows it);
  - `init` in a directory that already has a config → exit 5, and the trust file is unchanged (byte-compare);
  - with an unwritable `BARNHOUSE_CONFIG_DIR` → `init` succeeds with the warning.
- **T9 (concurrency):** eight processes run `workspace trust --yes` on eight different workspaces at the same moment. All eight are listed
  afterwards and no temporary files are left.
- **T10 (doctor):** pinned and unlisted → the Pass text with "not in the trust list"; listed → "trusted"; trust file mode 0666 →
  Warn "trust file ignored".
- **MCP eras:** T4's server assertions run for both `2025-11-25` (`structuredContent`) and a legacy version (kind text in `content`).
  The existing `refuses_to_start_outside_a_workspace` test keeps `not_a_workspace`.
- The gate. Also `cargo test -p barnhouse-cli --locked --test concurrency -- --test-threads=1` **3×** (hook and resolution paths
  changed), under `caffeinate -is`.

**42C8b tests:**
- `user_scope_per_project_unpins_only_gemini_and_opencode`;
- `per_project_is_refused_for_claude_code_cursor_codex_and_project_scope`;
- the plan shows and records trust after confirmation, and nothing is written when declined;
- doctor treats the unpinned Gemini entry as current;
- `--remove` removes both forms;
- an end-to-end run: an unpinned Gemini-form `mcp serve` started in a trusted project serves that project, and started in an untrusted
  one answers `untrusted_workspace`.

## Decision rule

Nothing is measured, so there is no rule. The cost of the unpinned hook (I6) is **unmeasured**: one read of a file usually under
1 KiB. Pinned hooks, which every `setup`-written integration uses, do no new work. The agent benefit of per-project user scope (42C8b)
is **unmeasured**.

## Security review checklist (the `security` agent; also for 42C8b)

1. Every unpinned path goes through `discover_trusted` (or, with a stated reason, `discover_owned`). Grep for `discover(`: no
   unpinned caller is left on the bare `discover`.
2. There is no path from an untrusted candidate to `config::load`, a database open, `Backends::assemble` or `Command::new` (T4, T5).
3. Pinned behaviour is byte-identical to `main` (the existing pinned tests unchanged and green).
4. The trust file: read and checked through one handle; Unix mode and owner checks; created 0600 and its directory 0700; written under
   the lock, re-read under the lock, through `write_atomic`; a newer version is never overwritten.
5. No MCP tool, prompt or hook writes trust. The MCP and hook text never tells the agent to run the trust command itself.
6. Every untrusted string printed (root, repository paths, the command, the trust-file problem) goes through `one_line` and a cap: the
   CLI review, errors, MCP instructions and tool text, doctor.
7. The owner check uses `symlink_metadata`, never follows `.barnhouse` or `config.toml`, and does not climb to a parent on failure.
8. `BARNHOUSE_CONFIG_DIR` must be absolute; a relative value is an error, not resolved against the working directory.
9. Windows: the gaps are stated in ADR 0075 and the threat model (no owner check), with nothing claimed beyond that.
10. 42C8b: only Gemini (entry) and OpenCode (printed command) at user scope lose `--workspace`; Claude Code hooks and MCP stay pinned;
    the trust line appears in the plan before confirmation.

## Done when

- 42C8a: the commits above on its branch; the gate green; concurrency 3×; `changelog.d/42C8a.md`; board row `committed`. The report
  lists P1–P9 with quotes, the test names, and what was not measured.
- Reviewer and security review pass. Blockers go to the architect.
- 42C8b, if approved: the same, with `changelog.d/42C8b.md`.

## Uncertain

1. **Path-only trust:** a trusted checkout whose `.barnhouse/config.toml` is tracked by Git can change on `git pull` and stays
   trusted. `.barnhouse/.gitignore` (`*`) makes that unusual, not impossible. Content-bound trust (option 2) is the fix if this matters.
2. **Case-insensitive file systems** (macOS, Windows): if `fs::canonicalize` returns a different case for the same directory, a trusted
   root reads as untrusted. That direction is safe, but it is not tested.
3. **Group-writable `.barnhouse/`, and write access to the root directory,** are not covered (point 7). The check-then-use window
   between resolution and later config reads remains.
4. **Windows** gets no owner check; the default ACL of `%APPDATA%` is assumed, not tested.
5. **Upgrade friction under Q1=A** (one failing command per existing workspace) is a judgement, not measured user feedback.
6. Whether `agent()` / `session_for_process` touches the database for an unavailable server is unverified until P3.
7. An agent with a shell can run `barnhouse workspace trust --yes` itself. That is the host's permission model, as for the CLI acting
   as the human for memory approvals (threat model, Memory safety). A prompt-injected agent could equally run any other program.

## Architect ruling (2026-12-23, security round 1)

Read on branch `phase-42-42C8a` (5144760..c5ed2ac). No finding changes a user answer; nothing needs to go back to the user.

**DO NOW in 42C8a** (one commit per item or grouped; the new tests are named):
- **B1** (`repo_commands.rs`, `Command::Init`): trust the directory init acted on, never a database value. After `initialize` succeeds:
  `let layout = WorkspaceLayout::open_existing(&root)?;` (keep a clone of `root` before it moves), then
  `trust_created(layout.root())`. Print the "Initialized … at" line with `layout.root()` too (through `shown`), not
  `result.workspace.root_path`. Test `a_resumed_init_trusts_the_directory_not_the_database_root` (init; delete config.toml;
  `UPDATE workspaces SET root_path='/elsewhere'`; init again; `workspace trusted --json` lists exactly the canonical root).
- **S1, partial:** keep auto-trust on resume (the user's Q2 answer says "new or resumed"; see below). When `result.resumed`, push the
  warning "this directory already held a Barnhouse database, which was reused as it is; if you did not start `init` here, run
  `barnhouse workspace untrust`, move .barnhouse/ aside and run `init` again". Assert it in the B1 test.
- **S2:** add `pub fn visible(text: &str) -> Cow<'_, str>` to `barnhouse-shared/src/text.rs` (new function; `one_line` unchanged).
  It replaces U+200B–U+200F, U+202A–U+202E, U+2060–U+2064, U+2066–U+2069, U+FEFF and U+E0000–U+E007F with `\u{XXXX}`
  (uppercase hex). Add `pub fn untrusted_line(text: &str) -> String` = `truncate_chars(&visible(&one_line(text)), 300)`, and make
  the five local `shown`/`flat` helpers (`trust_commands.rs`, `workspace/lib.rs` incl. `note_suffix`, `trust.rs`, the MCP text
  in `commands.rs::unavailable_message`) call it. Unit test in `text.rs`; CLI test: a workspace directory named `a\u{202E}b` shows
  `a\u{202E}b` literally in the review and in the MCP untrusted text.
- **S3** (`commands.rs::unavailable_message`): match `WorkspaceError::NotOwned { path, reason }` and build
  "{untrusted_line(path)} is not used as a Barnhouse workspace: it is {untrusted_line(reason)}. Ask the user to fix the ownership
  or to start the server with `--workspace <path>`. Do not change ownership or permissions yourself." No `Display` reuse.
- **NotOwned CLI hint** (`error.rs::hint`): before `match self.kind()`, return for `AppError::Workspace(WorkspaceError::NotOwned{..})`
  "Barnhouse uses a workspace found from the current directory only if its .barnhouse/ and config.toml belong to you and are not
  writable by others: fix that (`ls -ld`), or pass `--workspace <path>`" (no "workspace trust", which refuses it).
- **H5** (`error.rs`, Untrusted hint): append "; an agent must ask the user before trusting a workspace".
- **H1** (`trust.rs::modify`): after `dir.create`, on Unix `check_private(&fs::metadata(&self.dir)?, &self.dir, "directory")`
  and return the problem as the error **before** `lock_file`. Test: a fresh 0777 directory → `add` errs and `lock_path()` does not exist.
- **H3** (`review`): add `Database       {shown(db)}  (exists: its contents are used as they are)` or `(not created yet)`, from
  `layout.database_path(&cfg)` and `fs::symlink_metadata(..).is_ok()`. Extend T7's review assertion.
- **H7** (`trust.rs::check_private`, the "writable by group or others" text): append "; run `chmod go-w` on it".
- **Windows dead code** (`workspace/lib.rs` test helper `fn not_owned`): move it into `mod owner` (or `#[cfg(unix)]` it).
- **`docs/api/cli.md`**: add `untrusted_workspace` (exit 16) to the error-kind list (docs commit).
- **`scripts/tool-list-sizes.py`**: it runs `mcp serve` unpinned with `cwd=ws`, so after 42C8a it would measure the untrusted
  server. Run `[binary, "--workspace", ws, "mcp", "serve"]` (older binaries accept it), and add the script to the scripts/README note.

**S1 ruling (not asked):** the narrowing is not needed. Q2's premise ("the user just created it") holds for `config.toml`, which is
what trust governs; a resumed init writes a fresh config with no repositories and no backends. The risk the report names (a planted
database's memory and symbol rows) is the same after a manual `workspace trust` and under `--workspace`: trust never vouched for the
database. Refusing trust on resume would add one command without closing that. The B1 fix plus the resume warning and H3's database
line are what this round needs. If the user wants "never on resume" anyway, it is a one-line change; it stays as answered.

**DEFER** (record each in ADR 0075's Threat model / Residuals and the threat-model 42C8 table):
- **H2** path-only trust: already Uncertain 1; content-bound trust is option 2, a design change for a later task.
- **H4** gid check: a design change to the owner rule, and no defence on macOS, where every local user's primary group is `staff`
  (gid 20). Stays Uncertain 3 ("group-writable `.barnhouse/` not covered").
- **`visible` for hook and packet text:** changes hook text and delivery fingerprints; needs `edit-context-benchmark.py`. Board row.
- **Planted database contents** (S1's residual): "a workspace's database is used as found, trusted or pinned"; a doctor check
  comparing `workspaces.root_path` with the root is a candidate follow-up (board row).

**DROP:** the `doctor_check` unpinned-unlisted Warn branch (reachable only if the trust file changes between resolution and the check;
harmless and correct); duplicate helpers beyond what S2 consolidates.
