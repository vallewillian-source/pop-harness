import json
import sys
import unittest
from pathlib import Path

ADAPTER_DIR = Path(__file__).resolve().parent
REPO_DIR = ADAPTER_DIR.parents[2]
sys.path.insert(0, str(ADAPTER_DIR))

import run_case
import schema

CASE = {
    "id": "faq-001",
    "first_message": "How many days do I have to exchange a product after it arrives?",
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
            ["You have 7 days from delivery, and the product must be unused."],
            1234,
            self.calls,
            1796500799.0,
            prompt_tokens=420,
            completion_tokens=60,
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
        user, reply = self.turns
        self.assertEqual(user["role"], "user")
        self.assertEqual(user["wall_ms"], 0)
        self.assertEqual(user["tools_offered"], list(run_case.TOOL_NAMES))
        self.assertEqual(reply["role"], "assistant")
        self.assertEqual(reply["wall_ms"], 1234)
        self.assertEqual(reply["input_tokens"], 420)
        self.assertEqual(reply["output_tokens"], 60)
        self.assertEqual(reply["tools_offered"], list(run_case.TOOL_NAMES))
        self.assertEqual(reply["tool_calls"], self.calls)

    def test_the_conversation_sums_the_turns(self):
        self.assertEqual(self.conversation["turns"], 2)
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


if __name__ == "__main__":
    unittest.main()
