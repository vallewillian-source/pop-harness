"""Minimal OpenAI-compatible endpoint used only to validate a Dify model credential.

The benchmark gateway requires an ``x-opencode-session`` header that Dify's model
credential schema cannot carry, so the credential is first validated against this
local stub and the stored configuration is then pointed at the benchmark endpoint.
The stub is never used for a measured turn.
"""

import json
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

MODEL = "bench-dify-credential-check"


class Handler(BaseHTTPRequestHandler):
    def _send(self, body, status=200):
        data = json.dumps(body).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path.rstrip("/") in ("/health", "/v1/health"):
            self._send({"status": "ok"})
            return
        if self.path.rstrip("/").endswith("/models"):
            self._send({"object": "list", "data": [{"id": MODEL, "object": "model"}]})
            return
        self._send({"error": {"message": "not found"}}, 404)

    def do_POST(self):
        length = int(self.headers.get("Content-Length") or 0)
        if length:
            self.rfile.read(length)
        if not self.path.rstrip("/").endswith(("/chat/completions", "/completions")):
            self._send({"error": {"message": "not found"}}, 404)
            return
        self._send(
            {
                "id": "bench-dify-stub",
                "object": "chat.completion",
                "created": 0,
                "model": MODEL,
                "choices": [
                    {
                        "index": 0,
                        "message": {"role": "assistant", "content": "pong"},
                        "finish_reason": "stop",
                    }
                ],
                "usage": {"prompt_tokens": 1, "completion_tokens": 1, "total_tokens": 2},
            }
        )

    def log_message(self, format, *args):
        return


def main():
    server = ThreadingHTTPServer(("0.0.0.0", 8080), Handler)
    server.serve_forever()


if __name__ == "__main__":
    main()
