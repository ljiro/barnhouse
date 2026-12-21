# Releasing and recovering a release

Releases are built by [`release.yml`](../../.github/workflows/release.yml) (ADR 0020). Pushing a tag `vMAJOR.MINOR.PATCH` (an optional suffix such as `-rc1` is accepted)
builds four targets (macOS arm64 and x86_64 on `macos-15`, Linux x86_64 and arm64 on Ubuntu 22.04), then creates a **draft** GitHub
release with the archives, `SHA256SUMS` and a Homebrew formula. Nothing is public until a maintainer publishes the draft. The tag must
equal the `version` in `Cargo.toml` and have the form `vMAJOR.MINOR.PATCH[-suffix]`, or the build stops at its first step.

## If a target fails

Seen on the `v0.2.0` tag run: both macOS jobs failed with "The job was not acquired by Runner of type hosted even after multiple attempts".

- The build matrix has `fail-fast: false`: the other targets finish and upload their artifacts.
- The `release` job needs every target, so **no partial release is created**.
- Each build job stops after 45 minutes and the release job after 10, so a hung runner cannot hold the run for hours.

**Recovery, first choice:** open the run in the Actions tab and choose **Re-run failed jobs**. Only the failed targets run again; the
`release` job then finds the other targets' artifacts in the same run and creates the draft.

**If the run cannot be rerun** (for example it is too old, or the workflow file changed since): Actions → **Release** → **Run workflow**,
leave the branch at `main`, and enter the existing tag (for example `v0.2.0`) as `tag`. The run checks out that tag, builds all four
targets and creates the draft. The tag must already exist; the workflow never creates or moves tags.

## Safety rules of the release job

- Before creating anything, the job lists releases (`gh release list --limit 200`; `gh release view` cannot see drafts, which have no
  tag bound yet) and looks for the tag.
- If a release for the tag is **published**, or a **draft** already exists, the job stops with a message and changes nothing. To redo a
  release, delete the stale draft (or finish it by hand) and rerun. A failed lookup also fails the job; it is never read as "none".
- Otherwise it creates the draft with `gh release create --draft --verify-tag`.

This does not get in the way of "Re-run failed jobs": the `release` job runs only after every build target has succeeded, so a run
that failed in a build has not created a draft yet.

If the `release` job itself fails after `gh release create` has made a draft (for example an asset upload failed), delete that partial
draft before rerunning: the job refuses to run while a draft exists.

Before creating the draft, the job attests the four archives (`actions/attest`, build provenance; needs `id-token: write` and
`attestations: write`). A dry run skips it. Anyone can check an archive with
`gh attestation verify <archive> --repo ljiro/barnhouse --signer-workflow ljiro/barnhouse/.github/workflows/release.yml`.
Attestation has not run yet: the first tag after 42U7 is its first test. If `gh release create` fails after the attest step, the
attestations stay for archives nobody published; that is harmless, and a rerun builds new archives with new digests.

Then check the draft (four archives, `SHA256SUMS`, `barnhouse.rb`) and publish it by hand.

## Dry run

Before tagging a new version, run a dry run of the previous tag: Actions > Release > "Run workflow", enter the previous tag (for example
`v0.2.0`) and tick `dry_run`. It builds all four targets, then in the release job:

- the lookup **reports** an existing release or draft and carries on instead of failing;
- the checksums and the Homebrew formula are built;
- the draft is **not** created (`gh release create` is skipped);
- `dist/` (four archives, `SHA256SUMS`, `barnhouse.rb`) is uploaded as the workflow artifact `release-dry-run-<tag>`.

Download the artifact and check `shasum -a 256 -c SHA256SUMS` and that `barnhouse.rb` names the tag and the four sums. The archives are
rebuilt, and the builds are not byte-reproducible: the dry run of `v0.2.0` (2026-12-20, run 50598840225) produced four sums that differ
from the published release's. **Never use a dry run's `barnhouse.rb` or `SHA256SUMS`;** take the Homebrew formula's sums from the
published release. A dry run does not
cover creating a draft or detecting a draft; the next real tag does. A tag push is never a dry run, and a normal manual run (`dry_run`
off) still refuses when a release exists.

## Notes

- The macOS runner is pinned to `macos-15` (Apple silicon) so a change of `macos-latest` cannot change the SDK under a release. When
  GitHub retires that image, change the label in the matrix. The x86_64 macOS build is cross-compiled on Apple silicon and not tested
  natively.
- Manual runs use the workflow file on the branch you pick, but build the code at the tag.
