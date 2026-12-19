# Repeated developer flows (see CONTRIBUTING.md "Common tasks" for the raw commands).
# Recipes run with the repository root as the working directory, so relative
# paths passed as arguments are relative to the root; absolute paths are safer.

set shell := ["bash", "-euo", "pipefail", "-c"]

# Put the rustup shims on PATH only if the directory exists (Homebrew rustup on macOS).
prelude := 'if [ -d /opt/homebrew/opt/rustup/bin ]; then export PATH="/opt/homebrew/opt/rustup/bin:$PATH"; fi'

# List the recipes.
default:
    @just --list

# fmt, clippy and the workspace tests (the gate before reporting work).
gate:
    {{ prelude }}; cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace

# The concurrency test n times (default 5), under caffeinate when it exists; stops at the first failure.
concurrency n="5":
    #!/usr/bin/env bash
    set -euo pipefail
    {{ prelude }}
    n="{{ n }}"
    if ! [[ "$n" =~ ^[1-9][0-9]*$ ]]; then
        echo "n must be a positive integer, got '$n'" >&2
        exit 2
    fi
    run() {
        if command -v caffeinate >/dev/null 2>&1; then caffeinate -is "$@"; else "$@"; fi
    }
    for ((i = 1; i <= n; i++)); do
        echo "concurrency run $i of $n"
        if ! run cargo test -p barnhouse-cli --locked --test concurrency -- --test-threads=1; then
            echo "concurrency run $i of $n FAILED" >&2
            exit 1
        fi
    done
    echo "concurrency: $n of $n runs passed"

# Build the release binary of revision `rev` in a scratch worktree (own target dir) and copy it to `out`.
# The scratch directory is a sibling of `out` and exists while the build runs: if `out` is inside the main
# checkout it shows as untracked meanwhile, so prefer an `out` under the session scratchpad.
before-binary rev out:
    #!/usr/bin/env bash
    set -euo pipefail
    {{ prelude }}
    rev="{{ rev }}"
    out="{{ out }}"
    sha256() { if command -v shasum >/dev/null 2>&1; then shasum -a 256 "$1"; else sha256sum "$1"; fi; }
    commit="$(git rev-parse --verify --end-of-options "$rev^{commit}")"
    mkdir -p "$(dirname "$out")"
    outdir="$(cd "$(dirname "$out")" && pwd)"
    out="$outdir/$(basename "$out")"
    work="$(mktemp -d "$outdir/.before-binary.XXXXXX")"
    cleanup() {
        git worktree remove --force "$work/src" >/dev/null 2>&1 || true
        rm -rf "$work"
        git worktree prune || true
    }
    trap cleanup EXIT
    git worktree add --detach "$work/src" "$commit" >/dev/null
    # Build from inside the worktree so rustup and cargo read that revision's rust-toolchain.toml and .cargo/config.toml.
    (cd "$work/src" && CARGO_TARGET_DIR="$work/target" cargo build --release -p barnhouse-cli)
    cp "$work/target/release/barnhouse" "$out"
    echo "rev:    $rev"
    echo "commit: $commit"
    echo "binary: $out"
    sha256 "$out"

# Print the sha256 of two binaries; exit 1 if they are equal (stale-target guard, TEMPLATE.md rule 5).
same-binary a b:
    #!/usr/bin/env bash
    set -euo pipefail
    sha256() { if command -v shasum >/dev/null 2>&1; then shasum -a 256 "$1"; else sha256sum "$1"; fi; }
    a="{{ a }}"
    b="{{ b }}"
    for f in "$a" "$b"; do
        [ -f "$f" ] && [ -r "$f" ] || { echo "no such file: $f" >&2; exit 2; }
    done
    sa="$(sha256 "$a")"
    sb="$(sha256 "$b")"
    echo "$sa"
    echo "$sb"
    if [ "${sa%% *}" = "${sb%% *}" ]; then
        echo "IDENTICAL: the two binaries are the same build; touch the sources and rebuild" >&2
        exit 1
    fi
    echo "different binaries"

# Regenerate schemas/ and the configuration reference.
schemas:
    {{ prelude }}; BARNHOUSE_UPDATE_SCHEMAS=1 cargo test -p barnhouse-config

# Generate fixtures/databases/schema-v<version>-sample.db (after adding a migration).
fixture version:
    {{ prelude }}; scripts/generate-db-fixture.sh "{{ version }}"

# Check the changelog.d fragments.
fragments:
    python3 -I -B scripts/check-changelog-fragments.py

# Remove scripts/__pycache__ (left by `python3 -m py_compile`).
clean-pycache:
    rm -rf scripts/__pycache__
