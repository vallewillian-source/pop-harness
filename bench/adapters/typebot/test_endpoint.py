import json
import unittest
from pathlib import Path

ADAPTER_DIR = Path(__file__).resolve().parent
BASE_URL = "https://opencode.ai/inference/go/openai/v1"
MODEL = "deepseek-v4.1-flash"


class EndpointTest(unittest.TestCase):
    def test_the_setup_defaults_to_the_fixed_endpoint(self):
        setup = (ADAPTER_DIR / "setup.sh").read_text(encoding="utf-8")
        self.assertIn(BASE_URL, setup)
        self.assertIn(MODEL, setup)

    def test_the_readme_names_the_fixed_endpoint_and_the_header_gap(self):
        readme = (ADAPTER_DIR / "README.md").read_text(encoding="utf-8")
        self.assertIn(BASE_URL, readme)
        self.assertIn(MODEL, readme)
        self.assertIn("x-opencode-session", readme)
        self.assertIn("Temperature", readme)

    def test_the_readme_documents_the_native_session_continuation(self):
        readme = (ADAPTER_DIR / "README.md").read_text(encoding="utf-8")
        self.assertIn("Multi-turn conversation", readme)
        self.assertIn("--messages", readme)
        self.assertIn("sessionId", readme)
        self.assertIn("continueChat", readme)
        self.assertIn("open_conversation", readme)
        self.assertIn("send_message", readme)
        self.assertIn("close_conversation", readme)

    def test_the_bot_keeps_the_fixed_url_out_of_the_body(self):
        bot = json.loads((ADAPTER_DIR / "bot.json").read_text(encoding="utf-8"))
        serialized = json.dumps(bot)
        self.assertNotIn(BASE_URL, serialized)
        self.assertNotIn("x-opencode-session", serialized)
        for group in bot["groups"]:
            for block in group["blocks"]:
                if block.get("type") == "openai":
                    self.assertEqual(block["options"]["model"], MODEL)
                    self.assertEqual(block["options"]["temperature"], 0)
                    self.assertEqual(block["options"]["credentialsId"], "bench08openai")

    def test_the_shim_fixes_the_protocol_temperature(self):
        shim = (ADAPTER_DIR / "bench-header.cjs").read_text(encoding="utf-8")
        self.assertIn("payload.temperature = 0", shim)
        self.assertNotIn("payload.model =", shim)
        self.assertNotIn("payload.messages =", shim)
        self.assertNotIn("payload.tools =", shim)


if __name__ == "__main__":
    unittest.main()
