# 42U7 — Install path: binstall metadata, build provenance, install docs

Model: **Sonnet** (`implementer`). Size S. Migration: none. ADR: none. Depends on 42R1 (done), and 42R3 if it is in flight (both edit
`release.yml`). Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why (scout report 2026-12-19)
- **Cargo metadata.** `[workspace.package]` has `version`, `edition`, `rust-version`, `license = "MIT"` and `publish = false`, but **no
  `repository`**. `apps/barnhouse-cli/Cargo.toml` has no `[package.metadata.*]`. The release archives are
  `barnhouse-<tag>-<target>.tar.gz`, each containing the directory `barnhouse-<tag>-<target>/` with `barnhouse` in it.
- **Install docs.**
  - `docs/guides/getting-started.md` still says to download "from the repository's GitHub releases (once published)".
  - `README.md`'s Install section tells source builders to run `cargo build --release` and `./target/release/barnhouse`.
    `cargo install --locked --path apps/barnhouse-cli` is simpler.
- **Provenance and signing.**
  - The release has no build provenance: no `actions/attest-build-provenance`.
  - macOS binaries are unsigned, so a downloaded archive is quarantined by Gatekeeper.
  - The Homebrew tap is updated by hand (`packaging/homebrew/README.md`).

## Premise check (first)
1. Current `cargo-binstall` docs: can it install a crate that is **not on crates.io**, via `--git <url>` or a manifest path? Which metadata
   fields does it read (`pkg-url`, `bin-dir`, `pkg-fmt`), and which template variables are available (`{ repo }`, `{ version }`,
   `{ target }`, `{ bin }`, `{ binary-ext }`)? Quote the URL and the date. **If binstall needs crates.io**, skip the binstall part and say so.
2. Current `actions/attest-build-provenance`: the latest major version, the permissions it needs (`id-token: write`,
   `attestations: write`), and how `gh attestation verify` checks a file. Quote the URL and the date.

## Task
1. Add `repository = "https://github.com/ljiro/barnhouse"` to `[workspace.package]`, and `repository.workspace = true` where `[package]`
   needs it.
2. binstall metadata (if premise 1 allows) in `apps/barnhouse-cli/Cargo.toml`, matching the real archive layout:
   `pkg-url = "{ repo }/releases/download/v{ version }/barnhouse-v{ version }-{ target }.tar.gz"`,
   `bin-dir = "barnhouse-v{ version }-{ target }/{ bin }{ binary-ext }"`, `pkg-fmt = "tgz"`.
3. `release.yml`'s release job: attest the tarballs, with the action pinned by SHA and the job's `permissions` extended to only what it
   needs. **Skip attestation on a 42R3 dry run** (`if: ${{ !inputs.dry_run }}`) when 42R3 is merged.
4. Docs, in README Install and `getting-started.md` §1:
   - download and `shasum -a 256 -c SHA256SUMS`;
   - `gh attestation verify <archive> --repo ljiro/barnhouse`;
   - macOS: `xattr -d com.apple.quarantine ./barnhouse` for downloaded binaries;
   - `cargo install --locked --path apps/barnhouse-cli`;
   - binstall (if supported);
   - the Homebrew tap (point to `packaging/homebrew/README.md`).

   Remove "(once published)".
5. **Not in this task:** code signing and notarisation. They need an Apple Developer account, which is the user's decision. The README notes
   that the binaries are unsigned.

## Correctness bar
- `cargo metadata` parses.
- If `cargo-binstall` can be installed into the scratchpad (`cargo install --locked cargo-binstall --root <scratch>/tools`), run its dry
  run against v0.2.0 and quote the resolved URL. Otherwise state that it is untested.
- The workflow YAML parses (Ruby); the attestation is untested until the next tag. Do not push or trigger anything.

## Done when
Gate green (Cargo metadata change); `changelog.d/42U7.md` (Added: "build provenance for release archives; install instructions for
cargo-binstall"); board row `committed`.
