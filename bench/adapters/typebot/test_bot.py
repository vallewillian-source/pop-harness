import json
import sys
import unittest
from pathlib import Path

ADAPTER_DIR = Path(__file__).resolve().parent
REPO_DIR = ADAPTER_DIR.parents[2]
sys.path.insert(0, str(ADAPTER_DIR))

import run_case

TOOLS_PATH = REPO_DIR / "bench" / "mock-api" / "tools.json"


def openai_block(bot):
    for group in bot["groups"]:
        for block in group["blocks"]:
            if block.get("type") == "openai":
                return block
    return None


class BotConfigurationTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.bot = json.loads((ADAPTER_DIR / "bot.json").read_text(encoding="utf-8"))
        cls.block = openai_block(cls.bot)
        cls.contract = json.loads(TOOLS_PATH.read_text(encoding="utf-8"))["tools"]

    def test_export_is_the_published_version(self):
        self.assertEqual(self.bot["version"], "6.1")
        self.assertIsNotNone(self.block)
        self.assertEqual(self.bot["name"], "BENCH-08 store support")

    def test_model_points_at_the_fixed_endpoint(self):
        options = self.block["options"]
        self.assertEqual(options["action"], "Create chat completion")
        self.assertEqual(options["model"], "deepseek-v4.1-flash")
        self.assertEqual(options["temperature"], 0)
        serialized = json.dumps(self.bot)
        self.assertNotIn("apiKey", serialized)
        self.assertNotIn("api_key", serialized)
        self.assertNotIn("sk-", serialized)
        self.assertNotIn("opencode-go-bench", serialized)

    def test_the_six_contract_tools_are_declared_natively(self):
        tools = {tool["name"]: tool for tool in self.block["options"]["tools"]}
        expected = [entry["function"]["name"] for entry in self.contract]
        self.assertEqual(list(tools), expected)
        self.assertEqual(list(tools), list(run_case.TOOL_NAMES))
        for entry in self.contract:
            function = entry["function"]
            declared = tools[function["name"]]
            self.assertEqual(declared["type"], "function")
            self.assertEqual(declared["description"], function["description"])
            self.assertEqual(declared["code"].count("fetch("), 1)
            self.assertIn("bench-mock:18779/tools/" + function["name"], declared["code"])
            self.assertEqual(
                parameters_of(declared),
                parameters_of({"parameters": function["parameters"]}),
                function["name"],
            )

    def test_the_flow_starts_with_an_input_and_loops(self):
        block_ids = {block["id"] for group in self.bot["groups"] for block in group["blocks"]}
        event = self.bot["events"][0]
        self.assertEqual(event["type"], "start")
        start_edges = [edge for edge in self.bot["edges"] if edge["id"] == event["outgoingEdgeId"]]
        self.assertEqual(len(start_edges), 1)
        self.assertIn("groupId", start_edges[0]["to"])
        loop = [edge for edge in self.bot["edges"] if edge["from"].get("blockId") in block_ids]
        self.assertTrue(loop)
        self.assertTrue(all("groupId" in edge["to"] for edge in loop))

    def test_the_system_message_fixes_the_reference_date(self):
        messages = self.block["options"]["messages"]
        system = [message for message in messages if message["role"] == "system"]
        self.assertEqual(len(system), 1)
        self.assertIn("5 December 2026", system[0]["content"])
        dialogue = [message for message in messages if message["role"] == "Dialogue"]
        self.assertEqual(len(dialogue), 1)
        self.assertEqual(dialogue[0]["startsBy"], "user")


def parameters_of(declared):
    if "parameters" not in declared:
        return []
    parameters = declared["parameters"]
    if isinstance(parameters, dict):
        properties = parameters.get("properties", {})
        required = set(parameters.get("required", []))
        result = []
        for name, schema in properties.items():
            kind = "enum" if "enum" in schema else schema.get("type", "string")
            result.append(
                (
                    name,
                    kind,
                    schema.get("description", ""),
                    name in required,
                    tuple(schema.get("enum", [])),
                )
            )
        return sorted(result)
    result = []
    for parameter in parameters:
        result.append(
            (
                parameter.get("name"),
                parameter.get("type"),
                parameter.get("description", ""),
                bool(parameter.get("required")),
                tuple(parameter.get("values", [])),
            )
        )
    return sorted(result)


if __name__ == "__main__":
    unittest.main()
