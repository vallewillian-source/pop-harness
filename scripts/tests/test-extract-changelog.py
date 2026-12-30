#!/usr/bin/env python3
"""Test for scripts/release/extract-changelog.py on temporary changelog fixtures."""

import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
TOOL = ROOT / "scripts" / "release" / "extract-changelog.py"

failures = []


def check(name, condition, detail=""):
    if condition:
        print(f"  ok: {name}")
        return
    failures.append(name if not detail else f"{name}: {detail}")
    print(f"  FAIL: {name} {detail}")


def run(changelog_path, version):
    return subprocess.run(
        [sys.executable, str(TOOL), version, str(changelog_path)],
        capture_output=True,
        text=True,
    )


CHANGELOG = """# Changelog

## [Unreleased]

### Added

- Something new.

## [0.5.1] - 2026-12-30

### Fixed

- One fix.

### Added

- One feature.

## [0.5.0] - 2026-12-25

### Added

- Older note.
"""


def main():
    with tempfile.TemporaryDirectory() as work:
        path = Path(work) / "CHANGELOG.md"
        path.write_text(CHANGELOG, encoding="utf-8")

        result = run(path, "0.5.1")
        check("extracts released section", result.returncode == 0, result.stderr)
        check("starts with the section content", result.stdout.startswith("### Fixed"), result.stdout)
        check("includes every subsection", "One feature." in result.stdout, result.stdout)
        check("stops before older version", "Older note." not in result.stdout, result.stdout)
        check("excludes the version heading", "## [0.5.1]" not in result.stdout, result.stdout)
        check("excludes unreleased", "Something new." not in result.stdout, result.stdout)

        missing = run(path, "0.5.2")
        check("fails on missing version", missing.returncode != 0, missing.stdout)
        check("missing version error names version", "0.5.2" in missing.stderr, missing.stderr)

        invalid = run(path, "v0.5.1")
        check("fails on non numeric version", invalid.returncode != 0, invalid.stdout)

        unreleased = run(path, "Unreleased")
        check("refuses unreleased", unreleased.returncode != 0, unreleased.stdout)

        empty_path = Path(work) / "EMPTY.md"
        empty_path.write_text("## [0.5.1] - 2026-12-30\n\n## [0.5.0] - 2026-12-25\n\n- old\n", encoding="utf-8")
        empty = run(empty_path, "0.5.1")
        check("fails on empty section", empty.returncode != 0, empty.stdout)
        check("empty error mentions version", "0.5.1" in empty.stderr, empty.stderr)

        last_path = Path(work) / "LAST.md"
        last_path.write_text("# Changelog\n\n## [0.5.1] - 2026-12-30\n\n- only note.\n", encoding="utf-8")
        last = run(last_path, "0.5.1")
        check("reads final section", last.returncode == 0, last.stderr)
        check("final section content", last.stdout.strip() == "- only note.", last.stdout)

    if failures:
        print(f"extract-changelog test: {len(failures)} failure(s)", file=sys.stderr)
        sys.exit(1)
    print("extract-changelog test: OK")


if __name__ == "__main__":
    main()
