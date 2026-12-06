import json
import shutil
import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

ADAPTER_DIR = Path(__file__).resolve().parent
REPO_DIR = ADAPTER_DIR.parents[2]
sys.path.insert(0, str(ADAPTER_DIR))

import run_case
import schema

CASE = {
    "id": "faq-001",
    "first_message": "How many days do I have to exchange a product after it arrives?",
}


def exchange(message, reply, wall_ms, calls=None, started_at=1796500799.0):
    return {
        "message": message,
        "reply": reply,
        "wall_ms": wall_ms,
        "calls": calls or [],
        "prompt_tokens": 420,
        "completion_tokens": 60,
        "started_at": started_at,
    }


def response(session_id, text):
    return {
        "sessionId": session_id,
        "messages": [{"type": "text", "content": {"type": "markdown", "markdown": text}}],
    }


class ExportTest(unittest.TestCase):
    def setUp(self):
        self.calls = [
            {
                "name": "search_knowledge",
                "args": {"query": "exchange window"},
                "ok": True,
            }
        ]
        self.turns, self.conversation = run_case.build_records(
            CASE,
            [exchange(CASE["first_message"], "You have 7 days from delivery, and the product must be unused.", 1234, self.calls)],
        )

    def test_every_turn_follows_the_bench_02_schema(self):
        for record in self.turns:
            self.assertIs(schema.validate_turn(record), record)
        self.assertIs(schema.validate_conversation(self.conversation), self.conversation)

    def test_harness_and_nulls_are_explicit(self):
        self.assertEqual(self.conversation["harness"], "typebot")
        for record in self.turns:
            self.assertEqual(record["harness"], "typebot")
            self.assertIsNone(record["internal_ms"])
            self.assertIsNone(record["jev"])
            self.assertEqual(record["model"], "deepseek-v4.1-flash")

    def test_the_reply_carries_tokens_tools_and_timing(self):
        reply, = self.turns
        self.assertEqual(reply["role"], "assistant")
        self.assertEqual(reply["wall_ms"], 1234)
        self.assertEqual(reply["input_tokens"], 420)
        self.assertEqual(reply["output_tokens"], 60)
        self.assertEqual(reply["tools_offered"], list(run_case.TOOL_NAMES))
        self.assertEqual(reply["tool_calls"], self.calls)

    def test_the_conversation_sums_the_turns(self):
        self.assertEqual(self.conversation["turns"], 1)
        self.assertEqual(self.conversation["total_wall_ms"], 1234)
        self.assertEqual(self.conversation["total_input_tokens"], 420)
        self.assertEqual(self.conversation["total_output_tokens"], 60)
        self.assertEqual(self.conversation["total_cache_read_tokens"], 0)
        self.assertEqual(self.conversation["reask_count"], 0)
        self.assertIsNone(self.conversation["judge"])

    def test_unknown_fields_are_refused(self):
        broken = dict(self.turns[0])
        broken["harness"] = "typebbot"
        with self.assertRaises(schema.SchemaError):
            schema.validate_turn(broken)

    def test_timestamps_are_iso_utc(self):
        for record in self.turns:
            self.assertRegex(record["ts"], r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$")

    def test_each_client_message_is_one_assistant_record(self):
        calls = [{"name": "get_order", "args": {"order_id": "4821"}, "ok": True}]
        turns, conversation = run_case.build_records(
            CASE,
            [
                exchange("First question.", "First reply.", 1200, calls),
                exchange("Second question.", "Second reply.", 2500, [], started_at=1796500805.0),
            ],
        )
        self.assertEqual([turn["role"] for turn in turns], ["assistant", "assistant"])
        self.assertEqual([turn["turn"] for turn in turns], [1, 2])
        self.assertEqual([turn["text"] for turn in turns], ["First reply.", "Second reply."])
        self.assertEqual([turn["wall_ms"] for turn in turns], [1200, 2500])
        self.assertEqual(turns[1]["tool_calls"], [])
        self.assertEqual(turns[0]["tool_calls"], calls)
        self.assertIsNone(turns[1]["internal_ms"])
        self.assertEqual(len(turns), 2)
        self.assertEqual(conversation["turns"], 2)
        self.assertEqual(conversation["total_wall_ms"], 3700)

    def test_the_total_is_the_sum_of_the_client_clock_of_every_turn(self):
        turns, conversation = run_case.build_records(
            CASE,
            [
                exchange("First question.", "First reply.", 10),
                exchange("Second question.", "Second reply.", 20),
                exchange("Third question.", "Third reply.", 30),
            ],
        )
        self.assertEqual(conversation["total_wall_ms"], sum(turn["wall_ms"] for turn in turns))
        self.assertEqual(conversation["total_wall_ms"], 60)


class MessageFileTest(unittest.TestCase):
    def write(self, document):
        handle = tempfile.NamedTemporaryFile("w", suffix=".json", delete=False, encoding="utf-8")
        json.dump(document, handle)
        handle.close()
        self.addCleanup(Path(handle.name).unlink)
        return handle.name

    def test_a_list_of_messages_is_read_in_order(self):
        path = self.write(["First question.", "Second question?"])
        self.assertEqual(
            run_case.load_messages(path),
            ["First question.", "Second question?"],
        )

    def test_an_empty_list_is_refused(self):
        with self.assertRaises(run_case.AdapterError):
            run_case.load_messages(self.write([]))

    def test_a_non_string_message_is_refused(self):
        with self.assertRaises(run_case.AdapterError):
            run_case.load_messages(self.write(["First question.", 7]))

    def test_a_blank_message_is_refused(self):
        with self.assertRaises(run_case.AdapterError):
            run_case.load_messages(self.write(["First question.", "   "]))


class MultiTurnRunTest(unittest.TestCase):
    def run_with(self, texts, responses, clocks):
        bodies = []

        def fake_http_json(base_url, method, path, body=None, token=None, timeout=300):
            bodies.append(body)
            return responses[len(bodies) - 1]

        config = {"base_url": "http://typebot", "typebot_id": "bot", "api_token": "test"}
        out = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, out, True)
        with mock.patch.object(run_case, "ensure_mock_api"), mock.patch.object(
            run_case, "load_config", return_value=config
        ), mock.patch.object(run_case, "http_json", side_effect=fake_http_json), mock.patch.object(
            run_case, "read_call_log", return_value=[]
        ), mock.patch.object(
            run_case, "read_usage", return_value=(11, 3)
        ), mock.patch.object(
            run_case.time, "monotonic", side_effect=clocks
        ), mock.patch("builtins.print"):
            turns, conversation = run_case.run("faq-001", out, messages=texts)
        return bodies, turns, conversation

    def test_every_message_continues_the_session_of_the_previous_call(self):
        bodies, turns, _ = self.run_with(
            ["First question.", "Second question?"],
            [response("session-1", "First reply."), response("session-2", "Second reply.")],
            [0.0, 1.25, 10.0, 12.75],
        )
        self.assertEqual(len(bodies), 2)
        self.assertEqual(bodies[0]["message"], {"type": "text", "text": "First question."})
        self.assertNotIn("sessionId", bodies[0])
        self.assertEqual(bodies[1]["message"], {"type": "text", "text": "Second question?"})
        self.assertEqual(bodies[1]["sessionId"], "session-1")
        self.assertEqual([turn["text"] for turn in turns], ["First reply.", "Second reply."])

    def test_the_next_call_uses_the_session_the_last_response_returned(self):
        bodies, _, _ = self.run_with(
            ["First question.", "Second question?", "Third question."],
            [
                response("session-1", "First reply."),
                response("session-2", "Second reply."),
                response("session-3", "Third reply."),
            ],
            [0.0, 1.0, 2.0, 3.0, 4.0, 5.0],
        )
        self.assertEqual([body.get("sessionId") for body in bodies], [None, "session-1", "session-2"])

    def test_each_turn_has_its_own_client_clock(self):
        _, turns, conversation = self.run_with(
            ["First question.", "Second question?"],
            [response("session-1", "First reply."), response("session-2", "Second reply.")],
            [0.0, 1.25, 10.0, 12.75],
        )
        self.assertEqual([turn["wall_ms"] for turn in turns], [1250, 2750])
        self.assertEqual(conversation["total_wall_ms"], 4000)
        self.assertEqual(conversation["turns"], 2)
        for turn in turns:
            self.assertIsNone(turn["internal_ms"])

    def test_without_a_message_file_the_case_first_message_opens_the_chat(self):
        bodies, turns, _ = self.run_with(
            None,
            [response("session-1", "First reply.")],
            [0.0, 1.0],
        )
        self.assertEqual(bodies[0]["message"]["text"], CASE["first_message"])
        self.assertEqual(len(turns), 1)
        self.assertEqual(turns[0]["role"], "assistant")


class InteractiveSessionTest(unittest.TestCase):
    def setUp(self):
        self.out = tempfile.mkdtemp()
        self.addCleanup(shutil.rmtree, self.out, True)
        self.bodies = []
        self.responses = [response("session-1", "First reply."), response("session-2", "Second reply.")]
        self.config = {"base_url": "http://typebot", "typebot_id": "bot", "api_token": "test"}

    def fake_http_json(self, base_url, method, path, body=None, token=None, timeout=300):
        self.bodies.append(body)
        return self.responses[len(self.bodies) - 1]

    def patch(self, clocks):
        return [
            mock.patch.object(run_case, "ensure_mock_api"),
            mock.patch.object(run_case, "load_config", return_value=self.config),
            mock.patch.object(run_case, "http_json", side_effect=self.fake_http_json),
            mock.patch.object(run_case, "read_call_log", return_value=[]),
            mock.patch.object(run_case, "read_usage", return_value=(11, 3)),
            mock.patch.object(run_case.time, "monotonic", side_effect=clocks),
        ]

    def test_the_second_message_waits_for_the_first_reply_and_the_session_is_shared(self):
        patches = self.patch([0.0, 1.0, 2.0, 3.5])
        for patch in patches:
            patch.start()
            self.addCleanup(patch.stop)
        handle = run_case.open_conversation(SimpleNamespace(case_id="faq-001"), self.out, run=3)
        self.assertEqual(self.bodies, [])
        self.assertIsNone(handle.session_id)

        first = run_case.send_message(handle, "First question.")
        self.assertEqual(first, "First reply.")
        self.assertEqual(len(self.bodies), 1)
        self.assertNotIn("sessionId", self.bodies[0])
        self.assertEqual(self.bodies[0]["message"], {"type": "text", "text": "First question."})
        self.assertEqual(handle.session_id, "session-1")

        second = run_case.send_message(handle, "Second question?")
        self.assertEqual(second, "Second reply.")
        self.assertEqual(len(self.bodies), 2)
        self.assertEqual(self.bodies[1]["sessionId"], "session-1")
        self.assertEqual(self.bodies[1]["message"], {"type": "text", "text": "Second question?"})

        turns, conversation = run_case.close_conversation(handle)
        self.assertEqual([turn["role"] for turn in turns], ["assistant", "assistant"])
        self.assertEqual([turn["wall_ms"] for turn in turns], [1000, 1500])
        self.assertEqual(conversation["case_id"], "faq-001")
        self.assertEqual(conversation["run"], 3)
        self.assertEqual(len(turns), 2)
        self.assertEqual(conversation["turns"], 2)
        self.assertEqual(conversation["total_wall_ms"], 2500)
        self.assertEqual(
            [json.loads(line) for line in (Path(self.out) / "turns.jsonl").read_text(encoding="utf-8").splitlines()],
            turns,
        )
        self.assertEqual(
            json.loads((Path(self.out) / "conversations.jsonl").read_text(encoding="utf-8")),
            conversation,
        )

    def test_a_blank_message_is_refused_before_any_request(self):
        with self.assertRaises(run_case.AdapterError):
            run_case.send_message(None, "   ")
        self.assertEqual(self.bodies, [])


if __name__ == "__main__":
    unittest.main()
