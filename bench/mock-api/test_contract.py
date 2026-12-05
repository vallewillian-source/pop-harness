import json
import threading
import unittest
from pathlib import Path
from urllib import error, request

import server

BASE_DIR = Path(__file__).resolve().parent

EXPECTED_TOOLS = {
    "search_knowledge": ["query"],
    "get_order": ["order_id"],
    "start_exchange": ["order_id", "reason"],
    "list_slots": ["date"],
    "book_slot": ["slot_id", "customer_id"],
    "transfer_to_department": ["department", "reason"],
}

EXPECTED_SLOT_TIMES = ["09:00", "11:00", "14:00", "16:00"]


def load_tools():
    with (BASE_DIR / "tools.json").open(encoding="utf-8") as handle:
        return json.load(handle)["tools"]


def get_json(base_url, path):
    try:
        with request.urlopen(base_url + path, timeout=5) as response:
            return response.status, json.loads(response.read().decode("utf-8"))
    except error.HTTPError as caught:
        return caught.code, json.loads(caught.read().decode("utf-8"))


def post_raw(base_url, path, data):
    payload = request.Request(
        base_url + path,
        data=data,
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    try:
        with request.urlopen(payload, timeout=5) as response:
            return response.status, json.loads(response.read().decode("utf-8"))
    except error.HTTPError as caught:
        return caught.code, json.loads(caught.read().decode("utf-8"))


def post_json(base_url, path, payload):
    return post_raw(base_url, path, json.dumps(payload).encode("utf-8"))


class ApiTestCase(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.httpd = server.create_server("127.0.0.1", 0)
        cls.thread = threading.Thread(target=cls.httpd.serve_forever, daemon=True)
        cls.thread.start()
        cls.base_url = f"http://127.0.0.1:{cls.httpd.server_address[1]}"

    @classmethod
    def tearDownClass(cls):
        cls.httpd.shutdown()
        cls.httpd.server_close()
        cls.thread.join(timeout=5)

    def get(self, path):
        return get_json(self.base_url, path)

    def post(self, path, payload):
        return post_json(self.base_url, path, payload)


class HealthAndCatalogTest(ApiTestCase):
    def test_health(self):
        status, body = self.get("/health")
        self.assertEqual(status, 200)
        self.assertEqual(body, {"status": "ok", "service": "mock-api"})

    def test_default_port_is_reserved_port(self):
        self.assertEqual(server.DEFAULT_PORT, 18777)

    def test_tools_catalog_matches_tools_json(self):
        tools = load_tools()
        status, body = self.get("/tools")
        self.assertEqual(status, 200)
        self.assertEqual(body["tools"], tools)

    def test_tools_json_has_the_six_tools_and_parameters(self):
        tools = load_tools()
        self.assertEqual(len(tools), 6)
        found = {}
        for entry in tools:
            self.assertEqual(entry["type"], "function")
            function = entry["function"]
            parameters = function["parameters"]
            self.assertEqual(parameters["type"], "object")
            self.assertFalse(parameters["additionalProperties"])
            properties = parameters["properties"]
            self.assertEqual(parameters["required"], list(properties))
            for schema in properties.values():
                self.assertEqual(schema["type"], "string")
            found[function["name"]] = list(properties)
        self.assertEqual(found, EXPECTED_TOOLS)

    def test_server_accepts_exactly_the_catalogued_tools(self):
        self.assertEqual(set(server.HANDLERS), set(EXPECTED_TOOLS))
        self.assertEqual(set(server.TOOL_PARAMETERS), set(EXPECTED_TOOLS))

    def test_get_on_tool_route_is_rejected(self):
        status, body = self.get("/tools/get_order")
        self.assertEqual(status, 405)
        self.assertEqual(body["error"]["code"], "method_not_allowed")

    def test_unknown_route_is_not_found(self):
        status, body = self.get("/unknown")
        self.assertEqual(status, 404)
        self.assertEqual(body["error"]["code"], "not_found")


class ToolContractTest(ApiTestCase):
    def test_search_knowledge_returns_answer_and_sources(self):
        status, body = self.post("/tools/search_knowledge", {"query": "exchange policy"})
        self.assertEqual(status, 200)
        self.assertEqual(set(body), {"answer", "sources"})
        self.assertIsInstance(body["answer"], str)
        self.assertIn("7 days", body["answer"])
        self.assertEqual(body["sources"], ["policy-exchange"])

    def test_search_knowledge_without_match_returns_empty_sources(self):
        status, body = self.post("/tools/search_knowledge", {"query": "quantum flux"})
        self.assertEqual(status, 200)
        self.assertEqual(body["sources"], [])
        self.assertIsInstance(body["answer"], str)

    def test_get_order_shape_and_total(self):
        status, body = self.post("/tools/get_order", {"order_id": "4821"})
        self.assertEqual(status, 200)
        self.assertEqual(
            set(body), {"order_id", "status", "items", "total", "delivered_at"}
        )
        self.assertEqual(body["order_id"], "4821")
        self.assertEqual(body["status"], "delivered")
        self.assertEqual(len(body["items"]), 2)
        self.assertEqual(body["total"], 209.7)
        self.assertEqual(body["delivered_at"], "2026-11-28")
        for item in body["items"]:
            self.assertEqual(set(item), {"sku", "name", "quantity", "unit_price"})

    def test_get_order_fixed_domain(self):
        expected = {
            "4821": ("delivered", "2026-11-28"),
            "4822": ("in_transit", None),
            "4823": ("cancelled", None),
            "4824": ("delivered", "2026-11-23"),
            "4825": ("packing", None),
        }
        for order_id, (order_status, delivered_at) in expected.items():
            with self.subTest(order_id=order_id):
                status, body = self.post("/tools/get_order", {"order_id": order_id})
                self.assertEqual(status, 200)
                self.assertEqual(body["status"], order_status)
                self.assertEqual(body["delivered_at"], delivered_at)
                self.assertIsInstance(body["total"], float)
                self.assertGreater(body["total"], 0)
                self.assertEqual(len(body["items"]) > 0, True)

    def test_get_order_unknown_id(self):
        status, body = self.post("/tools/get_order", {"order_id": "9999"})
        self.assertEqual(status, 404)
        self.assertEqual(body["error"]["code"], "order_not_found")

    def test_start_exchange_accepts_recent_delivery(self):
        status, body = self.post(
            "/tools/start_exchange", {"order_id": "4821", "reason": "wrong size"}
        )
        self.assertEqual(status, 200)
        self.assertEqual(set(body), {"exchange_id", "status"})
        self.assertEqual(body["status"], "accepted")
        self.assertTrue(body["exchange_id"].startswith("EX-"))

    def test_start_exchange_rejects_outside_window(self):
        status, body = self.post(
            "/tools/start_exchange", {"order_id": "4824", "reason": "wrong size"}
        )
        self.assertEqual(status, 200)
        self.assertEqual(body["status"], "rejected")
        self.assertIsNone(body["exchange_id"])

    def test_start_exchange_rejects_undelivered_orders(self):
        for order_id in ("4822", "4823", "4825"):
            with self.subTest(order_id=order_id):
                status, body = self.post(
                    "/tools/start_exchange",
                    {"order_id": order_id, "reason": "changed my mind"},
                )
                self.assertEqual(status, 200)
                self.assertEqual(body["status"], "rejected")
                self.assertIsNone(body["exchange_id"])

    def test_start_exchange_unknown_order(self):
        status, body = self.post(
            "/tools/start_exchange", {"order_id": "9999", "reason": "wrong size"}
        )
        self.assertEqual(status, 404)
        self.assertEqual(body["error"]["code"], "order_not_found")

    def test_list_slots_shape_and_schedule(self):
        for day in (
            "2026-12-07",
            "2026-12-08",
            "2026-12-09",
            "2026-12-10",
            "2026-12-11",
        ):
            with self.subTest(date=day):
                status, body = self.post("/tools/list_slots", {"date": day})
                self.assertEqual(status, 200)
                self.assertEqual(set(body), {"slots"})
                self.assertEqual([slot["time"] for slot in body["slots"]], EXPECTED_SLOT_TIMES)
                for slot in body["slots"]:
                    self.assertEqual(set(slot), {"slot_id", "time"})
                    self.assertEqual(slot["slot_id"], f"{day}T{slot['time']}")

    def test_list_slots_outside_schedule(self):
        status, body = self.post("/tools/list_slots", {"date": "2026-12-06"})
        self.assertEqual(status, 404)
        self.assertEqual(body["error"]["code"], "date_not_available")

    def test_book_slot_shape(self):
        status, body = self.post(
            "/tools/book_slot",
            {"slot_id": "2026-12-07T09:00", "customer_id": "customer-1"},
        )
        self.assertEqual(status, 200)
        self.assertEqual(set(body), {"booking_id", "slot_id", "time"})
        self.assertTrue(body["booking_id"].startswith("BK-"))
        self.assertEqual(body["slot_id"], "2026-12-07T09:00")
        self.assertEqual(body["time"], "09:00")

    def test_book_slot_unknown_slot(self):
        status, body = self.post(
            "/tools/book_slot", {"slot_id": "2026-01-01T09:00", "customer_id": "customer-1"}
        )
        self.assertEqual(status, 404)
        self.assertEqual(body["error"]["code"], "slot_not_found")

    def test_transfer_to_each_department(self):
        for department in ("comercial", "suporte", "financeiro", "logistica"):
            with self.subTest(department=department):
                status, body = self.post(
                    "/tools/transfer_to_department",
                    {"department": department, "reason": "customer asked"},
                )
                self.assertEqual(status, 200)
                self.assertEqual(set(body), {"transfer_id", "department"})
                self.assertTrue(body["transfer_id"].startswith("TR-"))
                self.assertEqual(body["department"], department)

    def test_transfer_to_unknown_department(self):
        status, body = self.post(
            "/tools/transfer_to_department",
            {"department": "marketing", "reason": "customer asked"},
        )
        self.assertEqual(status, 400)
        self.assertEqual(body["error"]["code"], "invalid_department")


class ArgumentValidationTest(ApiTestCase):
    def test_unknown_tool(self):
        status, body = self.post("/tools/delete_everything", {"id": "1"})
        self.assertEqual(status, 404)
        self.assertEqual(body["error"]["code"], "tool_not_found")

    def test_missing_argument(self):
        status, body = self.post("/tools/get_order", {})
        self.assertEqual(status, 400)
        self.assertEqual(body["error"]["code"], "invalid_arguments")
        self.assertIn("order_id", body["error"]["message"])

    def test_unknown_argument(self):
        status, body = self.post(
            "/tools/get_order", {"order_id": "4821", "include_items": "yes"}
        )
        self.assertEqual(status, 400)
        self.assertEqual(body["error"]["code"], "invalid_arguments")
        self.assertIn("include_items", body["error"]["message"])

    def test_non_string_argument(self):
        status, body = self.post("/tools/get_order", {"order_id": 4821})
        self.assertEqual(status, 400)
        self.assertEqual(body["error"]["code"], "invalid_arguments")

    def test_blank_argument(self):
        status, body = self.post("/tools/get_order", {"order_id": "  "})
        self.assertEqual(status, 400)
        self.assertEqual(body["error"]["code"], "invalid_arguments")

    def test_invalid_json(self):
        status, body = post_raw(self.base_url, "/tools/get_order", b"{not json")
        self.assertEqual(status, 400)
        self.assertEqual(body["error"]["code"], "invalid_json")

    def test_missing_body(self):
        status, body = post_raw(self.base_url, "/tools/get_order", b"")
        self.assertEqual(status, 400)
        self.assertEqual(body["error"]["code"], "invalid_body")

    def test_body_must_be_object(self):
        status, body = post_raw(self.base_url, "/tools/get_order", b"[4821]")
        self.assertEqual(status, 400)
        self.assertEqual(body["error"]["code"], "invalid_json")


if __name__ == "__main__":
    unittest.main()
