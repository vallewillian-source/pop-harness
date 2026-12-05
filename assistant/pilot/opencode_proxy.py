import os
import sys
import uuid
from http.client import HTTPSConnection
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


UPSTREAM_HOST = "opencode.ai"
UPSTREAM_PATH = "/inference/go/openai/v1/chat/completions"


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, format, *args):
        sys.stderr.write("opencode proxy: " + (format % args) + "\n")

    def do_GET(self):
        if self.path.rstrip("/") == "/healthz":
            self.send_response(200)
            self.send_header("content-type", "text/plain")
            self.send_header("content-length", "2")
            self.end_headers()
            self.wfile.write(b"ok")
            return
        self.send_response(404)
        self.send_header("content-length", "0")
        self.end_headers()

    def do_POST(self):
        length = int(self.headers.get("content-length", "0"))
        body = self.rfile.read(length)
        key = os.environ.get("OPENCODE_GO_API_KEY", "")
        if not key:
            self.send_response(401)
            self.send_header("content-length", "0")
            self.end_headers()
            return
        connection = HTTPSConnection(UPSTREAM_HOST, timeout=300)
        connection.request(
            "POST",
            UPSTREAM_PATH,
            body=body,
            headers={
                "authorization": f"Bearer {key}",
                "content-type": self.headers.get("content-type", "application/json"),
                "accept": self.headers.get("accept", "text/event-stream"),
                "x-opencode-session": f"pb2-pilot-{uuid.uuid4()}",
            },
        )
        upstream = connection.getresponse()
        self.send_response(upstream.status)
        for name, value in upstream.getheaders():
            if name.lower() in {"content-length", "transfer-encoding", "connection"}:
                continue
            self.send_header(name, value)
        self.send_header("connection", "close")
        self.end_headers()
        while True:
            chunk = upstream.read(4096)
            if not chunk:
                break
            self.wfile.write(chunk)
            self.wfile.flush()
        connection.close()
        self.close_connection = True


def main():
    port = int(os.environ.get("PROXY_PORT", "18998"))
    server = ThreadingHTTPServer(("127.0.0.1", port), Handler)
    server.serve_forever()


if __name__ == "__main__":
    main()
