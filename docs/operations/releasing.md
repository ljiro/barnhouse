# Releasing and recovering a release

Releases are built by [`release.yml`](../../.github/workflows/release.yml) (ADR 0020). Pushing a tag `vMAJOR.MINOR.PATCH`
builds four targets (macOS arm64 and x86_64 on `macos-15`, Linux x86_64 and arm64 on Ubuntu 22.04), then creates a **draft** GitHub
release with the archives, `SHA256SUMS` and a Homebrew formula. Nothing is public until a maintainer publishes the draft. The tag must
equal the `version` in `Cargo.toml` and have the form `vMAJOR.MINOR.PATCH`, or the build stops at its first step.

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

- If a release for the tag exists and is **published** (not a draft), the job stops without changing anything.
- If a **draft** for the tag exists, its assets are replaced (`gh release upload --clobber`); title and notes stay as they are.
- Otherwise it creates the draft with `gh release create --draft --verify-tag`.

Then check the draft (four archives, `SHA256SUMS`, `barnhouse.rb`) and publish it by hand.

## Notes

- The macOS runner is pinned to `macos-15` (Apple silicon) so a change of `macos-latest` cannot change the SDK under a release. When
  GitHub retires that image, change the label in the matrix. The x86_64 macOS build is cross-compiled on Apple silicon and not tested
  natively.
- Manual runs use the workflow file on the branch you pick, but build the code at the tag.
