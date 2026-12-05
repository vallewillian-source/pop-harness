import unittest

import schema


def turn(**overrides):
    record = {
        "case_id": "faq-001",
        "harness": "pop-harness",
        "run": 1,
        "turn": 3,
        "role": "assistant",
        "text": "The order left the warehouse this morning.",
        "wall_ms": 1234,
        "internal_ms": 12,
        "input_tokens": 318,
        "output_tokens": 59,
        "reasoning_tokens": 18,
        "cache_read_tokens": 0,
        "tools_offered": ["get_order"],
        "tool_calls": [{"name": "get_order", "args": {"order": "4821"}, "ok": True}],
        "jev": {"gate": "G3", "decision": "answer"},
        "model": "deepseek-v4.1-flash",
        "ts": "2026-12-05T20:00:00Z",
    }
    record.update(overrides)
    return record


def conversation(**overrides):
    record = {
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
        "judge": {"resolved": True, "correct": True, "reason": "the reply answers the question"},
    }
    record.update(overrides)
    return record


class TurnTest(unittest.TestCase):
    def test_accepts_a_complete_record(self):
        record = turn()
        self.assertEqual(schema.validate_turn(record), record)

    def test_accepts_a_record_without_a_timing_or_a_gate(self):
        record = turn(internal_ms=None, jev=None)
        self.assertEqual(schema.validate_turn(record), record)

    def test_accepts_a_user_turn_and_millisecond_precision(self):
        record = turn(role="user", ts="2026-12-05T20:00:00.123Z")
        self.assertEqual(schema.validate_turn(record)["role"], "user")

    def test_rejects_each_missing_required_field(self):
        for name in schema.TURN_FIELDS:
            with self.subTest(field=name):
                record = turn()
                del record[name]
                with self.assertRaises(schema.SchemaError):
                    schema.validate_turn(record)

    def test_rejects_an_unknown_field(self):
        with self.assertRaises(schema.SchemaError):
            schema.validate_turn(turn(wall_time=1234))

    def test_rejects_a_wrong_type_per_field(self):
        cases = (
            ("case_id", ""),
            ("case_id", 7),
            ("harness", "openai"),
            ("harness", None),
            ("run", "1"),
            ("run", 0),
            ("run", True),
            ("turn", 0),
            ("turn", 1.5),
            ("role", "system"),
            ("text", None),
            ("wall_ms", -1),
            ("wall_ms", 12.5),
            ("internal_ms", "12"),
            ("input_tokens", 318.0),
            ("output_tokens", None),
            ("reasoning_tokens", -18),
            ("cache_read_tokens", "0"),
            ("tools_offered", "get_order"),
            ("tools_offered", ["get_order", 3]),
            ("tools_offered", [""]),
            ("tool_calls", {}),
            ("tool_calls", [{"name": "get_order", "args": {}, "ok": True, "round": 0}]),
            ("tool_calls", [{"name": "get_order", "ok": True}]),
            ("tool_calls", [{"name": "get_order", "args": [], "ok": True}]),
            ("tool_calls", [{"name": "", "args": {}, "ok": True}]),
            ("tool_calls", [{"name": "get_order", "args": {}, "ok": "yes"}]),
            ("jev", {"gate": "G3"}),
            ("jev", {"gate": "G3", "decision": "answer", "score": 1}),
            ("jev", {"gate": "", "decision": "answer"}),
            ("model", ""),
            ("ts", "2026-12-05"),
            ("ts", "2026-12-05T20:00:00"),
            ("ts", "2026-13-05T20:00:00Z"),
            ("ts", 1796510400000),
        )
        for name, value in cases:
            with self.subTest(field=name, value=value):
                with self.assertRaises(schema.SchemaError):
                    schema.validate_turn(turn(**{name: value}))

    def test_rejects_something_that_is_not_an_object(self):
        for value in ([], "turn", None, 3):
            with self.subTest(value=value):
                with self.assertRaises(schema.SchemaError):
                    schema.validate_turn(value)


class ConversationTest(unittest.TestCase):
    def test_accepts_a_complete_record(self):
        record = conversation()
        self.assertEqual(schema.validate_conversation(record), record)

    def test_accepts_a_record_that_the_judge_did_not_reach(self):
        record = conversation(judge=None)
        self.assertEqual(schema.validate_conversation(record)["judge"], None)

    def test_rejects_each_missing_required_field(self):
        for name in schema.CONVERSATION_FIELDS:
            with self.subTest(field=name):
                record = conversation()
                del record[name]
                with self.assertRaises(schema.SchemaError):
                    schema.validate_conversation(record)

    def test_rejects_a_wrong_type_per_field(self):
        cases = (
            ("case_id", ""),
            ("harness", "pop_bot"),
            ("run", 0),
            ("turns", 0),
            ("reask_count", -1),
            ("words_per_response", 38.5),
            ("total_wall_ms", None),
            ("total_input_tokens", "2100"),
            ("total_output_tokens", True),
            ("total_cache_read_tokens", -1),
            ("judge", {"resolved": True, "correct": True}),
            ("judge", {"resolved": "yes", "correct": True, "reason": "ok"}),
            ("judge", {"resolved": True, "correct": True, "reason": ""}),
            ("judge", {"resolved": True, "correct": True, "reason": "ok", "score": 1}),
            ("judge", "resolved"),
        )
        for name, value in cases:
            with self.subTest(field=name, value=value):
                with self.assertRaises(schema.SchemaError):
                    schema.validate_conversation(conversation(**{name: value}))

    def test_rejects_an_unknown_field(self):
        with self.assertRaises(schema.SchemaError):
            schema.validate_conversation(conversation(judge_score=1.0))


if __name__ == "__main__":
    unittest.main()
