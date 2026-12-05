import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import collect
import schema

HERE = Path(__file__).resolve().parent
FIXTURES = HERE / "fixtures"
SCRIPT = HERE / "collect.py"


def read_jsonl(path):
    with Path(path).open(encoding="utf-8") as handle:
        return [json.loads(line) for line in handle if line.strip()]


def write_export(directory, name, payload):
    path = Path(directory) / name
    path.write_text(json.dumps(payload), encoding="utf-8")
    return path


def session(**overrides):
    payload = {
        "case_id": "demo-001",
        "harness": "typebot",
        "run": 2,
        "model": "gpt-4o-mini",
        "turns": [
            {
                "turn": 1,
                "role": "assistant",
                "text": "Hello there.",
                "wall_ms": 900,
                "input_tokens": 10,
                "output_tokens": 4,
                "tools_offered": [],
                "tool_calls": [],
                "ts": "2026-12-05T20:00:00Z",
            }
        ],
    }
    payload.update(overrides)
    return payload


class FixtureTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.directory = tempfile.TemporaryDirectory()
        cls.turns, cls.conversations = collect.collect(FIXTURES, Path(cls.directory.name))
        cls.turn_rows = read_jsonl(Path(cls.directory.name) / "turns.jsonl")
        cls.conversation_rows = read_jsonl(Path(cls.directory.name) / "conversations.jsonl")

    @classmethod
    def tearDownClass(cls):
        cls.directory.cleanup()

    def record(self, case_id, turn):
        for row in self.turn_rows:
            if row["case_id"] == case_id and row["turn"] == turn:
                return row
        self.fail(f"no turn {turn} for {case_id}")

    def conversation(self, case_id):
        for row in self.conversation_rows:
            if row["case_id"] == case_id:
                return row
        self.fail(f"no conversation for {case_id}")

    def test_writes_both_files(self):
        self.assertEqual(len(self.turn_rows), 7)
        self.assertEqual(len(self.conversation_rows), 2)
        self.assertEqual(self.turns, self.turn_rows)
        self.assertEqual(self.conversations, self.conversation_rows)

    def test_every_record_follows_the_schema(self):
        for row in self.turn_rows:
            with self.subTest(record=row["case_id"], turn=row["turn"]):
                self.assertEqual(schema.validate_turn(row), row)
        for row in self.conversation_rows:
            with self.subTest(record=row["case_id"]):
                self.assertEqual(schema.validate_conversation(row), row)

    def test_every_required_field_has_a_value(self):
        for row in self.turn_rows:
            for name in schema.TURN_FIELDS:
                if name in schema.TURN_NULLABLE:
                    continue
                with self.subTest(record=row["case_id"], turn=row["turn"], field=name):
                    self.assertNotIn(row[name], (None, "", [], {}))
        for row in self.conversation_rows:
            for name in schema.CONVERSATION_FIELDS:
                if name in schema.CONVERSATION_NULLABLE:
                    continue
                with self.subTest(record=row["case_id"], field=name):
                    self.assertNotIn(row[name], (None, "", [], {}))

    def test_the_join_key_links_the_two_files(self):
        seen = {}
        for row in self.turn_rows:
            seen[(row["case_id"], row["harness"], row["run"])] = seen.get(
                (row["case_id"], row["harness"], row["run"]), 0
            ) + 1
        for row in self.conversation_rows:
            key = (row["case_id"], row["harness"], row["run"])
            with self.subTest(key=key):
                self.assertIn(key, seen)
                self.assertEqual(row["turns"], seen[key])
        self.assertEqual(len(self.conversation_rows), len({row["case_id"] for row in self.conversation_rows}))

    def test_maps_the_stored_pop_harness_row(self):
        row = self.record("faq-001", 3)
        self.assertEqual(row["harness"], "pop-harness")
        self.assertEqual(row["role"], "assistant")
        self.assertEqual(row["wall_ms"], 1234)
        self.assertEqual(row["internal_ms"], 12)
        self.assertEqual(row["input_tokens"], 318)
        self.assertEqual(row["output_tokens"], 59)
        self.assertEqual(row["reasoning_tokens"], 0)
        self.assertEqual(row["cache_read_tokens"], 0)
        self.assertEqual(row["model"], "deepseek-v4.1-flash")
        self.assertEqual(row["ts"], "2026-12-05T20:00:10Z")
        self.assertEqual(row["jev"], {"gate": "G3", "decision": "answer"})
        self.assertEqual(row["tool_calls"], [{"name": "get_order", "args": {"order_id": "4821"}, "ok": True}])
        self.assertIn("transfer_to_department", row["tools_offered"])

    def test_keeps_the_wall_time_the_harness_recorded(self):
        for number, wall_ms in zip((1, 2, 3, 4, 5), (1100, 1250, 1234, 1200, 1336)):
            with self.subTest(turn=number):
                self.assertEqual(self.record("faq-001", number)["wall_ms"], wall_ms)

    def test_keeps_the_refused_tool_call_unsuccessful(self):
        row = self.record("faq-001", 5)
        self.assertEqual(
            row["tool_calls"],
            [{"name": "search_knowledge", "args": {"query": "warranty for a used product"}, "ok": False}],
        )

    def test_keeps_what_a_platform_does_not_expose(self):
        row = self.record("order-006", 1)
        self.assertEqual(row["harness"], "dify")
        self.assertIsNone(row["internal_ms"])
        self.assertIsNone(row["jev"])
        self.assertEqual(row["cache_read_tokens"], 128)
        self.assertEqual(row["model"], "deepseek-v4.1-flash")

    def test_sums_the_conversation(self):
        self.assertEqual(
            self.conversation("faq-001"),
            {
                "case_id": "faq-001",
                "harness": "pop-harness",
                "run": 1,
                "turns": 5,
                "reask_count": 1,
                "words_per_response": 38,
                "total_wall_ms": 6120,
                "total_input_tokens": 2100,
                "total_output_tokens": 320,
                "total_cache_read_tokens": 0,
                "judge": {
                    "resolved": True,
                    "correct": True,
                    "reason": "the replies state the 7-day window, the unused condition and the 5 December 2026 deadline for order 4821",
                },
            },
        )

    def test_sums_a_platform_conversation(self):
        row = self.conversation("order-006")
        self.assertEqual(row["turns"], 2)
        self.assertEqual(row["total_wall_ms"], 3900)
        self.assertEqual(row["total_input_tokens"], 1152)
        self.assertEqual(row["total_output_tokens"], 82)
        self.assertEqual(row["total_cache_read_tokens"], 192)
        self.assertEqual(row["words_per_response"], 21)
        self.assertEqual(row["judge"]["correct"], True)


class DefaultsTest(unittest.TestCase):
    def collect_one(self, payload):
        with tempfile.TemporaryDirectory() as directory:
            write_export(directory, "demo.typebot.json", payload)
            return collect.collect(Path(directory), Path(directory) / "out")

    def test_fills_what_the_schema_requires_and_a_platform_cannot_report(self):
        turns, conversations = self.collect_one(session())
        row = turns[0]
        self.assertIsNone(row["internal_ms"])
        self.assertIsNone(row["jev"])
        self.assertEqual(row["reasoning_tokens"], 0)
        self.assertEqual(row["cache_read_tokens"], 0)
        self.assertEqual(row["model"], "gpt-4o-mini")
        self.assertIsNone(conversations[0]["judge"])
        self.assertEqual(conversations[0]["words_per_response"], 2)

    def test_reads_a_single_export_file(self):
        with tempfile.TemporaryDirectory() as directory:
            path = write_export(directory, "demo.typebot.json", session())
            turns, conversations = collect.collect(path, Path(directory) / "out")
        self.assertEqual(len(turns), 1)
        self.assertEqual(len(conversations), 1)

    def test_uses_a_turn_model_over_the_session_model(self):
        payload = session(model="gpt-4o-mini")
        payload["turns"][0]["model"] = "gpt-4o"
        turns, _ = self.collect_one(payload)
        self.assertEqual(turns[0]["model"], "gpt-4o")


class RejectionTest(unittest.TestCase):
    def rejected(self, payload, filename="demo.typebot.json"):
        with tempfile.TemporaryDirectory() as directory:
            write_export(directory, filename, payload)
            with self.assertRaises(collect.CollectError):
                collect.collect(Path(directory), Path(directory) / "out")

    def test_rejects_a_missing_field(self):
        for name in collect.TURN_REQUIRED:
            with self.subTest(field=name):
                payload = session()
                del payload["turns"][0][name]
                self.rejected(payload)

    def test_rejects_an_unknown_field(self):
        payload = session()
        payload["turns"][0]["latency"] = 12
        self.rejected(payload)

    def test_rejects_a_wrong_type(self):
        payload = session()
        payload["turns"][0]["wall_ms"] = "900"
        self.rejected(payload)

    def test_rejects_an_empty_session(self):
        self.rejected(session(turns=[]))

    def test_rejects_a_repeated_turn_number(self):
        payload = session()
        payload["turns"].append(dict(payload["turns"][0]))
        self.rejected(payload)

    def test_rejects_a_repeated_join_key(self):
        with tempfile.TemporaryDirectory() as directory:
            write_export(directory, "one.typebot.json", session())
            write_export(directory, "two.typebot.json", session())
            with self.assertRaises(collect.CollectError):
                collect.collect(Path(directory), Path(directory) / "out")

    def test_rejects_invalid_json(self):
        with tempfile.TemporaryDirectory() as directory:
            (Path(directory) / "broken.typebot.json").write_text("{", encoding="utf-8")
            with self.assertRaises(collect.CollectError):
                collect.collect(Path(directory), Path(directory) / "out")

    def test_rejects_an_input_without_an_export(self):
        with tempfile.TemporaryDirectory() as directory:
            with self.assertRaises(collect.CollectError):
                collect.collect(Path(directory), Path(directory) / "out")

    def test_rejects_a_missing_input(self):
        with self.assertRaises(collect.CollectError):
            collect.collect(HERE / "missing", HERE / "out")


class CommandLineTest(unittest.TestCase):
    def run_script(self, *arguments):
        return subprocess.run(
            [sys.executable, str(SCRIPT), *arguments],
            capture_output=True,
            text=True,
            check=False,
        )

    def test_collects_the_fixtures(self):
        with tempfile.TemporaryDirectory() as directory:
            result = self.run_script("--input", str(FIXTURES), "--out", directory)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("wrote 7 turn(s) and 2 conversation(s)", result.stdout)
            self.assertEqual(len(read_jsonl(Path(directory) / "turns.jsonl")), 7)

    def test_reports_a_bad_export(self):
        with tempfile.TemporaryDirectory() as directory:
            write_export(directory, "demo.typebot.json", session(turns=[{"turn": 1}]))
            out = Path(directory) / "out"
            result = self.run_script("--input", directory, "--out", str(out))
            self.assertEqual(result.returncode, 1)
            self.assertIn("collect:", result.stderr)
            self.assertFalse((out / "turns.jsonl").exists())

    def test_requires_both_paths(self):
        result = self.run_script("--input", str(FIXTURES))
        self.assertNotEqual(result.returncode, 0)


if __name__ == "__main__":
    unittest.main()
