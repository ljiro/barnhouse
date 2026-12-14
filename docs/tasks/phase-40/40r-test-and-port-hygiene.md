# 40r — One CLI test binary; strict `GitInspector`; `WorkspaceName`

Agent: **Haiku**. Size S. No behaviour change. After 40o. Read
[README](README.md) first. Three independent commits.

## 1. CLI integration tests in one binary

`apps/barnhouse-cli/tests/` has 13 files; each is its own test binary
(each links everything, including bundled SQLite) and redefines helpers:
`fn barnhouse` (13 copies), `fn workspace` (11), `fn git` (10), `fn json` (7).

- Create `apps/barnhouse-cli/tests/it/main.rs` with `mod common;` (the
  helpers, once) and one `mod` per former file; move the files under
  `tests/it/`.
- **Keep `concurrency.rs` as its own binary** (it is run repeatedly by
  name: `cargo test -p barnhouse-cli --test concurrency`, and
  `.github/workflows/ci.yml` runs it serially by that name). Update any docs,
  scripts or CI that name a moved test binary (`grep -rn -- "--test " .github scripts docs CLAUDE.md`).
- Report `cargo test -p barnhouse-cli` build time before/after (cold
  target dir, once each; say it is one sample).

## 2. `GitInspector` without silent defaults

`crates/barnhouse-domain/src/ports.rs`, `trait GitInspector`: default
bodies such as `untracked_paths → Ok(Vec::new())` and
`can_hide_changes → true` let a fake or new adapter skip freshness
checks silently. Remove the defaults of `untracked_paths`, `tracked_paths`,
`can_hide_changes`, `changed_since`, `recent_commits` (check the list
against the file) and implement them explicitly in the real adapter
(`crates/barnhouse-repositories/src/lib.rs`) and the test fakes
(`crates/barnhouse-application/src/index_tests.rs`,
`crates/barnhouse-knowledge/src/native_tests.rs`; grep `impl GitInspector`).
Fakes keep their current behaviour, now written out.

## 3. `WorkspaceName` in `barnhouse-shared`

The 128-character rule is written twice: `crates/barnhouse-config/src/validate.rs`
(`> 128`) and `crates/barnhouse-domain/src/workspace.rs`
(`WORKSPACE_NAME_MAX_CHARS`, `WorkspaceName::new`). Move `WorkspaceName`
to `barnhouse-shared` (as was done for `Slug`), re-export from the domain,
and use it in config validation. Error messages unchanged.

## Check

Gate (README). No CHANGELOG entry.
