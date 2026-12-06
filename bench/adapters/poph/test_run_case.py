import json
import re
import tempfile
import tomllib
import unittest
from pathlib import Path
from unittest import mock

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

    def test_loads_several_cases_for_one_instance(self):
        cases = run_case.load_cases(["faq-001", "faq-002"])
        self.assertEqual([case["id"] for case in cases], ["faq-001", "faq-002"])

    def test_refuses_a_repeated_case(self):
        with self.assertRaises(run_case.RunError):
            run_case.load_cases(["faq-001", "faq-001"])


class MessagesFileTest(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.base = Path(self.directory.name)

    def tearDown(self):
        self.directory.cleanup()

    def write(self, payload):
        path = self.base / "messages.json"
        path.write_text(json.dumps(payload), encoding="utf-8")
        return path

    def test_reads_the_client_messages_in_order(self):
        path = self.write(["First question?", "Second question?"])
        self.assertEqual(
            run_case.load_messages(path), ["First question?", "Second question?"]
        )

    def test_refuses_an_empty_list(self):
        with self.assertRaises(run_case.RunError):
            run_case.load_messages(self.write([]))

    def test_refuses_an_object(self):
        with self.assertRaises(run_case.RunError):
            run_case.load_messages(self.write({"messages": ["one"]}))

    def test_refuses_a_blank_message(self):
        with self.assertRaises(run_case.RunError):
            run_case.load_messages(self.write(["one", "  "]))

    def test_refuses_a_missing_file(self):
        with self.assertRaises(run_case.RunError):
            run_case.load_messages(self.base / "absent.json")


class ClientMessagesTest(unittest.TestCase):
    def test_uses_the_first_message_by_default(self):
        case = {"id": "faq-001", "first_message": "How long?", "max_turns": 12}
        self.assertEqual(run_case.client_messages(case), ["How long?"])

    def test_replaces_the_first_message_with_the_override(self):
        case = {"id": "faq-001", "first_message": "How long?", "max_turns": 12}
        self.assertEqual(
            run_case.client_messages(case, ["First?", "Second?"]),
            ["First?", "Second?"],
        )

    def test_refuses_more_messages_than_the_case_allows(self):
        case = {"id": "faq-001", "first_message": "How long?", "max_turns": 2}
        with self.assertRaises(run_case.RunError):
            run_case.client_messages(case, ["one", "two", "three"])


class CaseOutputDirTest(unittest.TestCase):
    def test_one_case_writes_to_the_root(self):
        self.assertEqual(
            run_case.case_output_dir("/tmp/bench", "faq-001", 1), Path("/tmp/bench")
        )

    def test_several_cases_write_one_subdirectory_each(self):
        self.assertEqual(
            run_case.case_output_dir("/tmp/bench", "faq-001", 2),
            Path("/tmp/bench/faq-001"),
        )


class RecordingSend:
    def __init__(self):
        self.calls = []

    def __call__(self, port, org_id, conversation, text, idempotency_key, token):
        self.calls.append(
            {
                "port": port,
                "org": org_id,
                "conversation": conversation,
                "text": text,
                "key": idempotency_key,
                "token": token,
            }
        )
        return f"turn-{len(self.calls)}", 100 * len(self.calls)


class ConverseTest(unittest.TestCase):
    def test_sends_every_message_to_the_same_conversation(self):
        send = RecordingSend()
        timings = run_case.converse(
            18790,
            "org-1",
            "conversation-1",
            ["First question?", "Second question?"],
            42,
            "token-1",
            send=send,
        )
        self.assertEqual(
            [call["text"] for call in send.calls],
            ["First question?", "Second question?"],
        )
        self.assertEqual(
            {call["conversation"] for call in send.calls}, {"conversation-1"}
        )
        self.assertEqual({call["port"] for call in send.calls}, {18790})
        self.assertNotEqual(send.calls[0]["key"], send.calls[1]["key"])
        self.assertEqual(
            timings,
            [
                {"turn": 1, "turn_id": "turn-1", "wall_ms": 100},
                {"turn": 2, "turn_id": "turn-2", "wall_ms": 200},
            ],
        )


class FakeRequest:
    def __init__(self, responses):
        self.responses = list(responses)
        self.calls = []

    def __call__(self, method, url, token, payload=None):
        self.calls.append({"method": method, "url": url, "payload": payload})
        return self.responses.pop(0)


class SendTurnTest(unittest.TestCase):
    def test_times_the_turn_on_the_client_clock(self):
        request = FakeRequest(
            [
                (202, {"turn_id": "t1"}),
                (200, {"status": "queued"}),
                (200, {"status": "succeeded"}),
            ]
        )
        ticks = iter([0.0, 0.8, 1.9, 2.5])
        paused = []
        turn_id, wall_ms = run_case.send_turn(
            18790,
            "org-1",
            "conversation-1",
            "First question?",
            "turn-42-1",
            "token-1",
            request=request,
            sleep=paused.append,
            clock=lambda: next(ticks),
        )
        self.assertEqual(turn_id, "t1")
        self.assertEqual(wall_ms, 2500)
        self.assertEqual(paused, [1])
        self.assertEqual(request.calls[0]["method"], "POST")
        self.assertTrue(request.calls[0]["url"].endswith("/conversation-1/turns"))
        self.assertEqual(
            request.calls[0]["payload"],
            {"text": "First question?", "idempotency_key": "turn-42-1"},
        )
        self.assertEqual(request.calls[1]["method"], "GET")
        self.assertTrue(request.calls[1]["url"].endswith("/turns/t1"))

    def test_refuses_a_failed_turn(self):
        request = FakeRequest(
            [
                (202, {"turn_id": "t1"}),
                (200, {"status": "failed", "error_code": "provider_error"}),
            ]
        )
        ticks = iter([0.0, 0.1, 0.2])
        with self.assertRaises(run_case.RunError):
            run_case.send_turn(
                18790,
                "org-1",
                "conversation-1",
                "First question?",
                "turn-42-1",
                "token-1",
                request=request,
                sleep=lambda seconds: None,
                clock=lambda: next(ticks),
            )

    def test_refuses_a_rejected_creation(self):
        request = FakeRequest([(500, {"message": "boom"})])
        with self.assertRaises(run_case.RunError):
            run_case.send_turn(
                18790,
                "org-1",
                "conversation-1",
                "First question?",
                "turn-42-1",
                "token-1",
                request=request,
                sleep=lambda seconds: None,
                clock=lambda: 0.0,
            )


class WriteClientTimingsTest(unittest.TestCase):
    def test_writes_the_client_clock_next_to_the_exports(self):
        with tempfile.TemporaryDirectory() as directory:
            timings = [
                {"turn": 1, "turn_id": "t1", "wall_ms": 1234},
                {"turn": 2, "turn_id": "t2", "wall_ms": 5678},
            ]
            path = run_case.write_client_timings(
                directory, "faq-001", "conversation-1", timings
            )
            self.assertEqual(path.name, run_case.CLIENT_TIMINGS)
            payload = json.loads(path.read_text(encoding="utf-8"))
            self.assertEqual(payload["case_id"], "faq-001")
            self.assertEqual(payload["conversation_id"], "conversation-1")
            self.assertEqual(payload["turns"], timings)


class EnsureModelTest(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.data = Path(self.directory.name)
        self.config = self.data / "runtime.toml"

    def tearDown(self):
        self.directory.cleanup()

    def install(self):
        models = self.data / "models"
        models.mkdir(exist_ok=True)
        for name in run_case.MODEL_FILES:
            (models / name).write_bytes(b"model")

    def test_does_not_install_when_the_model_is_present(self):
        self.install()
        with mock.patch.object(run_case.subprocess, "run") as run:
            installed = run_case.ensure_model(
                Path("poph"), self.config, self.data, True
            )
        self.assertFalse(installed)
        run.assert_not_called()

    def test_installs_once_when_the_model_is_missing(self):
        with mock.patch.object(run_case.subprocess, "run") as run:
            run.return_value = mock.Mock(returncode=0)
            installed = run_case.ensure_model(
                Path("poph"), self.config, self.data, True
            )
        self.assertTrue(installed)
        run.assert_called_once()

    def test_skips_without_the_jev(self):
        with mock.patch.object(run_case.subprocess, "run") as run:
            installed = run_case.ensure_model(
                Path("poph"), self.config, self.data, False
            )
        self.assertFalse(installed)
        run.assert_not_called()

    def test_reports_a_failed_install_without_raising(self):
        with mock.patch.object(run_case.subprocess, "run") as run:
            run.return_value = mock.Mock(returncode=1)
            installed = run_case.ensure_model(
                Path("poph"), self.config, self.data, True
            )
        self.assertFalse(installed)


if __name__ == "__main__":
    unittest.main()
