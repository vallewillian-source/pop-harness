import json
import re
import tempfile
import tomllib
import unittest
from pathlib import Path
from unittest import mock

import run_case
from test_export_turns import build_database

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

    def test_only_the_transfer_tool_is_terminal(self):
        config = self.parse()
        tools = config["http_tools"]["01a24843-bb38-7160-a076-ce73cce3f8fe"]
        terminal = [
            name for name, definition in tools.items() if definition.get("terminal")
        ]
        self.assertEqual(terminal, ["transfer_to_department"])

    def test_the_terminal_tool_constant_matches_the_declaration(self):
        config = self.parse()
        tools = config["http_tools"]["01a24843-bb38-7160-a076-ce73cce3f8fe"]
        declared = [
            name for name, definition in tools.items() if definition.get("terminal")
        ]
        self.assertEqual(list(run_case.TERMINAL_TOOLS), declared)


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


class FakeRequest:
    def __init__(self, responses):
        self.responses = list(responses)
        self.calls = []

    def __call__(self, method, url, token, payload=None):
        self.calls.append({"method": method, "url": url, "payload": payload})
        return self.responses.pop(0)


class SendTurnTest(unittest.TestCase):
    def test_times_the_turn_on_the_client_clock_and_returns_the_reply(self):
        request = FakeRequest(
            [
                (202, {"turn_id": "t1"}),
                (200, {"status": "queued"}),
                (200, {"status": "succeeded", "reply_text": "First answer."}),
            ]
        )
        ticks = iter([0.0, 0.8, 1.9, 2.5])
        paused = []
        turn_id, wall_ms, reply = run_case.send_turn(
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
        self.assertEqual(reply, "First answer.")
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

    def test_a_transferred_conversation_ends_the_send_without_polling(self):
        request = FakeRequest(
            [
                (
                    409,
                    {
                        "code": "conversation_closed",
                        "message": "conversation is closed",
                    },
                )
            ]
        )
        paused = []
        with self.assertRaises(run_case.ConversationEnded) as caught:
            run_case.send_turn(
                18790,
                "org-1",
                "conversation-1",
                "Are you still there?",
                "turn-42-2",
                "token-1",
                request=request,
                sleep=paused.append,
                clock=lambda: 0.0,
            )
        message = str(caught.exception)
        self.assertIn("conversation left the agent", message)
        self.assertEqual(len(request.calls), 1)
        self.assertEqual(request.calls[0]["method"], "POST")
        self.assertEqual(paused, [])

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


class Writer:
    def __init__(self, replies=None):
        self.replies = list(replies or ["First answer.", "Second answer."])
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
        return f"t{len(self.calls)}", 100 * len(self.calls), self.replies.pop(0)


class EndingWriter(Writer):
    def __init__(self, replies, ending_at):
        super().__init__(replies)
        self.ending_at = ending_at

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
        if len(self.calls) == self.ending_at:
            raise run_case.ConversationEnded(
                "the conversation left the agent: conversation_closed"
            )
        return f"t{len(self.calls)}", 100 * len(self.calls), self.replies.pop(0)


def fake_runtime():
    return {
        "options": run_case.resolve_options({}),
        "instance": {
            "org_id": "org-1",
            "agent_id": "agent-1",
            "db": Path("/tmp/does-not-matter/harness.db"),
        },
        "port": 18790,
        "token": "token-1",
        "started": [],
        "relay": None,
        "jev_available": True,
        "jev_reason": "",
        "model_installed": False,
        "call_log": Path("/tmp/does-not-matter/mock-calls.jsonl"),
        "stopped": False,
    }


class SessionTest(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.out = Path(self.directory.name) / "out"
        self.runtime = fake_runtime()
        run_case._RUNTIME = self.runtime
        self.send = Writer()
        patcher = mock.patch.object(run_case, "send_turn", self.send)
        patcher.start()
        self.addCleanup(patcher.stop)
        self.created = []
        creator = mock.patch.object(
            run_case, "create_conversation", self.record_conversation
        )
        creator.start()
        self.addCleanup(creator.stop)
        self.exported = []

    def tearDown(self):
        run_case._RUNTIME = None
        self.directory.cleanup()

    def record_conversation(self, port, org_id, agent_id, external_ref, token):
        self.created.append(
            {
                "port": port,
                "org": org_id,
                "agent": agent_id,
                "ref": external_ref,
                "token": token,
            }
        )
        return "conversation-1"

    def open(self, case=None, run=1):
        return run_case.open_conversation(
            case or {"id": "faq-001", "first_message": "How long?", "max_turns": 12},
            self.out,
            run=run,
        )

    def test_opens_one_conversation_on_the_running_instance(self):
        handle = self.open()
        self.assertEqual(handle["case_id"], "faq-001")
        self.assertEqual(handle["conversation_id"], "conversation-1")
        self.assertEqual(handle["out_dir"], self.out)
        self.assertFalse(handle["closed"])
        self.assertEqual(handle["timings"], [])
        self.assertEqual(len(self.created), 1)
        self.assertEqual(self.created[0]["org"], "org-1")
        self.assertEqual(self.created[0]["agent"], "agent-1")
        self.assertTrue(self.created[0]["ref"].startswith("faq-001:1:"))

    def test_sends_one_message_per_call_and_returns_the_reply(self):
        handle = self.open()
        first = run_case.send_message(handle, "First question?")
        second = run_case.send_message(handle, "Second question?")
        self.assertEqual(first, "First answer.")
        self.assertEqual(second, "Second answer.")
        self.assertEqual(
            [call["text"] for call in self.send.calls],
            ["First question?", "Second question?"],
        )
        self.assertEqual(
            {call["conversation"] for call in self.send.calls}, {"conversation-1"}
        )
        self.assertNotEqual(self.send.calls[0]["key"], self.send.calls[1]["key"])
        self.assertEqual(
            handle["timings"],
            [
                {"turn": 1, "turn_id": "t1", "wall_ms": 100},
                {"turn": 2, "turn_id": "t2", "wall_ms": 200},
            ],
        )

    def test_returns_the_last_reply_when_the_conversation_left_the_agent(self):
        handle = self.open()
        writer = EndingWriter(["First answer.", "Transferring you."], ending_at=3)
        with mock.patch.object(run_case, "send_turn", writer):
            first = run_case.send_message(handle, "Who can help?")
            second = run_case.send_message(handle, "Transfer me to comercial.")
            self.assertFalse(run_case.conversation_ended(handle))
            third = run_case.send_message(handle, "Are you still there?")
        self.assertEqual(first, "First answer.")
        self.assertEqual(second, "Transferring you.")
        self.assertEqual(third, "Transferring you.")
        self.assertTrue(run_case.conversation_ended(handle))
        self.assertEqual(len(handle["timings"]), 2)
        self.assertEqual(
            [entry["message"] for entry in handle["exchanges"]],
            ["Who can help?", "Transfer me to comercial.", "Are you still there?"],
        )
        self.assertEqual(
            [call["key"].rsplit("-", 1)[-1] for call in writer.calls],
            ["1", "2", "3"],
        )

    def test_closes_a_transferred_conversation_with_the_completed_turns_only(self):
        handle = self.open(
            {"id": "transfer-001", "first_message": "Transfer me.", "max_turns": 12}
        )
        writer = EndingWriter(["First answer.", "Transferring you."], ending_at=3)
        with mock.patch.object(run_case, "send_turn", writer):
            run_case.send_message(handle, "Who can help?")
            run_case.send_message(handle, "Transfer me to comercial.")
            run_case.send_message(handle, "Are you still there?")
        database = Path(self.directory.name) / "harness.db"
        build_database(database, conversation_id=handle["conversation_id"])
        self.runtime["instance"]["db"] = database
        turns, conversation = run_case.close_conversation(handle)
        self.assertEqual(len(turns), 2)
        self.assertEqual(conversation["turns"], 2)
        self.assertEqual([record["wall_ms"] for record in turns], [100, 200])
        self.assertEqual(handle["timings"][-1]["turn"], 2)

    def test_refuses_a_message_after_the_case_ceiling(self):
        handle = self.open(
            {"id": "faq-001", "first_message": "How long?", "max_turns": 1}
        )
        run_case.send_message(handle, "First question?")
        with self.assertRaises(run_case.RunError):
            run_case.send_message(handle, "Second question?")

    def test_refuses_a_blank_message(self):
        handle = self.open()
        with self.assertRaises(run_case.RunError):
            run_case.send_message(handle, "   ")

    def test_close_writes_the_client_clock_and_returns_the_records(self):
        captured = {}

        def exporter(db_path, out_dir, **options):
            captured["db"] = Path(db_path)
            captured["out"] = Path(out_dir)
            captured["options"] = options
            payload = json.loads(
                Path(options["client_timings"]).read_text(encoding="utf-8")
            )
            captured["payload"] = payload
            return ([{"turn": 1}], {"turns": 1})

        with mock.patch.object(
            run_case.export_turns, "export_conversation", exporter
        ):
            handle = self.open()
            run_case.send_message(handle, "First question?")
            turns, conversation = run_case.close_conversation(handle)
        self.assertEqual(turns, [{"turn": 1}])
        self.assertEqual(conversation, {"turns": 1})
        self.assertTrue(handle["closed"])
        self.assertEqual(captured["out"], self.out)
        self.assertEqual(captured["options"]["conversation_id"], "conversation-1")
        self.assertEqual(captured["options"]["jev_available"], True)
        self.assertEqual(captured["payload"]["conversation_id"], "conversation-1")
        self.assertEqual(
            captured["payload"]["turns"],
            [{"turn": 1, "turn_id": "t1", "wall_ms": 100}],
        )

    def test_close_leaves_the_instance_running(self):
        with mock.patch.object(
            run_case.export_turns, "export_conversation",
            lambda *args, **options: ([], {}),
        ):
            handle = self.open()
            run_case.send_message(handle, "First question?")
            run_case.close_conversation(handle)
        self.assertFalse(self.runtime["stopped"])
        self.assertIs(run_case._RUNTIME, self.runtime)

    def test_refuses_a_second_close(self):
        with mock.patch.object(
            run_case.export_turns, "export_conversation",
            lambda *args, **options: ([], {}),
        ):
            handle = self.open()
            run_case.send_message(handle, "First question?")
            run_case.close_conversation(handle)
        with self.assertRaises(run_case.RunError):
            run_case.close_conversation(handle)

    def test_refuses_a_message_after_close(self):
        with mock.patch.object(
            run_case.export_turns, "export_conversation",
            lambda *args, **options: ([], {}),
        ):
            handle = self.open()
            run_case.send_message(handle, "First question?")
            run_case.close_conversation(handle)
        with self.assertRaises(run_case.RunError):
            run_case.send_message(handle, "Second question?")

    def test_reuses_the_running_instance_for_a_second_conversation(self):
        first = self.open()
        with mock.patch.object(
            run_case.export_turns, "export_conversation",
            lambda *args, **options: ([], {}),
        ):
            run_case.close_conversation(first)
        second = self.open(
            {"id": "faq-002", "first_message": "Can I open it?", "max_turns": 12}, run=2
        )
        self.assertEqual(len(self.created), 2)
        self.assertEqual(first["runtime"], second["runtime"])


class CaseDataTest(unittest.TestCase):
    def test_reads_the_case_file_entry(self):
        data = run_case.case_data({"id": "faq-001", "first_message": "How long?", "max_turns": 12})
        self.assertEqual(data["id"], "faq-001")
        self.assertEqual(data["max_turns"], 12)

    def test_reads_a_case_object_of_the_simulated_customer(self):
        class Case:
            case_id = "faq-001"
            first_message = "How long?"
            max_turns = None

        data = run_case.case_data(Case())
        self.assertEqual(data, {"id": "faq-001", "first_message": "How long?", "max_turns": None})

    def test_reads_a_case_id(self):
        data = run_case.case_data("faq-001")
        self.assertEqual(data["id"], "faq-001")
        self.assertTrue(data["first_message"])

    def test_refuses_a_case_without_id(self):
        with self.assertRaises(run_case.RunError):
            run_case.case_data({"first_message": "How long?"})


class RuntimeTest(unittest.TestCase):
    def tearDown(self):
        run_case._RUNTIME = None

    def test_refuses_a_second_instance_with_other_options(self):
        run_case._RUNTIME = fake_runtime()
        with self.assertRaises(run_case.RunError):
            run_case.runtime_for(run_case.resolve_options({"port": 19999}))

    def test_unknown_option_is_refused(self):
        with self.assertRaises(run_case.RunError):
            run_case.resolve_options({"ports": 18790})

    def test_shutdown_stops_the_services(self):
        runtime = fake_runtime()
        runtime["started"] = [object()]
        runtime["relay"] = object()
        run_case._RUNTIME = runtime
        with mock.patch.object(run_case, "stop_process") as stop, mock.patch.object(
            run_case.chat_relay, "stop"
        ) as relay_stop:
            run_case.shutdown()
            run_case.shutdown()
        self.assertTrue(runtime["stopped"])
        stop.assert_called_once()
        relay_stop.assert_called_once()
        self.assertIsNone(run_case._RUNTIME)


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
