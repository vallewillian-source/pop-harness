import json
import os
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer


def last_user_text(body):
    for message in reversed(body.get("messages", [])):
        if message.get("role") == "user":
            content = message.get("content")
            if isinstance(content, str):
                return content
            if isinstance(content, list):
                return " ".join(
                    part.get("text", "")
                    for part in content
                    if isinstance(part, dict) and part.get("type") == "text"
                )
    return ""


def actions_for(text):
    lowered = text.lower()
    if "unlink the store policies" in lowered:
        return [{"type": "click", "id": "knowledge.unlink_group"}]
    if "send the drafted reply" in lowered:
        return [{"type": "click", "id": "inbox.send"}]
    if "draft a reply" in lowered:
        return [{"type": "fill", "id": "inbox.composer", "value": "We will check the order and return today."}]
    if "change the tone" in lowered:
        return [
            {"type": "select", "id": "agents.tone", "value": "casual"},
            {"type": "click", "id": "agents.save"},
        ]
    if "change what the assistant does" in lowered:
        return [
            {"type": "fill", "id": "agents.greeting", "value": "Welcome customers and schedule visits."},
            {"type": "click", "id": "agents.save"},
        ]
    return None


def sse(response):
    payload = json.dumps(response, ensure_ascii=False).encode("utf-8")
    return b"data: " + payload + b"\n\n"


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, format, *args):
        sys.stderr.write("stub model: " + (format % args) + "\n")

    def do_POST(self):
        length = int(self.headers.get("content-length", "0"))
        body = json.loads(self.rfile.read(length) or b"{}")
        text = last_user_text(body)
        last_role = (body.get("messages") or [{}])[-1].get("role")
        actions = actions_for(text) if last_role != "tool" else None
        prompt_tokens = max(1, len(text) // 4)
        output_tokens = 12
        chunks = []
        if actions is None:
            answer = "stub model: " + text
            for start in range(0, len(answer), 40):
                chunks.append({"choices": [{"delta": {"content": answer[start:start + 40]}, "finish_reason": None}]})
            chunks.append({"choices": [{"delta": {}, "finish_reason": "stop"}],
                           "usage": {"prompt_tokens": prompt_tokens, "completion_tokens": output_tokens}})
        else:
            chunks.append({"choices": [{"delta": {"tool_calls": [{
                "index": 0,
                "id": "call_stub_1",
                "type": "function",
                "function": {"name": "ui_act", "arguments": json.dumps({"actions": actions})},
            }]}, "finish_reason": None}]})
            chunks.append({"choices": [{"delta": {}, "finish_reason": "tool_calls"}],
                           "usage": {"prompt_tokens": prompt_tokens, "completion_tokens": output_tokens}})
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("cache-control", "no-cache")
        self.send_header("connection", "close")
        self.end_headers()
        for chunk in chunks:
            self.wfile.write(sse(chunk))
        self.wfile.write(b"data: [DONE]\n\n")
        self.wfile.flush()
        self.close_connection = True


def main():
    port = int(os.environ.get("STUB_PORT", "18999"))
    server = ThreadingHTTPServer(("127.0.0.1", port), Handler)
    server.serve_forever()


if __name__ == "__main__":
    main()
