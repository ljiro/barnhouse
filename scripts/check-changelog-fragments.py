#!/usr/bin/env python3
"""Check changelog fragments in changelog.d/ (see changelog.d/README.md).

Usage: check-changelog-fragments.py [DIR]   (default: changelog.d next to this script's parent)
Exit 1 and print the problems if a fragment uses an unknown heading, has text
outside a section, or has a section without bullets.
"""
import pathlib
import sys

ALLOWED = {"Added", "Changed", "Fixed", "Removed", "Deprecated", "Upgrade notes"}


def check(path: pathlib.Path) -> list[str]:
    problems = []
    section = None
    bullets = 0
    for n, raw in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        line = raw.rstrip()
        if not line:
            continue
        if line.startswith("### "):
            if section is not None and bullets == 0:
                problems.append(f"{path.name}: section '{section}' has no bullets")
            section = line[4:].strip()
            bullets = 0
            if section not in ALLOWED:
                problems.append(f"{path.name}:{n}: unknown heading '{section}' (allowed: {', '.join(sorted(ALLOWED))})")
        elif line.startswith("#"):
            problems.append(f"{path.name}:{n}: only '### <section>' headings are allowed")
        elif section is None:
            problems.append(f"{path.name}:{n}: text before the first section heading")
        elif line.startswith("- "):
            bullets += 1
        elif not line.startswith("  "):
            problems.append(f"{path.name}:{n}: expected a '- ' bullet or an indented continuation")
    if section is None:
        problems.append(f"{path.name}: no section heading")
    elif bullets == 0:
        problems.append(f"{path.name}: section '{section}' has no bullets")
    return problems


def main() -> int:
    root = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else pathlib.Path(__file__).resolve().parent.parent / "changelog.d"
    problems = []
    for path in sorted(root.glob("*.md")):
        if path.name == "README.md":
            continue
        problems += check(path)
    for p in problems:
        print(p)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
