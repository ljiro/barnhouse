# 42S1 — Dependency advisories, licences and automated update PRs

Model: **Sonnet** (`implementer`). Size S. Migration: none. ADR: none. **Needs the user's approval:** turning on Dependabot makes GitHub
open pull requests in the repository. Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why
The repository is public and ships binaries built from 292 locked crates (`Cargo.lock`), but nothing checks them:
- no `cargo audit`;
- no `cargo deny`;
- no `.github/dependabot.yml`;
- Dependabot alerts are disabled in the repository settings (`gh api repos/ljiro/barnhouse` on 2026-12-19:
  `dependabot_security_updates: disabled`; the alerts endpoint answers "Dependabot alerts are disabled").

`CONTRIBUTING.md` requires permissive licences, and `THIRD_PARTY_NOTICES.md` lists them by hand. Nothing enforces either.

`cargo tree -d` shows duplicate versions that come from upstream crates: `nix` 0.31 and 0.32, `syn` 2 and 3.

## Premise check (first)
1. Quote the licence policy in `CONTRIBUTING.md` and the licence list in `THIRD_PARTY_NOTICES.md`.
2. Install `cargo-deny` **in your scratchpad only**:
   `cargo install --locked cargo-deny --root <scratchpad>/tools`, then use `<scratchpad>/tools/bin/cargo-deny`.
   Do not install anything system-wide.
3. Run `cargo deny check` with a default config, and record every finding.

## Task
1. Add `deny.toml` at the root:
   - **`[advisories]`:** RustSec database; yanked crates warn.
   - **`[licenses]`:** an allow list that matches CONTRIBUTING's policy and what `THIRD_PARTY_NOTICES.md` lists today. Anything else is an
     error.
   - **`[bans]`:** `multiple-versions = "warn"`, so the current upstream duplicates do not fail CI.
   - **`[sources]`:** crates.io only.
2. Add a CI job `deny` to `.github/workflows/ci.yml`:
   - Ubuntu only;
   - `EmbarkStudios/cargo-deny-action`, **pinned by commit SHA**; record the tag and the date you checked;
   - runs `check advisories licenses sources bans`.
3. Add `.github/dependabot.yml` with two ecosystems, `github-actions` and `cargo`:
   - weekly;
   - one grouped PR per ecosystem (`groups:` with `patterns: ["*"]`);
   - `open-pull-requests-limit: 2`.
4. **If step 1 or the premise run finds an advisory**, do not upgrade anything in this task. List each advisory: crate, version, ID, whether
   Barnhouse's code reaches the affected function (scout it), and whether a semver-compatible fix exists. The orchestrator turns real ones into
   a follow-up task.
5. **Licence mismatches** between `deny.toml` and `THIRD_PARTY_NOTICES.md`: report them, and fix `THIRD_PARTY_NOTICES.md` only if a crate is
   missing from it.

## Correctness bar
- `cargo deny check` passes locally with the new config (advisories: none, or each one listed for the orchestrator).
- The YAML parses (`ruby -ryaml -e 'YAML.load_file(ARGV[0])' <file>`; PyYAML is not installed).
- Do not push. The first CI run after the orchestrator's push is the real check; report that it is untested on GitHub.

## Done when
Commit(s) on the branch; board row `committed`; report with the advisory and licence findings. No changelog fragment (not user-visible).
**After merge, the user** may enable Dependabot alerts in the repository settings (Settings → Code security). That is a settings change only
the user can make.
