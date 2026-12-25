#!/usr/bin/env python3
"""CI guard: fails when a change adds a private product name to this public repository.

The list never lives in the repository. It comes from outside, in this order:

- the `PRIVATE_NAMES` environment variable, one pattern per line (in GitHub Actions this is the
  repository secret of the same name);
- the file `~/.config/pop-harness/private-names.txt`, one pattern per line.

Blank lines and lines starting with `#` are ignored. When neither source exists — a fork, a
contributor without the list, a checkout of a pull request from a fork — the guard prints one line,
`private-name guard skipped: no list configured`, and passes, so the absence of the list never fails
a build. The patterns are matched case-insensitively and a failing line is reported by file and line
only, never by echoing the pattern into a public log.

Scope is the lines a change adds, not the whole tree: the tree already carries mentions from before
this gate existed, and rewriting them is a separate change. A line moved by a rename is not an added
line, so a pure `git mv` does not fail; a line edited or added inside a moved file still is an added
line and still fails. The baseline is the merge base of the
base commit and `HEAD` — the pull request base in CI, and `origin/main` (or the commit before HEAD)
on a workstation, resolved by `scripts/ci-base.sh`. One new mention, in any tracked file, fails,
including a change not committed yet on a workstation.

Commands:

- `bash scripts/check-private-names.sh`: check the lines added against the resolved base.
- `bash scripts/check-private-names.sh <base>`: check against the given base commit.

`scripts/tests/test-private-names.py` proves the parsing, the two sources and the matching with made-up
patterns, so the real list never enters the repository through the test either.

One generated file is out of scope: `THIRD_PARTY_NOTICES.md`, the output of
`scripts/third-party-notices.sh`. A license inventory must cite every direct dependency by its
published name, including names already present at the base in the manifests it is generated from,
so those lines are not new mentions introduced by the change.
"""

import argparse
import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BASE_SCRIPT = ROOT / "scripts" / "ci-base.sh"
ENVIRONMENT = "PRIVATE_NAMES"
FILE = Path(".config", "pop-harness", "private-names.txt")
SKIPPED = "private-name guard skipped: no list configured"
EXCLUDED_PATHS = {"THIRD_PARTY_NOTICES.md"}

HUNK = re.compile(r"^@@ -\d+(?:,\d+)? \+(\d+)(?:,\d+)? @@")


def parse_patterns(text):
    patterns = []
    for line in text.splitlines():
        candidate = line.strip()
        if not candidate or candidate.startswith("#"):
            continue
        patterns.append(candidate.lower())
    return patterns


def load_patterns(environ=None, home=None):
    environment = os.environ if environ is None else environ
    configured = environment.get(ENVIRONMENT, "")
    if configured.strip():
        return parse_patterns(configured), ENVIRONMENT
    folder = Path.home() if home is None else Path(home)
    path = folder / FILE
    if path.is_file():
        return parse_patterns(path.read_text(encoding="utf-8")), path.as_posix()
    return [], None


def matches(text, patterns):
    lowered = text.lower()
    return [pattern for pattern in patterns if pattern in lowered]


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
            "--find-renames",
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

    patterns, source = load_patterns()
    if not patterns:
        print(SKIPPED)
        return 0
    base = merge_base(resolve_base(arguments.base))

    hits = []
    counted = 0
    for path, number, text in added_lines(base):
        if path in EXCLUDED_PATHS:
            continue
        counted += 1
        if matches(text, patterns):
            hits.append((path, number))

    if hits:
        print(f"private-names: {len(hits)} line(s) add a private product name against {base}:", file=sys.stderr)
        for path, number in hits:
            print(f"{path}:{number}", file=sys.stderr)
        print("private-names: remove the name; the list is not printed on purpose", file=sys.stderr)
        return 1

    print(f"OK: no private product name in {counted} added line(s) against {base} (list from {source})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
