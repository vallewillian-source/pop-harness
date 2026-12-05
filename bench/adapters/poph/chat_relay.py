"""Small forwarding relay that adds the OpenCode session header.

The benchmark provider answers HTTP 400 when a request has no
``x-opencode-session`` header, and the POP Harness OpenAI client has no option
to send an extra header. ``run_case.py`` points the harness at this relay
through ``POPH_LLM_URL_BASE`` for the life of the run. The relay forwards the
request to the fixed benchmark endpoint and adds the header, so the checked-in
configuration still names that endpoint, the model and the temperature.

Only the request path after ``/v1`` is forwarded. The relay keeps the
``Authorization`` header the harness sends, forces the identity encoding and
streams the response back without buffering, which the SSE answer needs.
"""

import http.client
import json
import ssl
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlsplit

DEFAULT_HOST = "127.0.0.1"
DEFAULT_PORT = 18791
UPSTREAM_HOST = "opencode.ai"
UPSTREAM_PORT = 443
UPSTREAM_BASE = "/inference/go/openai/v1"
UPSTREAM_SECURE = True
USER_AGENT = "poph-harness-bench/1.0"
SESSION_HEADER = "x-opencode-session"


class RelayHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "BenchRelay/1.0"

    def do_GET(self):
        if urlsplit(self.path).path == "/health":
            self.send_json(200, {"status": "ok", "service": "bench-relay"})
            return
        self.send_json(404, {"error": "no route"})

    def do_POST(self):
        try:
            body = self.read_body()
            connection = self.upstream_connection()
            connection.request(
                "POST",
                self.target_path(),
                body=body,
                headers=self.forward_headers(),
            )
            response = connection.getresponse()
        except OSError as error:
            self.send_json(502, {"error": f"relay transport error: {error}"})
            return
        try:
            self.send_response(response.status)
            self.send_header(
                "Content-Type", response.getheader("Content-Type", "application/json")
            )
            self.send_header("Connection", "close")
            self.end_headers()
            while True:
                chunk = response.read(1024)
                if not chunk:
                    break
                self.wfile.write(chunk)
                self.wfile.flush()
        finally:
            connection.close()

    def read_body(self):
        length = int(self.headers.get("Content-Length") or 0)
        return self.rfile.read(length) if length > 0 else b""

    def target_path(self):
        path = urlsplit(self.path).path
        if path.startswith("/v1"):
            path = path[3:]
        return self.server.upstream_base + path

    def upstream_connection(self):
        if self.server.upstream_secure:
            context = ssl.create_default_context()
            return http.client.HTTPSConnection(
                self.server.upstream_host,
                self.server.upstream_port,
                timeout=self.server.upstream_timeout,
                context=context,
            )
        return http.client.HTTPConnection(
            self.server.upstream_host,
            self.server.upstream_port,
            timeout=self.server.upstream_timeout,
        )

    def forward_headers(self):
        headers = {
            "Content-Type": self.headers.get("Content-Type", "application/json"),
            "Accept": "text/event-stream",
            "Accept-Encoding": "identity",
            "User-Agent": USER_AGENT,
            SESSION_HEADER: self.server.session_id,
        }
        authorization = self.headers.get("Authorization")
        if authorization:
            headers["Authorization"] = authorization
        return headers

    def send_json(self, status, payload):
        body = json.dumps(payload).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, format, *arguments):
        return


class RelayServer(ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = True

    upstream_host = UPSTREAM_HOST
    upstream_port = UPSTREAM_PORT
    upstream_base = UPSTREAM_BASE
    upstream_secure = UPSTREAM_SECURE
    upstream_timeout = 240
    session_id = "bench-06"


def create_server(
    host=DEFAULT_HOST,
    port=DEFAULT_PORT,
    session_id="bench-06",
    upstream_host=UPSTREAM_HOST,
    upstream_port=UPSTREAM_PORT,
    upstream_base=UPSTREAM_BASE,
    upstream_secure=UPSTREAM_SECURE,
):
    server = RelayServer((host, port), RelayHandler)
    server.session_id = session_id
    server.upstream_host = upstream_host
    server.upstream_port = upstream_port
    server.upstream_base = upstream_base
    server.upstream_secure = upstream_secure
    return server


def start(port=DEFAULT_PORT, session_id="bench-06", **upstream):
    server = create_server(port=port, session_id=session_id, **upstream)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    return server, thread


def stop(server):
    server.shutdown()
    server.server_close()
