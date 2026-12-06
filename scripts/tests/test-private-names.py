#!/usr/bin/env python3
"""Test for the public-repository guard: parsing, the two outside sources and the matching.

Every pattern here is made up, so the real list never enters the repository through this test.
"""

import importlib.util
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

    print(f"OK: the guard reads {len(patterns)} made-up patterns from the environment and the file")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
