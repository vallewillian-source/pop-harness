import sys
import unittest
from datetime import datetime, timezone
from pathlib import Path

ADAPTER_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(ADAPTER_DIR))

import run_case


def epoch(text):
    return datetime.fromisoformat(text.replace("Z", "+00:00")).replace(tzinfo=timezone.utc).timestamp()


class CallLogTest(unittest.TestCase):
    def setUp(self):
        self.records = [
            {
                "ts": "2026-12-05T22:00:10.250Z",
                "tool": "search_knowledge",
                "arguments": {"query": "exchange window"},
                "idempotency_key": None,
            },
            {
                "ts": "2026-12-05T22:00:30.000Z",
                "tool": "get_order",
                "arguments": {"order_id": "4821"},
                "idempotency_key": "abc",
            },
            {
                "ts": "2026-12-05T21:00:00.000Z",
                "tool": "book_slot",
                "arguments": {"slot_id": "2026-12-07T09:00", "customer_id": "c1"},
                "idempotency_key": None,
            },
            {
                "ts": "not a timestamp",
                "tool": "list_slots",
                "arguments": {"date": "2026-12-07"},
                "idempotency_key": None,
            },
        ]

    def test_only_calls_inside_the_turn_window_are_kept(self):
        calls = run_case.calls_in_window(
            self.records,
            epoch("2026-12-05T22:00:00Z"),
            epoch("2026-12-05T22:01:00Z"),
        )
        self.assertEqual([call["name"] for call in calls], ["search_knowledge", "get_order"])

    def test_the_shared_log_maps_to_the_bench_02_shape(self):
        calls = run_case.calls_in_window(
            self.records,
            epoch("2026-12-05T22:00:00Z"),
            epoch("2026-12-05T22:01:00Z"),
        )
        self.assertEqual(
            calls[0],
            {"name": "search_knowledge", "args": {"query": "exchange window"}, "ok": True},
        )
        self.assertTrue(all(call["ok"] is True for call in calls))

    def test_a_call_before_the_floor_belongs_to_the_previous_turn(self):
        records = [
            {
                "ts": "2026-12-05T22:00:05.000Z",
                "tool": "start_exchange",
                "arguments": {"order_id": "4821"},
                "idempotency_key": None,
            },
            {
                "ts": "2026-12-05T22:00:20.000Z",
                "tool": "get_order",
                "arguments": {"order_id": "4821"},
                "idempotency_key": None,
            },
        ]
        calls = run_case.calls_in_window(
            records,
            epoch("2026-12-05T22:00:05.500Z"),
            epoch("2026-12-05T22:00:40Z"),
            floor=epoch("2026-12-05T22:00:05.200Z"),
        )
        self.assertEqual([call["name"] for call in calls], ["get_order"])

    def test_a_malformed_record_is_ignored(self):
        calls = run_case.calls_in_window(
            self.records,
            epoch("2026-12-05T20:00:00Z"),
            epoch("2026-12-05T23:00:00Z"),
        )
        self.assertNotIn("list_slots", [call["name"] for call in calls])


if __name__ == "__main__":
    unittest.main()
