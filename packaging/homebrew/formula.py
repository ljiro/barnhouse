#!/usr/bin/env python3
"""Write a Homebrew formula for a Barnhouse release.

Usage: python3 -I packaging/homebrew/formula.py TAG SHA256SUMS > barnhouse.rb

TAG is the release tag (e.g. v0.2.0). SHA256SUMS holds `<sha256>  <file>`
lines for the release archives built by .github/workflows/release.yml
(barnhouse-<TAG>-<target>.tar.gz). Every platform must be present.
"""

import re
import sys

REPO = "https://github.com/ljiro/barnhouse"
TARGETS = {
    ("macos", "arm"): "aarch64-apple-darwin",
    ("macos", "intel"): "x86_64-apple-darwin",
    ("linux", "arm"): "aarch64-unknown-linux-gnu",
    ("linux", "intel"): "x86_64-unknown-linux-gnu",
}


def main():
    tag, sums_path = sys.argv[1], sys.argv[2]
    if not re.fullmatch(r"v\d+\.\d+\.\d+(-[0-9A-Za-z.]+)?", tag):
        sys.exit(f"invalid tag {tag!r}: expected vMAJOR.MINOR.PATCH")
    sums = {}
    for line in open(sums_path, encoding="utf-8"):
        parts = line.split()
        if len(parts) == 2 and re.fullmatch(r"[0-9a-f]{64}", parts[0]):
            sums[parts[1].lstrip("*")] = parts[0]

    def block(os_name, cpu):
        name = f"barnhouse-{tag}-{TARGETS[(os_name, cpu)]}.tar.gz"
        if name not in sums:
            sys.exit(f"missing checksum for {name}")
        return (
            f"    on_{cpu} do\n"
            f'      url "{REPO}/releases/download/{tag}/{name}"\n'
            f'      sha256 "{sums[name]}"\n'
            f"    end\n"
        )

    print(f'''class Barnhouse < Formula
  desc "Local-first memory, context and session layer for coding agents"
  homepage "{REPO}"
  version "{tag[1:]}"
  license "MIT"

  on_macos do
{block("macos", "arm")}{block("macos", "intel")}  end

  on_linux do
{block("linux", "arm")}{block("linux", "intel")}  end

  def install
    bin.install "barnhouse"
  end

  test do
    assert_match version.to_s, shell_output("#{{bin}}/barnhouse --version")
  end
end''')


main()
