"""Tests for the benchmark smoke runner.

The tests exercise the checks the smoke applies to its records: the case
selection, the comparability booleans, the clock sum, the engine clock shape,
the judge verdict format and the record validation. They use synthetic records
and never call the harnesses, the model endpoint or Docker.
"""

import json
import tempfile
import unittest
from pathlib import Path

import run_smoke

CASE = "order-004"
HARNESS = "pop-harness"
MODEL = run_smoke.EXPECTED_MODEL
ENDPOINT = run_smoke.EXPECTED_ENDPOINT


def tool_names():
    return run_smoke.read_tool_names()


def metadata(endpoint=ENDPOINT, model=MODEL, temperature=0):
    return {
        harness: {
            "model": model,
            "endpoint": endpoint,
            "temperature": temperature,
            "native_tool_calls": True,
        }
        for harness in run_smoke.HARNESSES
    }


def engine_clock(harness):
    return 12 if harness == "pop-harness" else None


def synthetic_records(model=MODEL, tools=None, turns=2, end_reason="signal"):
    offered = tool_names() if tools is None else tools
    records = []
    for case_id in ("order-004", "exchange-001", "scheduling-001"):
        for harness in run_smoke.HARNESSES:
            records.append(
                {
                    "case_id": case_id,
                    "harness": harness,
                    "model": model,
                    "tools_offered": list(offered),
                    "turns": turns,
                    "end_reason": end_reason,
                    "turn_records": [
                        {"internal_ms": engine_clock(harness)} for _ in range(turns)
                    ],
                    "judge": {
                        "case_id": case_id,
                        "harness": harness,
                        "run": 1,
                        "resolved": True,
                        "correct": True,
                        "reason": "synthetic verdict",
                    },
                }
            )
    return records


def synthetic_clocks(records, matches=True):
    return [
        {
            "case_id": record["case_id"],
            "harness": record["harness"],
            "run": 1,
            "turns": [],
            "sum_wall_ms": 20,
            "recorded_total_wall_ms": 20,
            "matches": matches,
        }
        for record in records
    ]


def verdict(**overrides):
    value = {
        "case_id": CASE,
        "harness": HARNESS,
        "run": 1,
        "resolved": True,
        "correct": True,
        "reason": "the agent answered",
    }
    value.update(overrides)
    return value


def valid_turn(turn=1, wall_ms=10):
    return {
        "case_id": CASE,
        "harness": HARNESS,
        "run": 1,
        "turn": turn,
        "role": "assistant",
        "text": "the order is delivered",
        "wall_ms": wall_ms,
        "internal_ms": 5,
        "input_tokens": 100,
        "output_tokens": 20,
        "reasoning_tokens": 0,
        "cache_read_tokens": 0,
        "tools_offered": ["get_order"],
        "tool_calls": [],
        "jev": None,
        "model": MODEL,
        "ts": "2026-12-05T20:00:00Z",
    }


def valid_conversation(turns=2, total=20):
    return {
        "case_id": CASE,
        "harness": HARNESS,
        "run": 1,
        "turns": turns,
        "reask_count": 0,
        "words_per_response": 3,
        "total_wall_ms": total,
        "total_input_tokens": 200,
        "total_output_tokens": 40,
        "total_cache_read_tokens": 0,
        "judge": None,
    }


class SelectionTest(unittest.TestCase):
    def setUp(self):
        self.records = run_smoke.load_case_records()
        self.text = run_smoke.read_text(run_smoke.SELECTION_FILE)

    def test_selection_has_one_comparable_case_per_category(self):
        selection = run_smoke.parse_selection(self.text)
        self.assertEqual(
            [entry["category"] for entry in selection],
            list(run_smoke.REQUIRED_CATEGORIES),
        )
        chosen = run_smoke.select_cases(selection, self.records)
        self.assertEqual(len(chosen), 3)
        for entry in chosen:
            self.assertTrue(entry["reason"].strip())
            self.assertGreaterEqual(entry["record"]["max_turns"], 2)

    def test_selection_rejects_a_missing_category(self):
        lines = self.text.strip().splitlines()
        with self.assertRaises(run_smoke.SmokeError):
            run_smoke.parse_selection("\n".join(lines[:2]))

    def test_selection_rejects_an_unknown_case(self):
        selection = run_smoke.parse_selection(self.text)
        selection[0]["case_id"] = "missing-999"
        with self.assertRaises(run_smoke.SmokeError):
            run_smoke.select_cases(selection, self.records)

    def test_selection_rejects_a_wrong_category(self):
        selection = run_smoke.parse_selection(self.text)
        selection[0]["category"] = "exchange"
        with self.assertRaises(run_smoke.SmokeError):
            run_smoke.select_cases(selection, self.records)


class ComparabilityTest(unittest.TestCase):
    def test_matching_records_are_comparable(self):
        records = synthetic_records()
        result = run_smoke.comparability(
            metadata(), records, synthetic_clocks(records), tool_names()
        )
        self.assertTrue(result["all"], result["problems"])
        for name in ("model", "temperature", "base_url", "tools", "turns", "clocks", "judge"):
            self.assertTrue(result[name], name)
        self.assertEqual(result["endpoint"], ENDPOINT)
        self.assertEqual(
            result["harnesses_with_native_tool_calls"],
            sorted(run_smoke.HARNESSES),
        )

    def test_a_different_model_is_not_comparable(self):
        records = synthetic_records(model="other-model")
        result = run_smoke.comparability(
            metadata(model="other-model"), records, synthetic_clocks(records), tool_names()
        )
        self.assertFalse(result["model"])
        self.assertFalse(result["all"])

    def test_a_missing_tool_is_not_comparable(self):
        records = synthetic_records(tools=tool_names()[:5])
        result = run_smoke.comparability(
            metadata(), records, synthetic_clocks(records), tool_names()
        )
        self.assertFalse(result["tools"])
        self.assertFalse(result["all"])

    def test_a_single_turn_conversation_is_not_comparable(self):
        records = synthetic_records(turns=1)
        result = run_smoke.comparability(
            metadata(), records, synthetic_clocks(records), tool_names()
        )
        self.assertFalse(result["turns"])
        self.assertFalse(result["all"])

    def test_a_different_endpoint_is_not_comparable(self):
        records = synthetic_records()
        result = run_smoke.comparability(
            metadata(endpoint="http://127.0.0.1:1/v1"),
            records,
            synthetic_clocks(records),
            tool_names(),
        )
        self.assertFalse(result["base_url"])
        self.assertFalse(result["all"])

    def test_a_temperature_other_than_zero_is_not_comparable(self):
        records = synthetic_records()
        result = run_smoke.comparability(
            metadata(temperature=0.7), records, synthetic_clocks(records), tool_names()
        )
        self.assertFalse(result["temperature"])
        self.assertFalse(result["all"])

    def test_the_engine_clock_shape_is_enforced(self):
        records = synthetic_records()
        for record in records:
            if record["harness"] == "pop-harness":
                record["turn_records"][0]["internal_ms"] = None
            if record["harness"] == "dify":
                record["turn_records"][0]["internal_ms"] = 7
        result = run_smoke.comparability(
            metadata(), records, synthetic_clocks(records), tool_names()
        )
        self.assertFalse(result["clocks"])
        self.assertFalse(result["all"])

    def test_a_clock_sum_mismatch_is_not_comparable(self):
        records = synthetic_records()
        result = run_smoke.comparability(
            metadata(),
            records,
            synthetic_clocks(records, matches=False),
            tool_names(),
        )
        self.assertFalse(result["clocks"])
        self.assertFalse(result["all"])

    def test_the_gaps_are_recorded(self):
        records = synthetic_records()
        result = run_smoke.comparability(
            metadata(), records, synthetic_clocks(records), tool_names()
        )
        scopes = {(gap["scope"], gap["field"]) for gap in result["not_comparable"]}
        self.assertIn(("dify", "internal_ms"), scopes)
        self.assertIn(("typebot", "internal_ms"), scopes)
        self.assertIn(("all", "seed"), scopes)
        self.assertIn(("typebot", "temperature"), scopes)


class ClockTest(unittest.TestCase):
    def test_the_total_is_the_sum_of_the_turn_clocks(self):
        turns = [valid_turn(1, 10), valid_turn(2, 15)]
        conversation = valid_conversation(turns=2, total=25)
        clock = run_smoke.clock_row(CASE, HARNESS, 1, turns, conversation)
        self.assertTrue(clock["matches"])
        self.assertEqual(clock["sum_wall_ms"], 25)
        self.assertEqual(clock["recorded_total_wall_ms"], 25)
        self.assertEqual([turn["wall_ms"] for turn in clock["turns"]], [10, 15])
        self.assertEqual([turn["internal_ms"] for turn in clock["turns"]], [5, 5])

    def test_a_total_that_does_not_add_up_is_marked(self):
        turns = [valid_turn(1, 10), valid_turn(2, 15)]
        conversation = valid_conversation(turns=2, total=20)
        clock = run_smoke.clock_row(CASE, HARNESS, 1, turns, conversation)
        self.assertFalse(clock["matches"])

    def test_the_engine_clock_is_null_off_the_harness(self):
        self.assertFalse(
            run_smoke.internal_clock_ok("dify", [{"internal_ms": 3}])
        )
        self.assertTrue(
            run_smoke.internal_clock_ok("dify", [{"internal_ms": None}])
        )
        self.assertFalse(
            run_smoke.internal_clock_ok("pop-harness", [{"internal_ms": None}])
        )


class FakeBenchApiError(Exception):
    pass


class FlakyCustomer:
    def __init__(self, failures):
        self.failures = failures
        self.case = type("Case", (), {"case_id": CASE})()

    def next_message(self):
        if self.failures > 0:
            self.failures -= 1
            raise FakeBenchApiError("empty completion")
        return "hi"


class CustomerRetryTest(unittest.TestCase):
    def setUp(self):
        self.module = type("Module", (), {"BenchApiError": FakeBenchApiError})
        self.pause = lambda seconds: None

    def test_a_failed_generation_is_retried(self):
        customer = FlakyCustomer(2)
        message, retries = run_smoke.customer_message(
            customer, self.module, attempts=4, pause=self.pause
        )
        self.assertEqual(message, "hi")
        self.assertEqual(retries, 2)

    def test_a_failed_generation_stops_after_the_attempts(self):
        customer = FlakyCustomer(10)
        with self.assertRaises(run_smoke.SmokeError):
            run_smoke.customer_message(
                customer, self.module, attempts=2, pause=self.pause
            )


class VerdictTest(unittest.TestCase):
    def test_a_complete_verdict_has_no_problems(self):
        self.assertEqual(run_smoke.validate_verdict_shape(verdict()), [])

    def test_a_missing_field_is_reported(self):
        complete = verdict()
        del complete["resolved"]
        problems = run_smoke.validate_verdict_shape(complete)
        self.assertTrue(any("resolved" in problem for problem in problems))

    def test_a_non_boolean_verdict_is_reported(self):
        problems = run_smoke.validate_verdict_shape(verdict(correct="yes"))
        self.assertTrue(any("correct" in problem for problem in problems))

    def test_a_verdict_for_another_join_key_is_refused(self):
        with self.assertRaises(run_smoke.SmokeError):
            run_smoke.checked_verdict(verdict(harness="dify"), CASE, HARNESS, 1)


class RecordTest(unittest.TestCase):
    def setUp(self):
        self.schema = run_smoke.load_schema()
        self.directory = tempfile.TemporaryDirectory()
        self.out = Path(self.directory.name)

    def tearDown(self):
        self.directory.cleanup()

    def write(self, turns, conversation):
        (self.out / "turns.jsonl").write_text(
            "".join(json.dumps(record) + "\n" for record in turns), encoding="utf-8"
        )
        (self.out / "conversations.jsonl").write_text(
            json.dumps(conversation) + "\n", encoding="utf-8"
        )

    def test_a_valid_export_passes(self):
        self.write([valid_turn(1, 10), valid_turn(2, 15)], valid_conversation(2, 25))
        turns, conversation = run_smoke.validate_export(
            self.out, CASE, HARNESS, 1, self.schema
        )
        self.assertEqual(len(turns), 2)
        self.assertEqual(conversation["total_wall_ms"], 25)

    def test_a_wrong_join_key_is_refused(self):
        self.write([valid_turn(1, 10), valid_turn(2, 15)], valid_conversation(2, 25))
        with self.assertRaises(run_smoke.SmokeError):
            run_smoke.validate_export(self.out, CASE, "dify", 1, self.schema)

    def test_a_wrong_turn_count_is_refused(self):
        self.write([valid_turn(1, 10), valid_turn(2, 15)], valid_conversation(3, 25))
        with self.assertRaises(run_smoke.SmokeError):
            run_smoke.validate_export(self.out, CASE, HARNESS, 1, self.schema)

    def test_a_wrong_total_is_refused(self):
        self.write([valid_turn(1, 10), valid_turn(2, 15)], valid_conversation(2, 20))
        with self.assertRaises(run_smoke.SmokeError):
            run_smoke.validate_export(self.out, CASE, HARNESS, 1, self.schema)


class SecretTest(unittest.TestCase):
    def test_a_secret_in_the_result_is_refused(self):
        with self.assertRaises(run_smoke.SmokeError):
            run_smoke.assert_no_secret({"reason": "the key sk-test-123"}, "sk-test-123")

    def test_an_absent_secret_passes(self):
        run_smoke.assert_no_secret({"reason": "no credential here"}, "sk-test-123")

    def test_no_secret_means_no_scan(self):
        run_smoke.assert_no_secret({"reason": "nothing to hide"}, "")


class ToolContractTest(unittest.TestCase):
    def test_the_contract_has_the_six_tools(self):
        names = tool_names()
        self.assertEqual(len(names), 6)
        self.assertEqual(len(set(names)), 6)
        self.assertIn("get_order", names)
        self.assertIn("start_exchange", names)
        self.assertIn("list_slots", names)
        self.assertIn("book_slot", names)

    def test_the_offered_set_is_the_union_of_the_turns(self):
        turns = [
            {"tools_offered": ["get_order", "start_exchange"]},
            {"tools_offered": ["start_exchange", "book_slot"]},
        ]
        self.assertEqual(
            run_smoke.offered_tools(turns),
            ["book_slot", "get_order", "start_exchange"],
        )


if __name__ == "__main__":
    unittest.main()
