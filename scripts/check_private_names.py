#!/usr/bin/env python3
"""CI guard: fails when a change adds a private product name to this public repository.

The patterns live in `scripts/private-names.txt`, one pattern and one reason per line separated by
TAB. The file is the vocabulary of this guard, like `scripts/allow-names.txt` is the vocabulary of
the name gate, so it is out of its own scan and it is the only place the list is written.

Scope is the lines a change adds, not the whole tree: the tree already carries mentions from before
this gate existed, and rewriting them is a separate change. The baseline is the merge base of the base
commit and `HEAD` — the pull request base in CI, and `origin/main` (or the commit before HEAD) on a
workstation, resolved by `scripts/ci-base.sh`. One new mention, in any tracked file, fails, including
a change not committed yet on a workstation.

Commands:

- `bash scripts/check-private-names.sh`: check the lines added against the resolved base.
- `bash scripts/check-private-names.sh <base>`: check against the given base commit.

`scripts/tests/test-private-names.py` proves the pattern matching: its samples are built from the
patterns themselves, so the test holds no name of its own.
"""

import argparse
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CONFIG = ROOT / "scripts" / "private-names.txt"
BASE_SCRIPT = ROOT / "scripts" / "ci-base.sh"
EXEMPT = {
    "scripts/private-names.txt",
    "scripts/check_private_names.py",
    "scripts/check-private-names.sh",
    "scripts/tests/test-private-names.py",
}

HUNK = re.compile(r"^@@ -\d+(?:,\d+)? \+(\d+)(?:,\d+)? @@")


def read_patterns(path):
    entries = []
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), start=1):
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        parts = line.split("\t")
        if len(parts) != 2 or not parts[0].strip():
            raise SystemExit(f"private-names: line {number}: expected pattern and reason separated by TAB")
        entries.append((parts[0].strip(), parts[1].strip()))
    return entries


def matches(text, patterns):
    lowered = text.lower()
    return [pattern for pattern, _ in patterns if pattern.lower() in lowered]


def resolve_base(argument):
    result = subprocess.run(
        ["bash", str(BASE_SCRIPT), argument],
        capture_output=True,
        text=True,
    )
    if result.returncode != 0:
        message = result.stderr.strip() or "cannot resolve the base commit"
        raise SystemExit(f"private-names: {message}")
    return result.stdout.strip()


def merge_base(base):
    result = subprocess.run(
        ["git", "-C", str(ROOT), "merge-base", base, "HEAD"],
        capture_output=True,
        text=True,
    )
    if result.returncode == 0 and result.stdout.strip():
        return result.stdout.strip()
    return base


def added_lines(base):
    result = subprocess.run(
        [
            "git",
            "-C",
            str(ROOT),
            "diff",
            "--unified=0",
            "--no-color",
            "--no-ext-diff",
            "--no-renames",
            f"{base}",
            "--",
        ],
        capture_output=True,
        text=True,
    )
    if result.returncode != 0:
        raise SystemExit(f"private-names: git diff failed: {result.stderr.strip()}")
    current = None
    number = 0
    for line in result.stdout.splitlines():
        if line.startswith("+++ "):
            target = line[4:].strip()
            current = None if target == "/dev/null" else target[2:]
            continue
        if line.startswith("--- ") or line.startswith("diff --git"):
            continue
        found = HUNK.match(line)
        if found:
            number = int(found.group(1))
            continue
        if current is None:
            continue
        if line.startswith("+"):
            yield current, number, line[1:]
            number += 1
        elif line.startswith("-") or line.startswith("\\"):
            continue


def main():
    parser = argparse.ArgumentParser(description="fail when a change adds a private product name")
    parser.add_argument("base", nargs="?", default="")
    arguments = parser.parse_args()

    patterns = read_patterns(CONFIG)
    if not patterns:
        print("private-names: scripts/private-names.txt has no pattern", file=sys.stderr)
        return 2
    base = resolve_base(arguments.base)
    base = merge_base(base)

    hits = []
    counted = 0
    for path, number, text in added_lines(base):
        if path in EXEMPT:
            continue
        counted += 1
        for pattern in matches(text, patterns):
            hits.append((path, number, pattern))

    if hits:
        print(f"private-names: {len(hits)} line(s) add a private product name against {base}:", file=sys.stderr)
        for path, number, pattern in hits:
            print(f"{path}:{number}: {pattern}", file=sys.stderr)
        return 1

    print(f"OK: no private product name in {counted} added line(s) against {base}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
