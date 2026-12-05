import json
import sys
import unittest
from pathlib import Path

ADAPTER_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(ADAPTER_DIR))

import run_case


class SeedTest(unittest.TestCase):
    def test_the_adapter_declares_no_seed_support(self):
        self.assertFalse(run_case.SEED_SUPPORTED)

    def test_the_bot_configuration_has_no_seed_option(self):
        bot = json.loads((ADAPTER_DIR / "bot.json").read_text(encoding="utf-8"))
        serialized = json.dumps(bot)
        self.assertNotIn('"seed"', serialized)
        for group in bot["groups"]:
            for block in group["blocks"]:
                if block.get("type") == "openai":
                    self.assertNotIn("seed", block["options"])

    def test_the_readme_records_the_seed_answer(self):
        readme = (ADAPTER_DIR / "README.md").read_text(encoding="utf-8")
        self.assertIn("seed", readme.lower())
        self.assertIn("does not accept", readme.lower())


if __name__ == "__main__":
    unittest.main()
