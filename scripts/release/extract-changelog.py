#!/usr/bin/env python3
"""Print the CHANGELOG section of one released version for GitHub Release notes."""

import re
import sys
from pathlib import Path


def fail(message):
    print(f"extract-changelog: {message}", file=sys.stderr)
    sys.exit(1)


def main():
    if len(sys.argv) != 3:
        fail("usage: extract-changelog.py <version> <CHANGELOG.md>")
    version, changelog_path = sys.argv[1], Path(sys.argv[2])
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        fail(f"invalid release version: {version}")
    if not changelog_path.is_file():
        fail(f"changelog not found: {changelog_path}")
    text = changelog_path.read_text(encoding="utf-8")
    heading = re.compile(rf"^## \[{re.escape(version)}\][^\n]*\n", re.MULTILINE)
    match = heading.search(text)
    if match is None:
        fail(f"version {version} not found in {changelog_path}")
    rest = text[match.end():]
    next_heading = re.search(r"^## ", rest, re.MULTILINE)
    body = rest[: next_heading.start()] if next_heading else rest
    body = body.strip()
    if not body:
        fail(f"version {version} has an empty section in {changelog_path}")
    sys.stdout.write(body + "\n")


if __name__ == "__main__":
    main()
