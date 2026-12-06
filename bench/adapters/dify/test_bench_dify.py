"""Tests for the Dify run: stream parsing, tool calls and BENCH-02 records."""

import json
import tempfile
import unittest
from unittest import mock
from pathlib import Path

import bench_dify


def load_tools():
    return bench_dify.load_tools()


class OpenApiTest(unittest.TestCase):
    def test_every_contract_tool_becomes_one_operation(self):
        tools = load_tools()
        document = bench_dify.build_openapi(tools, "http://mock-api:18778")
        self.assertEqual(document["servers"][0]["url"], "http://mock-api:18778")
        expected = bench_dify.tool_names(tools)
        paths = [path["post"]["operationId"] for path in document["paths"].values()]
        self.assertEqual(paths, expected)
        self.assertEqual(len(document["paths"]), 6)

    def test_schemas_copy_the_contract(self):
        tools = load_tools()
        document = bench_dify.build_openapi(tools, "http://mock-api:18778")
        by_name = {
            operation["operationId"]: operation
            for path in document["paths"].values()
            for operation in [path["post"]]
        }
        for tool in tools:
            function = tool["function"]
            parameters = function["parameters"]
            body = by_name[function["name"]]["requestBody"]["content"]["application/json"]["schema"]
            self.assertEqual(sorted(body["properties"]), sorted(parameters["properties"]))
            self.assertEqual(body["required"], parameters["required"])
            for name, property_schema in parameters["properties"].items():
                self.assertEqual(body["properties"][name]["type"], property_schema["type"])
                self.assertEqual(body["properties"][name]["description"], property_schema["description"])
                if "enum" in property_schema:
                    self.assertEqual(body["properties"][name]["enum"], property_schema["enum"])

    def test_department_enum_is_carried(self):
        document = bench_dify.build_openapi(load_tools(), "http://mock-api:18778")
        operation = next(
            path["post"]
            for path in document["paths"].values()
            if path["post"]["operationId"] == "transfer_to_department"
        )
        body = operation["requestBody"]["content"]["application/json"]["schema"]
        self.assertEqual(
            body["properties"]["department"]["enum"],
            ["comercial", "suporte", "financeiro", "logistica"],
        )


class StreamTest(unittest.TestCase):
    def test_ping_and_garbage_are_ignored(self):
        lines = [
            b"event: ping\n",
            b"data: ping\n",
            b"data: not json\n",
            b'data: {"event": "agent_message", "answer": "hi"}\n',
            b"\n",
        ]
        events = bench_dify.split_sse(lines)
        self.assertEqual(len(events), 1)
        self.assertEqual(events[0]["answer"], "hi")

    def test_replace_event_wins(self):
        events = [{"event": "agent_message", "answer": "old"}, {"event": "message_replace", "answer": "new"}]
        self.assertEqual(bench_dify.answer_text(events), "new")

    def test_duplicate_thought_events_merge_by_position(self):
        events = [
            {"event": "agent_thought", "position": 1, "thought": "", "tool": "", "tool_input": ""},
            {
                "event": "agent_thought",
                "position": 1,
                "tool": "get_order",
                "tool_input": '{"get_order": {"order_id": "4821"}}',
            },
            {
                "event": "agent_thought",
                "position": 1,
                "observation": '{"get_order": "{\\"order_id\\": \\"4821\\"}"}',
            },
        ]
        thoughts = bench_dify.merge_thoughts(events)
        self.assertEqual(len(thoughts), 1)
        calls = bench_dify.tool_calls(events)
        self.assertEqual(
            calls,
            [{"name": "get_order", "args": {"order_id": "4821"}, "ok": True}],
        )

    def test_two_tools_in_one_thought(self):
        events = [
            {
                "event": "agent_thought",
                "position": 1,
                "tool": "get_order;list_slots",
                "tool_input": '{"get_order": {"order_id": "4821"}, "list_slots": {"date": "2026-12-07"}}',
                "observation": '{"get_order": "{}", "list_slots": "{}"}',
            }
        ]
        names = [call["name"] for call in bench_dify.tool_calls(events)]
        self.assertEqual(names, ["get_order", "list_slots"])

    def test_tool_error_is_not_ok(self):
        events = [
            {
                "event": "agent_thought",
                "position": 1,
                "tool": "get_order",
                "tool_input": '{"get_order": {"order_id": "9999"}}',
                "observation": '{"get_order": "{\\"error\\": {\\"code\\": \\"not_found\\"}}"}',
            }
        ]
        self.assertFalse(bench_dify.tool_calls(events)[0]["ok"])

    def test_observation_missing_is_not_ok(self):
        events = [
            {
                "event": "agent_thought",
                "position": 1,
                "tool": "get_order",
                "tool_input": '{"get_order": {"order_id": "4821"}}',
            }
        ]
        self.assertFalse(bench_dify.tool_calls(events)[0]["ok"])


class RecordTest(unittest.TestCase):
    def events(self):
        return [
            {"event": "agent_thought", "position": 1, "tool": "", "tool_input": ""},
            {"event": "agent_message", "answer": "Looking it up."},
            {
                "event": "agent_thought",
                "position": 1,
                "tool": "search_knowledge",
                "tool_input": '{"search_knowledge": {"query": "exchange"}}',
            },
            {
                "event": "agent_thought",
                "position": 1,
                "observation": '{"search_knowledge": "{\\"answer\\": \\"7 days\\"}"}',
            },
            {"event": "agent_message", "answer": " You have 7 days."},
            {
                "event": "message_end",
                "id": "m-1",
                "metadata": {
                    "usage": {
                        "prompt_tokens": 100,
                        "completion_tokens": 20,
                        "total_tokens": 120,
                    }
                },
            },
        ]

    def test_turn_is_valid_and_nullable_fields_stay_null(self):
        schema, _ = bench_dify.load_measure()
        entry = bench_dify.turn_entry(
            self.events(),
            turn=1,
            roles=("user", "assistant"),
            model=bench_dify.MODEL,
            wall_ms=1234,
            ended_at=None,
            offered=bench_dify.tool_names(load_tools()),
        )
        session = bench_dify.session_document("faq-001", 1, bench_dify.MODEL, [entry])
        _, collect = bench_dify.load_measure()
        records, conversation = collect.session_records(session, "test")
        self.assertEqual(len(records), 1)
        self.assertIsNone(entry["internal_ms"])
        self.assertIsNone(entry["jev"])
        self.assertEqual(entry["input_tokens"], 100)
        self.assertEqual(entry["output_tokens"], 20)
        self.assertEqual(entry["cache_read_tokens"], 0)
        self.assertEqual(entry["reasoning_tokens"], 0)
        self.assertEqual(session["harness"], "dify")
        self.assertEqual(conversation["turns"], 1)
        schema.validate_turn(records[0])
        schema.validate_conversation(conversation)

    def test_stored_message_is_preferred(self):
        stored = {
            "id": "m-1",
            "answer": "You have 7 days from the delivery date.",
            "agent_thoughts": [
                {
                    "position": 1,
                    "tool": "search_knowledge",
                    "tool_input": '{"search_knowledge": {"query": "exchange"}}',
                    "observation": '{"search_knowledge": "{\\"answer\\": \\"7 days\\"}"}',
                }
            ],
        }
        entry = bench_dify.turn_entry(
            self.events(),
            turn=1,
            roles=("user", "assistant"),
            model=bench_dify.MODEL,
            wall_ms=10,
            ended_at=None,
            offered=bench_dify.tool_names(load_tools()),
            stored=stored,
        )
        self.assertEqual(entry["text"], "You have 7 days from the delivery date.")
        self.assertEqual(entry["tool_calls"][0]["name"], "search_knowledge")

    def test_write_session_writes_both_files(self):
        entry = bench_dify.turn_entry(
            self.events(),
            turn=1,
            roles=("user", "assistant"),
            model=bench_dify.MODEL,
            wall_ms=99,
            ended_at=None,
            offered=["search_knowledge"],
        )
        session = bench_dify.session_document("faq-001", 1, bench_dify.MODEL, [entry])
        with tempfile.TemporaryDirectory() as directory:
            records, conversation = bench_dify.write_session(directory, session)
            turns = [json.loads(line) for line in Path(directory, "turns.jsonl").read_text().splitlines()]
            conversations = [
                json.loads(line) for line in Path(directory, "conversations.jsonl").read_text().splitlines()
            ]
        self.assertEqual(len(records), len(turns))
        self.assertEqual(conversations, [conversation])
        self.assertEqual(turns[0]["harness"], "dify")
        self.assertEqual(conversations[0]["total_wall_ms"], 99)

    def test_case_loader_reads_the_contract(self):
        case = bench_dify.load_case("faq-001")
        self.assertEqual(case["id"], "faq-001")
        self.assertTrue(case["first_message"])
        with self.assertRaises(bench_dify.CaseError):
            bench_dify.load_case("no-such-case")


class MultiTurnTest(unittest.TestCase):
    def stream(self, calls):
        def fake_stream(query, conversation_id, app_key, user="bench-07", timeout=300):
            calls.append((query, conversation_id))
            number = len(calls)
            events = [
                {
                    "event": "message_end",
                    "id": f"m-{number}",
                    "metadata": {"usage": {"prompt_tokens": 10 * number, "completion_tokens": number}},
                }
            ]
            return events, 100 + number, "conv-1", f"m-{number}"

        return fake_stream

    def switching(self, calls):
        def fake_stream(query, conversation_id, app_key, user="bench-07", timeout=300):
            calls.append((query, conversation_id))
            number = len(calls)
            events = [{"event": "message_end", "id": f"m-{number}"}]
            return events, 10, f"conv-{number}", f"m-{number}"

        return fake_stream

    def test_one_invocation_conducts_the_whole_conversation(self):
        messages = [
            "How many days do I have to exchange a product after it arrives?",
            "And what about the shipping cost?",
        ]
        calls = []
        with tempfile.TemporaryDirectory() as directory, mock.patch.object(
            bench_dify, "stream_turn", side_effect=self.stream(calls)
        ), mock.patch.object(bench_dify, "check_mock_api"), mock.patch.object(
            bench_dify, "fetch_message", return_value=None
        ):
            records, conversation, conversation_id = bench_dify.run_case(
                "faq-001", directory, app_key="test-key", messages=messages
            )
            turns = [json.loads(line) for line in Path(directory, "turns.jsonl").read_text().splitlines()]
            exported = [
                json.loads(line) for line in Path(directory, "conversations.jsonl").read_text().splitlines()
            ]
        self.assertEqual(calls, [(messages[0], None), (messages[1], "conv-1")])
        self.assertEqual(conversation_id, "conv-1")
        self.assertEqual(len(records), 2)
        self.assertEqual(len(turns), 2)
        self.assertEqual([turn["turn"] for turn in turns], [1, 2])
        self.assertEqual([turn["role"] for turn in turns], ["assistant", "assistant"])
        self.assertEqual([turn["wall_ms"] for turn in turns], [101, 102])
        self.assertEqual([turn["internal_ms"] for turn in turns], [None, None])
        self.assertEqual([turn["input_tokens"] for turn in turns], [10, 20])
        self.assertEqual(turns[0]["tools_offered"], bench_dify.tool_names(load_tools()))
        self.assertEqual(conversation["turns"], 2)
        self.assertEqual(conversation["total_wall_ms"], 203)
        self.assertEqual(exported, [conversation])

    def test_a_new_conversation_id_is_an_error(self):
        messages = ["first", "second"]
        calls = []
        with tempfile.TemporaryDirectory() as directory, mock.patch.object(
            bench_dify, "stream_turn", side_effect=self.switching(calls)
        ), mock.patch.object(bench_dify, "check_mock_api"), mock.patch.object(
            bench_dify, "fetch_message", return_value=None
        ):
            with self.assertRaises(bench_dify.CaseError):
                bench_dify.run_case("faq-001", directory, app_key="test-key", messages=messages)

    def test_more_messages_than_the_case_limit_is_an_error(self):
        with tempfile.TemporaryDirectory() as directory:
            with self.assertRaises(bench_dify.CaseError):
                bench_dify.run_case("faq-001", directory, app_key="test-key", messages=["message"] * 13)

    def test_message_file_is_read_and_validated(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory, "messages.json")
            path.write_text(json.dumps(["one", "two"]), encoding="utf-8")
            self.assertEqual(bench_dify.load_messages(path), ["one", "two"])
            for invalid in ([], "", ["one", 2], ["one", "  "], "one"):
                path.write_text(json.dumps(invalid), encoding="utf-8")
                with self.assertRaises(bench_dify.CaseError):
                    bench_dify.load_messages(path)
            path.write_text("not json", encoding="utf-8")
            with self.assertRaises(bench_dify.CaseError):
                bench_dify.load_messages(path)
        with self.assertRaises(bench_dify.CaseError):
            bench_dify.load_messages(Path(directory, "no-such-file.json"))


class ConversationSessionTest(unittest.TestCase):
    def setUp(self):
        self.calls = []
        self.walls = []
        for target in ("check_mock_api", "fetch_message"):
            patcher = mock.patch.object(bench_dify, target, return_value=None)
            patcher.start()
            self.addCleanup(patcher.stop)

    def stream(self):
        def fake_stream(query, conversation_id, app_key, user="bench-07", timeout=300):
            self.calls.append((query, conversation_id))
            number = len(self.calls)
            events = [
                {"event": "agent_message", "answer": f"answer {number}"},
                {
                    "event": "message_end",
                    "id": f"m-{number}",
                    "metadata": {"usage": {"prompt_tokens": 10 * number, "completion_tokens": number}},
                },
            ]
            return events, self.walls[number - 1], "conv-1", f"m-{number}"

        return fake_stream

    def open(self, directory, walls):
        self.walls = list(walls)
        patcher = mock.patch.object(bench_dify, "stream_turn", side_effect=self.stream())
        patcher.start()
        self.addCleanup(patcher.stop)
        return bench_dify.open_conversation("faq-001", directory, app_key="test-key")

    def test_the_second_message_waits_for_the_first_reply(self):
        messages = [
            "How many days do I have to exchange a product after it arrives?",
            "And what about the shipping cost?",
        ]
        with tempfile.TemporaryDirectory() as directory:
            handle = self.open(directory, [250, 175])
            self.assertIsNone(handle.conversation_id)
            self.assertEqual(self.calls, [])
            self.assertEqual(bench_dify.send_message(handle, messages[0]), "answer 1")
            self.assertEqual(handle.conversation_id, "conv-1")
            self.assertEqual(self.calls, [(messages[0], None)])
            self.assertEqual(bench_dify.send_message(handle, messages[1]), "answer 2")
            self.assertEqual(self.calls, [(messages[0], None), (messages[1], "conv-1")])
            records, conversation = bench_dify.close_conversation(handle)
            turns = [json.loads(line) for line in Path(directory, "turns.jsonl").read_text().splitlines()]
            exported = [
                json.loads(line) for line in Path(directory, "conversations.jsonl").read_text().splitlines()
            ]
        self.assertEqual(len(records), 2)
        self.assertEqual([turn["turn"] for turn in turns], [1, 2])
        self.assertEqual([turn["role"] for turn in turns], ["assistant", "assistant"])
        self.assertEqual([turn["wall_ms"] for turn in turns], [250, 175])
        self.assertEqual([turn["internal_ms"] for turn in turns], [None, None])
        self.assertEqual([turn["input_tokens"] for turn in turns], [10, 20])
        self.assertEqual([turn["text"] for turn in turns], ["answer 1", "answer 2"])
        self.assertEqual(turns[1]["tools_offered"], bench_dify.tool_names(load_tools()))
        self.assertEqual(conversation["turns"], 2)
        self.assertEqual(conversation["total_wall_ms"], 425)
        self.assertEqual(exported, [conversation])

    def test_closing_twice_returns_the_same_records(self):
        with tempfile.TemporaryDirectory() as directory:
            handle = self.open(directory, [100])
            bench_dify.send_message(handle, "first")
            first = bench_dify.close_conversation(handle)
            second = bench_dify.close_conversation(handle)
        self.assertEqual(first, second)

    def test_a_closed_conversation_takes_no_more_messages(self):
        with tempfile.TemporaryDirectory() as directory:
            handle = self.open(directory, [100, 100])
            bench_dify.send_message(handle, "first")
            bench_dify.close_conversation(handle)
            with self.assertRaises(bench_dify.CaseError):
                bench_dify.send_message(handle, "second")
        self.assertEqual(len(self.calls), 1)

    def test_an_empty_conversation_cannot_be_closed(self):
        with tempfile.TemporaryDirectory() as directory:
            handle = self.open(directory, [100])
            with self.assertRaises(bench_dify.CaseError):
                bench_dify.close_conversation(handle)
            self.assertFalse(Path(directory, "turns.jsonl").exists())

    def test_the_case_limit_stops_the_message_before_sending(self):
        with tempfile.TemporaryDirectory() as directory:
            handle = self.open(directory, [100] * 13)
            for position in range(12):
                bench_dify.send_message(handle, f"message {position}")
            with self.assertRaises(bench_dify.CaseError):
                bench_dify.send_message(handle, "message 13")
        self.assertEqual(len(self.calls), 12)

    def test_an_empty_message_is_refused(self):
        with tempfile.TemporaryDirectory() as directory:
            handle = self.open(directory, [100])
            for invalid in ("", "   ", None, 7):
                with self.assertRaises(bench_dify.CaseError):
                    bench_dify.send_message(handle, invalid)
        self.assertEqual(self.calls, [])

    def test_a_switching_conversation_id_is_an_error(self):
        with tempfile.TemporaryDirectory() as directory:
            handle = self.open(directory, [10, 10])
            self.walls = [10, 10]
            self.calls = []

            def switching(query, conversation_id, app_key, user="bench-07", timeout=300):
                self.calls.append((query, conversation_id))
                return [{"event": "message_end", "id": f"m-{len(self.calls)}"}], 10, f"conv-{len(self.calls)}", None

            with mock.patch.object(bench_dify, "stream_turn", side_effect=switching):
                bench_dify.send_message(handle, "first")
                with self.assertRaises(bench_dify.CaseError):
                    bench_dify.send_message(handle, "second")
        self.assertEqual(handle.conversation_id, "conv-1")
        self.assertEqual(len(handle.turns), 1)

    def test_a_case_record_opens_the_same_way(self):
        case = bench_dify.load_case("faq-001")
        with tempfile.TemporaryDirectory() as directory:
            from_id = self.open(directory, [100])
            from_record = bench_dify.open_conversation(case, directory, app_key="test-key")
        self.assertEqual(from_id.case_id, from_record.case_id)
        self.assertEqual(from_record.case.get("first_message"), case["first_message"])


class PortableDslTest(unittest.TestCase):
    class Console:
        def __init__(self, providers):
            self.providers = providers

        def get(self, path):
            if path != "/workspaces/current/tools/api":
                raise AssertionError(path)
            return self.providers

    def test_provider_uuid_is_replaced(self):
        content = "provider_id: 11111111-1111-1111-1111-111111111111\ntool_name: get_order\n"
        parser = self.Console([{"name": bench_dify.TOOL_PROVIDER, "id": "22222222-2222-2222-2222-222222222222"}])
        self.assertIn("22222222-2222-2222-2222-222222222222", bench_dify.portable_dsl(parser, content))
        self.assertNotIn("11111111-1111-1111-1111-111111111111", bench_dify.portable_dsl(parser, content))

    def test_missing_provider_is_an_error(self):
        parser = self.Console([{"name": "another", "id": "22222222-2222-2222-2222-222222222222"}])
        with self.assertRaises(bench_dify.DifyError):
            bench_dify.portable_dsl(parser, "provider_id: 11111111-1111-1111-1111-111111111111\n")


if __name__ == "__main__":
    unittest.main()
