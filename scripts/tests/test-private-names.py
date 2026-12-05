#!/usr/bin/env python3
"""Test for the public-repository guard: the patterns, the case folding and the accepted lines.

The samples are built from the patterns of `scripts/private-names.txt`, so this file stores none of
the private names and the test keeps working when the list changes.
"""

import importlib.util
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
GATE = ROOT / "scripts" / "check_private_names.py"


def load_gate():
    spec = importlib.util.spec_from_file_location("check_private_names", GATE)
    if spec is None or spec.loader is None:
        raise SystemExit(f"cannot load {GATE}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def main():
    gate = load_gate()
    patterns = gate.read_patterns(gate.CONFIG)
    assert patterns, "scripts/private-names.txt has no pattern"

    assert gate.matches("a line about the harness and its flows", patterns) == [], "a clean line matched"

    for pattern, reason in patterns:
        assert reason, f"{pattern} has no reason in the list"
        assert pattern in gate.matches(pattern, patterns), pattern
        assert pattern in gate.matches(pattern.upper(), patterns), pattern
        assert pattern in gate.matches(pattern.swapcase(), patterns), pattern

    print(f"OK: the guard reads {len(patterns)} private names and matches them case-insensitively")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
