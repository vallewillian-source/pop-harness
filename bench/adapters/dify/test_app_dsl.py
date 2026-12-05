"""Tests for the published application export and the pinned dependency."""

import re
import unittest
from pathlib import Path

import bench_dify

DIRECTORY = Path(__file__).resolve().parent


class AppDslTest(unittest.TestCase):
    def setUp(self):
        self.text = (DIRECTORY / "app-dsl.yml").read_text(encoding="utf-8")
        self.tools = bench_dify.load_tools()

    def test_app_is_an_agent_chat_with_function_calling(self):
        self.assertIn("mode: agent-chat", self.text)
        self.assertIn("strategy: function_call", self.text)
        self.assertIn("enabled: true", self.text)

    def test_the_six_contract_tools_are_configured_in_order(self):
        names = re.findall(r"tool_name:\s*(\S+)", self.text)
        self.assertEqual(names, bench_dify.tool_names(self.tools))

    def test_every_tool_uses_the_custom_api_provider(self):
        provider_ids = re.findall(r"provider_id:\s*(\S+)", self.text)
        self.assertEqual(len(provider_ids), 6)
        self.assertEqual(len(set(provider_ids)), 1)
        self.assertRegex(provider_ids[0], r"^[0-9a-f-]{36}$")
        self.assertIn("provider_type: api", self.text)

    def test_model_and_temperature_are_the_benchmark_values(self):
        self.assertIn("name: deepseek-v4.1-flash", self.text)
        self.assertIn("provider: langgenius/openai_api_compatible/openai_api_compatible", self.text)
        self.assertIn("temperature: 0", self.text)
        self.assertIn("mode: chat", self.text)

    def test_the_session_header_is_pinned(self):
        self.assertIn("x-opencode-session", self.text)
        self.assertIn("bench07-dify", self.text)
        self.assertNotIn("{{#sys.conversation_id#}}", self.text)

    def test_the_plugin_is_a_pinned_dependency(self):
        self.assertIn("langgenius/openai_api_compatible:0.0.87@", self.text)
        self.assertIn(bench_dify.PLUGIN_UNIQUE_IDENTIFIER, self.text)

    def test_the_export_carries_no_credential(self):
        lowered = self.text.lower()
        for marker in ("api_key", "secret", "password", "bearer", "sk-"):
            self.assertNotIn(marker, lowered)
        self.assertNotIn("opencode.ai", lowered)

    def test_no_workspace_specific_credential_id(self):
        self.assertNotIn("credential_id", self.text)


if __name__ == "__main__":
    unittest.main()
