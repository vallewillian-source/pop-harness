"""Generates the POP Atende composer reference output for the HR-09 parity fixtures.

Usage (from the monorepo root):
    cd apps/backend && .venv/bin/python ../pop-harness/crates/poph-agent/tests/fixtures/composer/generate_reference.py

For each `<name>.json` in the folder, writes `<name>.expected.txt` with exactly the text that
`core.agent.instructions_composer.compose_instructions` returns today. No backend file is
changed; the composer is only imported and called.
"""

from __future__ import annotations

import json
import pathlib
import sys

ROOT_BACKEND = pathlib.Path(__file__).resolve().parents[6] / "backend"
sys.path.insert(0, str(ROOT_BACKEND))

from core.agent.instructions_composer import compose_instructions  # noqa: E402
from core.agent.instructions_models import StructuredInstructions  # noqa: E402

FOLDER = pathlib.Path(__file__).resolve().parent


def main() -> int:
    generated = 0
    for entry in sorted(FOLDER.glob("*.json")):
        payload = json.loads(entry.read_text(encoding="utf-8"))
        text = compose_instructions(StructuredInstructions.model_validate(payload))
        output = entry.with_name(entry.stem + ".expected.txt")
        output.write_text(text, encoding="utf-8")
        print(f"{entry.name}: {len(text)} characters, {len(text.encode('utf-8'))} bytes")
        generated += 1
    print(f"{generated} reference(s) generated in {FOLDER}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
