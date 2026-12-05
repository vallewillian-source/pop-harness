import importlib.util
import json
import threading
import unittest
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parents[3]
SERVER = ROOT / "bench" / "mock-api" / "server.py"

SPEC = importlib.util.spec_from_file_location("mock_api_server", SERVER)
MOCK = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MOCK)


class ExtractArgumentsTest(unittest.TestCase):
    def test_reads_the_arguments_at_the_top_level(self):
        payload = {"query": "exchange window"}
        self.assertEqual(MOCK.extract_arguments(payload), payload)

    def test_reads_the_harness_envelope(self):
        payload = {
            "context": {"org_id": "org", "turn_id": "turn"},
            "call_id": "call_1",
            "arguments": {"query": "exchange window"},
        }
        self.assertEqual(
            MOCK.extract_arguments(payload), {"query": "exchange window"}
        )


class EnvelopeHttpTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.server = MOCK.create_server("127.0.0.1", 0)
        cls.thread = threading.Thread(target=cls.server.serve_forever, daemon=True)
        cls.thread.start()
        cls.base = "http://127.0.0.1:%d" % cls.server.server_address[1]

    @classmethod
    def tearDownClass(cls):
        cls.server.shutdown()
        cls.server.server_close()

    def post(self, name, payload):
        body = json.dumps(payload).encode("utf-8")
        request = Request(
            f"{self.base}/tools/{name}",
            data=body,
            method="POST",
            headers={"Content-Type": "application/json"},
        )
        try:
            with urlopen(request, timeout=5) as response:
                return response.status, json.loads(response.read())
        except HTTPError as error:
            with error:
                return error.code, json.loads(error.read())

    def test_calls_a_tool_with_the_direct_format(self):
        status, body = self.post("search_knowledge", {"query": "exchange"})
        self.assertEqual(status, 200)
        self.assertTrue(body["answer"])

    def test_calls_a_tool_with_the_harness_envelope(self):
        status, body = self.post(
            "search_knowledge",
            {
                "context": {"org_id": "org", "turn_id": "turn"},
                "call_id": "call_1",
                "arguments": {"query": "exchange"},
            },
        )
        self.assertEqual(status, 200)
        self.assertTrue(body["answer"])

    def test_rejects_a_non_object_envelope(self):
        status, body = self.post(
            "search_knowledge",
            {"context": {}, "call_id": "call_1", "arguments": ["exchange"]},
        )
        self.assertEqual(status, 400)
        self.assertEqual(body["error"]["code"], "invalid_arguments")


if __name__ == "__main__":
    unittest.main()
