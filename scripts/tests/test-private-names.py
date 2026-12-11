#!/usr/bin/env python3
"""Test for the public-repository guard: parsing, the two outside sources and the matching.

Every pattern here is made up, so the real list never enters the repository through this test.
"""

import importlib.util
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
GATE = ROOT / "scripts" / "check_private_names.py"

SAMPLE = """# a made-up pattern, kept for the test
Example Private Widget
  another-internal-thing
"""


def load_gate():
    spec = importlib.util.spec_from_file_location("check_private_names", GATE)
    if spec is None or spec.loader is None:
        raise SystemExit(f"cannot load {GATE}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def run_git(repository, *arguments):
    result = subprocess.run(
        ["git", "-C", str(repository), *arguments],
        capture_output=True,
        text=True,
    )
    if result.returncode != 0:
        raise SystemExit(f"git {' '.join(arguments)} failed: {result.stderr.strip()}")
    return result.stdout.strip()


def main():
    gate = load_gate()
    patterns = gate.parse_patterns(SAMPLE)
    assert patterns == ["example private widget", "another-internal-thing"], patterns
    assert gate.parse_patterns("   \n\n# only a comment\n") == []

    assert gate.matches("we ship the EXAMPLE private widget here", patterns) == ["example private widget"]
    assert gate.matches("Another-Internal-Thing on this line", patterns) == ["another-internal-thing"]
    assert gate.matches("a clean line about the harness", patterns) == []
    assert gate.matches("any line at all", []) == []

    from_environment = gate.load_patterns({gate.ENVIRONMENT: SAMPLE}, home=Path("/nonexistent"))
    assert from_environment == (patterns, gate.ENVIRONMENT), from_environment

    with tempfile.TemporaryDirectory() as folder:
        path = Path(folder) / gate.FILE
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(SAMPLE, encoding="utf-8")
        from_file = gate.load_patterns({}, home=Path(folder))
        assert from_file[0] == patterns, from_file
        assert from_file[1] == path.as_posix(), from_file

        both = gate.load_patterns({gate.ENVIRONMENT: "from-the-environment"}, home=Path(folder))
        assert both == (["from-the-environment"], gate.ENVIRONMENT), both

    assert gate.load_patterns({}, home=Path("/nonexistent")) == ([], None)
    assert gate.SKIPPED == "private-name guard skipped: no list configured"

    with tempfile.TemporaryDirectory() as folder:
        repository = Path(folder)
        run_git(repository, "init", "-q")
        run_git(repository, "config", "user.name", "Guard Test")
        run_git(repository, "config", "user.email", "guard@example.invalid")
        run_git(repository, "config", "commit.gpgsign", "false")
        document = repository / "docs" / "old.md"
        document.parent.mkdir(parents=True)
        document.write_text(
            "# Document\n"
            "clean alpha\n"
            "Example Private Widget stays here.\n"
            "clean beta\n"
            "clean gamma\n"
            "clean delta\n",
            encoding="utf-8",
        )
        run_git(repository, "add", "docs/old.md")
        run_git(repository, "commit", "-q", "-m", "initial")
        base = run_git(repository, "rev-parse", "HEAD")

        original_root = gate.ROOT
        gate.ROOT = repository
        try:
            run_git(repository, "mv", "docs/old.md", "docs/new.md")
            run_git(repository, "commit", "-q", "-m", "pure rename")
            pure = list(gate.added_lines(base))
            assert pure == [], pure
            assert [hit for hit in pure if gate.matches(hit[2], patterns)] == [], pure

            moved = repository / "docs" / "new.md"
            moved.write_text(
                moved.read_text(encoding="utf-8") + "another-internal-thing on a new line\n",
                encoding="utf-8",
            )
            run_git(repository, "add", "docs/new.md")
            run_git(repository, "commit", "-q", "-m", "add a line in the moved file")
            edited = list(gate.added_lines(base))
            assert edited == [("docs/new.md", 7, "another-internal-thing on a new line")], edited
            assert gate.matches(edited[0][2], patterns) == ["another-internal-thing"], edited
        finally:
            gate.ROOT = original_root

    print(f"OK: the guard reads {len(patterns)} made-up patterns from the environment and the file")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
