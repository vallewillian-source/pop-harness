import json
import re
import tempfile
import tomllib
import unittest
from pathlib import Path

import run_case

ROOT = Path(__file__).resolve().parents[3]
TOOLS_JSON = ROOT / "bench" / "mock-api" / "tools.json"
NAME_PATTERN = re.compile(r"^[a-z][a-z0-9_]{2,40}$")

ENDPOINT = "https://opencode.ai/inference/go/openai/v1"
MODEL = "deepseek-v4.1-flash"


class RenderConfigTest(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.data = Path(self.directory.name)

    def tearDown(self):
        self.directory.cleanup()

    def parse(self, org_id="01a24843-bb38-7160-a076-ce73cce3f8fe"):
        text = run_case.render_config(self.data, 18790, 18777, org_id)
        return tomllib.loads(text)

    def test_points_the_model_block_at_the_fixed_endpoint(self):
        config = self.parse()
        self.assertEqual(config["server"]["address"], "127.0.0.1")
        self.assertEqual(config["server"]["port"], 18790)
        self.assertEqual(config["data"]["directory"], str(self.data))
        self.assertEqual(config["llm"]["provider"], "openai_compativel")
        self.assertEqual(config["llm"]["url_base"], ENDPOINT)
        self.assertEqual(config["llm"]["key_env"], "BENCH_OPENCODE_KEY")
        self.assertEqual(config["llm"]["model"], MODEL)
        self.assertEqual(config["llm"]["temperature"], 0)

    def test_turns_the_jev_on_with_explicit_ship_gates(self):
        config = self.parse()
        jev = config["jev"]
        self.assertTrue(jev["active"])
        self.assertEqual(jev["url_base"], "https://api.typesafe.ai")
        self.assertEqual(jev["model"], "jev-latest")
        gates = jev["gates"]
        self.assertTrue(gates["g3"])
        self.assertTrue(gates["g5"])
        self.assertTrue(gates["g8"])
        self.assertTrue(gates["g9"])
        for gate in ("g1", "g2", "g4", "g6", "g7"):
            with self.subTest(gate=gate):
                self.assertFalse(gates[gate])

    def test_has_no_key_value(self):
        text = run_case.render_config(self.data, 18790, 18777, None)
        self.assertNotIn("oc_", text)
        self.assertNotIn("Bearer", text)
        self.assertNotIn("valor_do_token", text)

    def test_omits_the_tools_without_an_organization(self):
        config = self.parse(None)
        self.assertNotIn("http_tools", config)

    def test_replaces_the_service_port(self):
        config = self.parse()
        text = run_case.render_config(self.data, 19999, 18777, None)
        self.assertEqual(tomllib.loads(text)["server"]["port"], 19999)

    def test_instructions_enable_the_six_contract_tools(self):
        instructions = json.loads(
            (run_case.ADAPTER_DIR / "agent-instructions.json").read_text(
                encoding="utf-8"
            )
        )
        enabled = [
            tool["name"] for tool in instructions["tools"] if tool.get("enabled", True)
        ]
        contract = [
            entry["function"]["name"]
            for entry in json.loads(TOOLS_JSON.read_text(encoding="utf-8"))["tools"]
        ]
        self.assertEqual(sorted(enabled), sorted(contract))
        self.assertEqual(len(enabled), 6)

    def test_declares_the_six_tools_with_the_contract_schemas(self):
        config = self.parse()
        tools = config["http_tools"]["01a24843-bb38-7160-a076-ce73cce3f8fe"]
        contract = {
            entry["function"]["name"]: entry["function"]
            for entry in json.loads(TOOLS_JSON.read_text(encoding="utf-8"))["tools"]
        }
        self.assertEqual(sorted(tools), sorted(contract))
        self.assertEqual(len(tools), 6)
        for name, definition in tools.items():
            with self.subTest(tool=name):
                self.assertRegex(name, NAME_PATTERN)
                self.assertEqual(
                    definition["url"], f"http://127.0.0.1:18777/tools/{name}"
                )
                self.assertEqual(definition["method"], "POST")
                self.assertEqual(definition["parameters"], contract[name]["parameters"])
                self.assertEqual(definition["description"], contract[name]["description"])
                self.assertTrue(definition["response_fields"])
                for pointer in definition["response_fields"].values():
                    self.assertTrue(pointer.startswith("/"))


class CaseTest(unittest.TestCase):
    def test_reads_the_first_message_of_a_case(self):
        case = run_case.load_case("faq-001")
        self.assertEqual(case["id"], "faq-001")
        self.assertTrue(case["first_message"])

    def test_refuses_an_unknown_case(self):
        with self.assertRaises(run_case.RunError):
            run_case.load_case("missing-case")


if __name__ == "__main__":
    unittest.main()
