import json
import threading
import unittest

import server
from test_contract import ApiTestCase, post_json

SAMPLE_CALLS = [
    ("search_knowledge", {"query": "exchange policy"}),
    ("search_knowledge", {"query": "warranty"}),
    ("get_order", {"order_id": "4821"}),
    ("get_order", {"order_id": "4824"}),
    ("start_exchange", {"order_id": "4821", "reason": "wrong size"}),
    ("start_exchange", {"order_id": "4824", "reason": "wrong size"}),
    ("list_slots", {"date": "2026-12-09"}),
    ("book_slot", {"slot_id": "2026-12-09T14:00", "customer_id": "customer-1"}),
    (
        "transfer_to_department",
        {"department": "financeiro", "reason": "billing question"},
    ),
]


class RepeatedCallTest(ApiTestCase):
    def test_same_call_returns_the_same_result(self):
        for name, payload in SAMPLE_CALLS:
            with self.subTest(tool=name, payload=payload):
                first = self.post(f"/tools/{name}", payload)
                second = self.post(f"/tools/{name}", payload)
                third = self.post(f"/tools/{name}", payload)
                self.assertEqual(first[0], 200)
                self.assertEqual(first, second)
                self.assertEqual(second, third)

    def test_response_bodies_are_byte_identical(self):
        for name, payload in SAMPLE_CALLS:
            with self.subTest(tool=name, payload=payload):
                first = json.dumps(self.post(f"/tools/{name}", payload), sort_keys=True)
                second = json.dumps(self.post(f"/tools/{name}", payload), sort_keys=True)
                self.assertEqual(first, second)

    def test_order_status_does_not_change_after_exchange(self):
        before = self.post("/tools/get_order", {"order_id": "4821"})
        self.post("/tools/start_exchange", {"order_id": "4821", "reason": "wrong size"})
        after = self.post("/tools/get_order", {"order_id": "4821"})
        self.assertEqual(before, after)

    def test_slot_list_does_not_change_after_booking(self):
        before = self.post("/tools/list_slots", {"date": "2026-12-10"})
        self.post(
            "/tools/book_slot",
            {"slot_id": "2026-12-10T11:00", "customer_id": "customer-1"},
        )
        after = self.post("/tools/list_slots", {"date": "2026-12-10"})
        self.assertEqual(before, after)


class BookingIdempotencyTest(ApiTestCase):
    def test_booking_same_slot_twice_returns_one_booking(self):
        first = self.post(
            "/tools/book_slot",
            {"slot_id": "2026-12-07T09:00", "customer_id": "customer-1"},
        )
        second = self.post(
            "/tools/book_slot",
            {"slot_id": "2026-12-07T09:00", "customer_id": "customer-1"},
        )
        self.assertEqual(first[1], second[1])
        self.assertEqual(
            {first[1]["booking_id"], second[1]["booking_id"]},
            {first[1]["booking_id"]},
        )

    def test_two_customers_on_same_slot_share_one_booking(self):
        first = self.post(
            "/tools/book_slot",
            {"slot_id": "2026-12-08T16:00", "customer_id": "customer-1"},
        )
        second = self.post(
            "/tools/book_slot",
            {"slot_id": "2026-12-08T16:00", "customer_id": "customer-2"},
        )
        self.assertEqual(first[1]["booking_id"], second[1]["booking_id"])
        self.assertEqual(first[1]["time"], second[1]["time"])

    def test_different_slots_get_different_bookings(self):
        first = self.post(
            "/tools/book_slot",
            {"slot_id": "2026-12-09T09:00", "customer_id": "customer-1"},
        )
        second = self.post(
            "/tools/book_slot",
            {"slot_id": "2026-12-09T11:00", "customer_id": "customer-1"},
        )
        self.assertNotEqual(first[1]["booking_id"], second[1]["booking_id"])

    def test_every_slot_books_once(self):
        booking_ids = set()
        for day in (
            "2026-12-07",
            "2026-12-08",
            "2026-12-09",
            "2026-12-10",
            "2026-12-11",
        ):
            status, body = self.post("/tools/list_slots", {"date": day})
            self.assertEqual(status, 200)
            for slot in body["slots"]:
                for _ in range(3):
                    booked = self.post(
                        "/tools/book_slot",
                        {"slot_id": slot["slot_id"], "customer_id": "customer-1"},
                    )
                    self.assertEqual(booked[0], 200)
                    self.assertEqual(booked[1]["slot_id"], slot["slot_id"])
                    booking_ids.add(booked[1]["booking_id"])
        self.assertEqual(len(booking_ids), 20)


class ExchangeAndTransferIdempotencyTest(ApiTestCase):
    def test_same_exchange_request_returns_same_exchange(self):
        payload = {"order_id": "4821", "reason": "wrong size"}
        first = self.post("/tools/start_exchange", payload)
        second = self.post("/tools/start_exchange", payload)
        self.assertEqual(first, second)
        self.assertEqual(first[1]["exchange_id"], second[1]["exchange_id"])

    def test_different_exchange_reasons_get_different_ids(self):
        first = self.post(
            "/tools/start_exchange", {"order_id": "4821", "reason": "wrong size"}
        )
        second = self.post(
            "/tools/start_exchange", {"order_id": "4821", "reason": "damaged"}
        )
        self.assertNotEqual(first[1]["exchange_id"], second[1]["exchange_id"])

    def test_same_transfer_returns_same_transfer(self):
        payload = {"department": "logistica", "reason": "late delivery"}
        first = self.post("/tools/transfer_to_department", payload)
        second = self.post("/tools/transfer_to_department", payload)
        self.assertEqual(first, second)
        self.assertEqual(first[1]["transfer_id"], second[1]["transfer_id"])

    def test_rejected_exchange_is_stable(self):
        payload = {"order_id": "4824", "reason": "wrong size"}
        first = self.post("/tools/start_exchange", payload)
        second = self.post("/tools/start_exchange", payload)
        self.assertEqual(first, second)
        self.assertEqual(first[1], {"exchange_id": None, "status": "rejected"})


class FreshInstanceTest(ApiTestCase):
    def test_new_server_instance_returns_the_same_results(self):
        httpd = server.create_server("127.0.0.1", 0)
        thread = threading.Thread(target=httpd.serve_forever, daemon=True)
        thread.start()
        base_url = f"http://127.0.0.1:{httpd.server_address[1]}"
        try:
            for name, payload in SAMPLE_CALLS:
                with self.subTest(tool=name, payload=payload):
                    self.assertEqual(
                        post_json(self.base_url, f"/tools/{name}", payload),
                        post_json(base_url, f"/tools/{name}", payload),
                    )
        finally:
            httpd.shutdown()
            httpd.server_close()
            thread.join(timeout=5)


if __name__ == "__main__":
    unittest.main()
