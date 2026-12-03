#!/usr/bin/env python3
"""Real token counts of rendered context packets, per budget and build.

Compiles every task of an eval dataset with each given Barnhouse binary and
counts the Markdown an agent would read with `o200k_base` (OpenAI's public
encoding; Claude's tokenizer is not public and counts more). Prints mean and
maximum real tokens, Barnhouse's own estimate, and how many packets exceed
their budget.

Usage: packet-tokens.py WORKSPACE DATASET.json BINARY [BINARY...]
Needs `pip install tiktoken` (downloads the encoding once). The workspace
must already be indexed; binaries must share its schema version.
"""

import json
import statistics
import subprocess
import sys

import tiktoken


def main() -> None:
    ws, dataset, *binaries = sys.argv[1:]
    if not binaries:
        sys.exit(__doc__)
    enc = tiktoken.get_encoding("o200k_base")
    cases = json.load(open(dataset))["cases"]
    for budget in (2000, 8000):
        for binary in binaries:
            real, estimated, over = [], [], 0
            for case in cases:
                args = [binary, "context", "compile", case["task"], "--budget", str(budget)]
                for repo in case.get("repositories", []):
                    args += ["--repo", repo]
                md = subprocess.run(args, cwd=ws, capture_output=True, text=True, check=True).stdout
                packet = json.loads(
                    subprocess.run(
                        args + ["--json"], cwd=ws, capture_output=True, text=True, check=True
                    ).stdout
                )["data"]
                n = len(enc.encode(md))
                real.append(n)
                estimated.append(packet["estimated_tokens"])
                over += n > budget
            print(
                f"{budget} {binary}: real mean {statistics.mean(real):.0f} max {max(real)}"
                f" | estimate mean {statistics.mean(estimated):.0f}"
                f" | over budget {over}/{len(cases)}"
            )


if __name__ == "__main__":
    main()
