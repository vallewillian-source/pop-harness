import json
import unittest

import poph_reader

TIMINGS = json.dumps(
    {
        "queue_ms": 40,
        "assembly_ms": 12,
        "first_text_ms": 690,
        "total_ms": 1234,
        "tool_rounds": 1,
        "model": "deepseek-v4.1-flash",
        "end_reason": "stop",
    }
)

TOOLS = json.dumps(
    {
        "names": ["get_order", "schedule_slot"],
        "calls": [
            {
                "name": "get_order",
                "round": 0,
                "order": 1,
                "state": "executed",
                "reason": None,
                "duration_ms": 24,
                "arguments": '{"order": "4821"}',
                "result": '{"status": "shipped"}',
            },
            {
                "name": "schedule_slot",
                "round": 0,
                "order": 2,
                "state": "refused",
                "reason": "not_enabled",
                "duration_ms": 0,
                "arguments": '{"day": "Satur…[truncated]',
                "result": "",
            },
        ],
    }
)

JEV = json.dumps(
    {
        "chamada": {"perguntas": 1, "decididas_por_cache": 0, "ms": 18, "tokens": 42},
        "decisoes": [
            {"gate": "G2", "escolha": None},
            {"gate": "G3", "escolha": "answer", "confianca": 0.93},
        ],
    }
)

FINISHED = 1796500810000
STARTED = FINISHED - 1234


def row(**overrides):
    stored = {
        "input_tokens": 318,
        "output_tokens": 59,
        "tools_json": TOOLS,
        "timings_json": TIMINGS,
        "jev_json": JEV,
        "started_at": STARTED,
        "finished_at": FINISHED,
    }
    stored.update(overrides)
    return stored


class TurnMappingTest(unittest.TestCase):
    def test_maps_the_stored_row_to_the_schema(self):
        record = poph_reader.turn_record(row(), "faq-001", 1, 3, "The order shipped.")
        self.assertEqual(record["case_id"], "faq-001")
        self.assertEqual(record["harness"], "pop-harness")
        self.assertEqual(record["run"], 1)
        self.assertEqual(record["turn"], 3)
        self.assertEqual(record["role"], "assistant")
        self.assertEqual(record["text"], "The order shipped.")
        self.assertEqual(record["wall_ms"], 1234)
        self.assertEqual(record["internal_ms"], 12)
        self.assertEqual(record["input_tokens"], 318)
        self.assertEqual(record["output_tokens"], 59)
        self.assertEqual(record["reasoning_tokens"], 0)
        self.assertEqual(record["cache_read_tokens"], 0)
        self.assertEqual(record["tools_offered"], ["get_order", "schedule_slot"])
        self.assertEqual(record["jev"], {"gate": "G3", "decision": "answer"})
        self.assertEqual(record["model"], "deepseek-v4.1-flash")
        self.assertEqual(record["ts"], "2026-12-05T20:00:10Z")

    def test_does_not_recompute_the_wall_time_from_the_timestamps(self):
        record = poph_reader.turn_record(
            row(started_at=FINISHED - 999_999), "faq-001", 1, 1, "Text."
        )
        self.assertEqual(record["wall_ms"], 1234)

    def test_keeps_a_missing_internal_timing_as_null(self):
        timings = json.dumps({"total_ms": 900, "model": "deepseek-v4.1-flash"})
        record = poph_reader.turn_record(row(timings_json=timings), "faq-001", 1, 1, "Text.")
        self.assertIsNone(record["internal_ms"])
        self.assertEqual(record["wall_ms"], 900)

    def test_refuses_a_turn_without_a_total(self):
        timings = json.dumps({"assembly_ms": 12, "model": "deepseek-v4.1-flash"})
        with self.assertRaises(ValueError):
            poph_reader.turn_record(row(timings_json=timings), "faq-001", 1, 1, "Text.")

    def test_refuses_a_turn_without_token_counters(self):
        for name in ("input_tokens", "output_tokens"):
            with self.subTest(field=name):
                stored = row()
                del stored[name]
                with self.assertRaises(ValueError):
                    poph_reader.turn_record(stored, "faq-001", 1, 1, "Text.")

    def test_reads_the_api_shape_of_the_same_turn(self):
        api = {
            "input_tokens": 318,
            "output_tokens": 59,
            "tools": ["get_order"],
            "tool_calls": [{"name": "get_order", "state": "executed", "arguments": "{}"}],
            "timings": json.loads(TIMINGS),
            "jev": json.loads(JEV),
            "started_at": STARTED,
            "finished_at": FINISHED,
        }
        record = poph_reader.turn_record(api, "faq-001", 1, 3, "The order shipped.")
        self.assertEqual(record["wall_ms"], 1234)
        self.assertEqual(record["tools_offered"], ["get_order"])
        self.assertEqual(record["tool_calls"], [{"name": "get_order", "args": {}, "ok": True}])
        self.assertEqual(record["jev"], {"gate": "G3", "decision": "answer"})

    def test_accepts_the_times_json_name_of_the_store(self):
        stored = row(timings_json=None, times_json=TIMINGS)
        record = poph_reader.turn_record(stored, "faq-001", 1, 1, "Text.")
        self.assertEqual(record["wall_ms"], 1234)


class ToolMappingTest(unittest.TestCase):
    def test_marks_a_call_successful_only_when_the_harness_executed_it(self):
        _, calls = poph_reader.tool_parts(TOOLS)
        self.assertEqual([call["ok"] for call in calls], [True, False])
        self.assertEqual([call["name"] for call in calls], ["get_order", "schedule_slot"])

    def test_parses_the_recorded_arguments(self):
        _, calls = poph_reader.tool_parts(TOOLS)
        self.assertEqual(calls[0]["args"], {"order": "4821"})

    def test_keeps_a_truncated_argument_summary_as_is(self):
        _, calls = poph_reader.tool_parts(TOOLS)
        self.assertEqual(calls[1]["args"], {"summary": '{"day": "Satur…[truncated]'})

    def test_reads_an_empty_record_as_no_tool(self):
        for value in ("{}", "", None, "[]", "not json"):
            with self.subTest(value=value):
                self.assertEqual(poph_reader.tool_parts(value), ([], []))


class JevMappingTest(unittest.TestCase):
    def test_takes_the_first_decided_gate(self):
        self.assertEqual(poph_reader.jev_part(JEV), {"gate": "G3", "decision": "answer"})

    def test_reads_an_empty_record_as_no_decision(self):
        for value in ("{}", "", None, '{"decisoes": []}', '{"decisoes": [{"gate": "G3"}]}', "not json"):
            with self.subTest(value=value):
                self.assertIsNone(poph_reader.jev_part(value))


class TimestampTest(unittest.TestCase):
    def test_renders_whole_seconds(self):
        self.assertEqual(poph_reader.timestamp(FINISHED), "2026-12-05T20:00:10Z")

    def test_renders_milliseconds_when_the_turn_has_them(self):
        self.assertEqual(poph_reader.timestamp(FINISHED + 123), "2026-12-05T20:00:10.123Z")

    def test_falls_back_to_the_start_of_the_turn(self):
        record = poph_reader.turn_record(row(finished_at=None), "faq-001", 1, 1, "Text.")
        self.assertEqual(record["ts"], "2026-12-05T20:00:08.766Z")

    def test_refuses_a_row_without_a_timestamp(self):
        with self.assertRaises(ValueError):
            poph_reader.turn_record(row(started_at=None, finished_at=None), "faq-001", 1, 1, "Text.")


if __name__ == "__main__":
    unittest.main()
