import json
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.request import Request, urlopen

import chat_relay

SSE = b'data: {"choices":[{"delta":{"content":"OK"}}]}\n\ndata: [DONE]\n\n'


class UpstreamHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def do_POST(self):
        length = int(self.headers.get("Content-Length") or 0)
        self.server.seen = {
            "path": self.path,
            "headers": dict(self.headers),
            "body": self.rfile.read(length),
        }
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(SSE)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(SSE)
        self.wfile.flush()

    def log_message(self, format, *arguments):
        return


class RelayTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.upstream = ThreadingHTTPServer(("127.0.0.1", 0), UpstreamHandler)
        cls.upstream.daemon_threads = True
        cls.upstream_thread = threading.Thread(
            target=cls.upstream.serve_forever, daemon=True
        )
        cls.upstream_thread.start()
        cls.relay, cls.relay_thread = chat_relay.start(
            port=0,
            session_id="session-1",
            upstream_host="127.0.0.1",
            upstream_port=cls.upstream.server_address[1],
            upstream_base="/base",
            upstream_secure=False,
        )
        cls.base = "http://127.0.0.1:%d" % cls.relay.server_address[1]

    @classmethod
    def tearDownClass(cls):
        chat_relay.stop(cls.relay)
        cls.upstream.shutdown()
        cls.upstream.server_close()

    def post(self):
        body = json.dumps({"model": "deepseek-v4.1-flash"}).encode("utf-8")
        request = Request(
            f"{self.base}/v1/chat/completions",
            data=body,
            method="POST",
            headers={
                "Content-Type": "application/json",
                "Authorization": "Bearer example",
            },
        )
        with urlopen(request, timeout=5) as response:
            return response.status, response.headers.get("Content-Type"), response.read()

    def test_forwards_the_path_and_the_body(self):
        self.post()
        self.assertEqual(self.upstream.seen["path"], "/base/chat/completions")
        self.assertEqual(
            json.loads(self.upstream.seen["body"]), {"model": "deepseek-v4.1-flash"}
        )

    def test_adds_the_session_header_and_keeps_the_authorization(self):
        self.post()
        headers = {name.lower(): value for name, value in self.upstream.seen["headers"].items()}
        self.assertEqual(headers["x-opencode-session"], "session-1")
        self.assertEqual(headers["authorization"], "Bearer example")
        self.assertEqual(headers["accept-encoding"], "identity")

    def test_streams_the_response_back(self):
        status, content_type, body = self.post()
        self.assertEqual(status, 200)
        self.assertEqual(content_type, "text/event-stream")
        self.assertIn(b"[DONE]", body)


if __name__ == "__main__":
    unittest.main()
