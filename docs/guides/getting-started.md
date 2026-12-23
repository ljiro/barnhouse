# Getting started

This walks through a workspace from scratch: register repositories, index
them, see how they relate, record knowledge, and connect a coding agent.
Barnhouse runs locally, needs no model API, and never modifies your
repositories.

## 1. Install

Download an archive for your platform from the
[GitHub releases](https://github.com/ljiro/barnhouse/releases) together with `SHA256SUMS`, verify it, and put `barnhouse` on
your `PATH`:

```sh
shasum -a 256 -c SHA256SUMS --ignore-missing   # or: grep <archive> SHA256SUMS | shasum -a 256 -c -
gh attestation verify barnhouse-<tag>-<target>.tar.gz \
  --repo ljiro/barnhouse --signer-workflow ljiro/barnhouse/.github/workflows/release.yml
tar -xzf barnhouse-<tag>-<target>.tar.gz
cp barnhouse-<tag>-<target>/barnhouse ~/.local/bin/   # or anywhere on PATH
```

The checksum only catches a corrupted download (`SHA256SUMS` comes from the same release); the attestation is the authenticity
check.

The binaries are not code-signed or notarised. On macOS, after verifying, remove the quarantine flag Gatekeeper puts on downloads:
`xattr -d com.apple.quarantine ~/.local/bin/barnhouse`.

Homebrew: see [packaging/homebrew/README.md](../../packaging/homebrew/README.md). With cargo-binstall:
`cargo binstall --git https://github.com/ljiro/barnhouse --tag vX.Y.Z barnhouse-cli` (a plain `cargo binstall barnhouse-cli` looks
on crates.io, where Barnhouse is not published, and does not work).

Or build from source: this requires Git on `PATH` and [rustup](https://rustup.rs) (the pinned toolchain installs itself).

```sh
cargo install --locked --path apps/barnhouse-cli   # installs into ~/.cargo/bin
cargo clean                                         # optional: build output is several GB
```

## 2. Create a workspace and register repositories

A workspace is a directory with a `.barnhouse/` folder (configuration and a
SQLite database). Repositories can live inside it or anywhere else.

```sh
mkdir ~/work && cd ~/work
barnhouse init --name "My workspace"
barnhouse repo add ./web            # a Git working tree inside the workspace
barnhouse repo add ~/code/api       # or anywhere else
barnhouse repo list
```

Registering only records the path; nothing in the repository changes.

`init` also records that you trust the new workspace. Barnhouse uses a workspace
it finds from the current directory (no `--workspace`) only if you own it and
have trusted it, because its `.barnhouse/config.toml` can name a program to run.
A workspace you did not create here, such as one in a cloned repository, is
refused with exit 16 until you read its `.barnhouse/config.toml` and run
`barnhouse workspace trust` in it.

**Upgrading from before this check:** the first command you type in each existing
workspace, without `--workspace`, fails once with exit 16 and a hint. Run
`barnhouse workspace trust` there (it shows what the configuration runs, then
asks). Integrations written by `barnhouse setup` pin `--workspace` and keep
working unchanged.

## 3. Index

```sh
barnhouse index          # incremental; Ctrl-C stops at a consistent point
barnhouse index status   # snapshot, language coverage, freshness
```

The native indexer parses TypeScript, JavaScript and Python, including who
calls what (other files are tracked by hash only). After the first run you
rarely need to run it again: files agents report editing are re-indexed
right away, and every query first re-indexes files that changed on disk
(`indexing.auto_refresh`). `barnhouse watch` keeps the index current in the
foreground while you edit without an agent. Secret-looking files such
as `.env` are never read. For other languages, see the optional
[codebase-memory-mcp backend](../integrations/codebase-memory.md).

## 4. Explore

```sh
barnhouse search user service              # symbols across every repository
barnhouse trace web:src/api/users.ts       # what a file imports, transitively
barnhouse impact api#UserRecord            # what depends on a symbol
barnhouse map                              # how repositories depend on each other
```

`map` links repositories by package imports (matched to `package.json`
names) and by HTTP calls (matched to routes with the same method and path).
Links are marked *inferred* and list the files and lines on both sides.

Or open the interactive views (see [Terminal interfaces](terminal-interfaces.md)):

```sh
barnhouse ui      # full-screen dashboard
barnhouse shell   # prompt with slash commands
```

## 5. Record engineering memory

Memories are decisions, conventions, constraints and learnings with sources.
Agents can only propose them; you approve.

```sh
barnhouse memory propose --type architecture_decision \
  --title "User type lives in shared" \
  --content "Services import User from @acme/shared; never redefine it." \
  --category observed --source "shared:src/index.ts#User" --approve
barnhouse memory search --status proposed   # proposals waiting for you
barnhouse memory approve <id>
```

To share approved memories with your team, export them as Markdown and commit
the directory (`.barnhouse-context/memories/` by default, or `--dir` for a
directory inside a repository). Teammates import the files as proposals and
approve them:

```sh
barnhouse memory export            # or: --dir ../shared/memories
barnhouse memory import            # files become proposals, never approved
barnhouse memory export --check    # exits 14 if the files are out of date
```

Knowledge you already wrote down can become proposals too:

```sh
barnhouse memory capture docs --dry-run          # CLAUDE.md/AGENTS.md/CONTRIBUTING.md sections, ADRs
barnhouse memory capture docs
barnhouse memory capture reviews --repo backend  # recent PR review comments via your `gh` login
```

## 6. Get context for a task

```sh
barnhouse context compile "Add pagination to the users API" --budget 4000
```

The packet ranks code, related files and approved memories within a token
budget and explains every choice (`barnhouse context explain <packet>`).

## 7. Track a task across sessions

```sh
barnhouse task create "Paginate the users API" --repo api --repo web --start
barnhouse task checkpoint --summary "Route reads ?cursor" --next "Update the web client"
barnhouse task recover   # latest checkpoint, files changed since, Git drift
```

## 8. Connect a coding agent (optional)

- **MCP** — any MCP client can run `barnhouse mcp serve --workspace ~/work` and
  use the search, memory, context and task tools ([MCP_TOOLS.md](../api/MCP_TOOLS.md)).
- **Claude Code hooks** — record sessions and edited files, give the agent
  the task's recovery brief at session start (including after compaction),
  approved memories about a file before it edits it, and what depends on the
  file after ([guide](../integrations/claude-code.md)). Prompt-matched context
  is available but off unless you enable it.
  `barnhouse context file <path>` shows the same without hooks.

`barnhouse setup` connects an agent in one step. It shows the exact change to
the agent's files, writes only after you confirm, keeps a backup in
`.barnhouse/backups/setup/`, and `--remove` takes Barnhouse out again
([ADR 0020](../decisions/0020-setup-and-releases.md)):

```sh
barnhouse setup claude-code --dry-run     # see the change
barnhouse setup claude-code               # asks before writing
barnhouse setup cursor --scope user       # also codex, gemini
barnhouse setup codex --instructions      # also a short "when to use" block in AGENTS.md
barnhouse doctor                          # checks the integrations it finds
```

To watch what agents ask for, read, edit and are given while they work, open
`barnhouse ui` and press `7`, or run `barnhouse activity --follow` in a
second terminal.

## Check a change

```sh
barnhouse check --base main   # memories citing what you changed, and who uses it
```

See [ci.md](ci.md) for `--fail-on` and a GitHub Actions example.

## Housekeeping

```sh
barnhouse doctor                          # read-only health checks
barnhouse db backup ~/barnhouse-backup.db
```

### Slow searches in a large repository

Before each query Barnhouse runs one `git status`. In a repository with thousands of directories that call is most of the time: on Django
(3,277 directories) `search` took 154 ms, of which about 138 ms was Git; with Git's untracked cache on, 33 ms (Phase 41e,
[report](../performance/phase41e-real-search-2026-12-18.md)). Barnhouse never changes Git's configuration or index, so it cannot turn the
cache on. `barnhouse doctor` prints a `git.untracked_cache` warning (it does not make `doctor` fail) for a registered repository with at least
1,500 directories and no untracked cache. To enable it, run in that repository yourself:

```sh
git config core.untrackedCache true
git update-index --untracked-cache
git status        # once; this also refreshes stale file stat data in the index
```

A freshly cloned or checked-out tree can also carry stale index stat data, which makes every later `git status` re-compare those files until
one plain `git status` has rewritten the index (Barnhouse runs `status` without writing the index, so it never does that for you). The warning
does not detect that; the third command covers it.

Every command accepts `--json`, `--quiet`, `-v` and `--workspace <path>`.
Full reference: [CLI](../api/cli.md).
