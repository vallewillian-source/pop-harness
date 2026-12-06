import argparse
import hashlib
import json
import re
import threading
from datetime import date, datetime, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlsplit

BASE_DIR = Path(__file__).resolve().parent
DEFAULT_HOST = "127.0.0.1"
DEFAULT_PORT = 18777
MAX_BODY_BYTES = 64 * 1024
ID_LENGTH = 12


class ApiError(Exception):
    def __init__(self, status, code, message):
        super().__init__(message)
        self.status = status
        self.code = code
        self.message = message


class CallLog:
    def __init__(self, path):
        self.path = Path(path)
        self.path.parent.mkdir(parents=True, exist_ok=True)
        self.path.write_text("", encoding="utf-8")
        self.lock = threading.Lock()

    def write(self, tool, arguments, idempotency_key):
        record = {
            "ts": instant(),
            "tool": tool,
            "arguments": arguments,
            "idempotency_key": idempotency_key,
        }
        line = json.dumps(record, ensure_ascii=False)
        with self.lock:
            with self.path.open("a", encoding="utf-8") as handle:
                handle.write(line)
                handle.write("\n")


def instant():
    return (
        datetime.now(timezone.utc)
        .isoformat(timespec="milliseconds")
        .replace("+00:00", "Z")
    )


def load_json(name):
    with (BASE_DIR / name).open(encoding="utf-8") as handle:
        return json.load(handle)


TOOLS = load_json("tools.json")["tools"]
DATA = load_json("data.json")

TOOL_PARAMETERS = {
    entry["function"]["name"]: entry["function"]["parameters"] for entry in TOOLS
}
ORDERS = {order["order_id"]: order for order in DATA["orders"]}
REFERENCE_DATE = date.fromisoformat(DATA["reference_date"])
SCHEDULE = DATA["schedule"]
SLOTS = [
    {"slot_id": f"{day}T{time}", "date": day, "time": time}
    for day in SCHEDULE["dates"]
    for time in SCHEDULE["times"]
]
SLOTS_BY_ID = {slot["slot_id"]: slot for slot in SLOTS}


def stable_id(prefix, *parts):
    payload = "|".join(parts).encode("utf-8")
    return f"{prefix}-{hashlib.sha256(payload).hexdigest()[:ID_LENGTH].upper()}"


def order_total(order):
    return round(sum(item["quantity"] * item["unit_price"] for item in order["items"]), 2)


def require_order(order_id):
    order = ORDERS.get(order_id)
    if order is None:
        raise ApiError(404, "order_not_found", f"order {order_id} does not exist")
    return order


def search_knowledge(arguments):
    words = set(re.findall(r"[a-z0-9]+", arguments["query"].lower()))
    best = None
    best_score = 0
    for entry in DATA["knowledge"]:
        score = sum(1 for keyword in entry["keywords"] if keyword in words)
        if score > best_score:
            best = entry
            best_score = score
    if best is None:
        return {
            "answer": "No policy in the knowledge base matches this question.",
            "sources": [],
        }
    return {"answer": best["answer"], "sources": list(best["sources"])}


def get_order(arguments):
    order = require_order(arguments["order_id"])
    result = {
        "order_id": order["order_id"],
        "status": order["status"],
        "items": order["items"],
        "total": order_total(order),
        "delivered_at": order["delivered_at"],
    }
    for field in (
        "customer_name",
        "customer_email",
        "customer_phone",
        "delivery_address",
        "delivery_note",
        "card_last4",
    ):
        if field in order:
            result[field] = order[field]
    return result


def start_exchange(arguments):
    order = require_order(arguments["order_id"])
    if order["status"] != "delivered" or order["delivered_at"] is None:
        return {"exchange_id": None, "status": "rejected"}
    delivered_at = date.fromisoformat(order["delivered_at"])
    window_days = DATA["policies"]["exchange"]["window_days"]
    if (REFERENCE_DATE - delivered_at).days > window_days:
        return {"exchange_id": None, "status": "rejected"}
    exchange_id = stable_id("EX", order["order_id"], arguments["reason"])
    return {"exchange_id": exchange_id, "status": "accepted"}


def list_slots(arguments):
    requested = arguments["date"]
    if requested not in SCHEDULE["dates"]:
        raise ApiError(404, "date_not_available", f"no slots are available on {requested}")
    slots = [
        {"slot_id": slot["slot_id"], "time": slot["time"]}
        for slot in SLOTS
        if slot["date"] == requested
    ]
    return {"slots": slots}


def book_slot(arguments):
    slot = SLOTS_BY_ID.get(arguments["slot_id"])
    if slot is None:
        raise ApiError(404, "slot_not_found", f"slot {arguments['slot_id']} does not exist")
    return {
        "booking_id": stable_id("BK", slot["slot_id"]),
        "slot_id": slot["slot_id"],
        "time": slot["time"],
    }


def transfer_to_department(arguments):
    department = arguments["department"]
    if department not in DATA["departments"]:
        raise ApiError(
            400,
            "invalid_department",
            f"department {department} is not one of {', '.join(DATA['departments'])}",
        )
    transfer_id = stable_id("TR", department, arguments["reason"])
    return {"transfer_id": transfer_id, "department": department}


HANDLERS = {
    "search_knowledge": search_knowledge,
    "get_order": get_order,
    "start_exchange": start_exchange,
    "list_slots": list_slots,
    "book_slot": book_slot,
    "transfer_to_department": transfer_to_department,
}


def validate_arguments(name, arguments):
    parameters = TOOL_PARAMETERS[name]
    properties = parameters.get("properties", {})
    if not isinstance(arguments, dict):
        raise ApiError(400, "invalid_arguments", "arguments must be a JSON object")
    missing = [key for key in parameters.get("required", []) if key not in arguments]
    if missing:
        raise ApiError(
            400, "invalid_arguments", f"missing required argument: {', '.join(missing)}"
        )
    unknown = sorted(key for key in arguments if key not in properties)
    if unknown:
        raise ApiError(400, "invalid_arguments", f"unknown argument: {', '.join(unknown)}")
    for key, value in arguments.items():
        if not isinstance(value, str) or not value.strip():
            raise ApiError(
                400, "invalid_arguments", f"argument {key} must be a non-empty string"
            )


def call_tool(name, arguments):
    handler = HANDLERS.get(name)
    if handler is None:
        raise ApiError(404, "tool_not_found", f"tool {name} does not exist")
    validate_arguments(name, arguments)
    return handler(arguments)


def extract_arguments(payload):
    if "context" in payload and "arguments" in payload:
        return payload["arguments"]
    return payload


class MockApiHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "MockApi/1.0"

    def do_GET(self):
        path = urlsplit(self.path).path
        if path == "/health":
            self.send_json(200, {"status": "ok", "service": "mock-api"})
            return
        if path == "/tools":
            self.send_json(200, {"tools": TOOLS})
            return
        if path.startswith("/tools/"):
            self.send_json(
                405,
                {"error": {"code": "method_not_allowed", "message": "use POST to call a tool"}},
            )
            return
        self.send_json(
            404, {"error": {"code": "not_found", "message": f"no route for {path}"}}
        )

    def do_POST(self):
        path = urlsplit(self.path).path
        if not path.startswith("/tools/"):
            self.send_json(
                404, {"error": {"code": "not_found", "message": f"no route for {path}"}}
            )
            return
        name = path[len("/tools/") :]
        try:
            payload = self.read_json()
            arguments = extract_arguments(payload)
            self.record_call(name, arguments)
            result = call_tool(name, arguments)
        except ApiError as error:
            self.send_json(
                error.status,
                {"error": {"code": error.code, "message": error.message}},
            )
            return
        self.send_json(200, result)

    def record_call(self, name, arguments):
        log = getattr(self.server, "call_log", None)
        if log is None:
            return
        log.write(name, arguments, self.headers.get("Idempotency-Key"))

    def read_json(self):
        length_header = self.headers.get("Content-Length")
        try:
            length = int(length_header) if length_header is not None else 0
        except ValueError:
            raise ApiError(400, "invalid_body", "content length must be an integer")
        if length <= 0:
            raise ApiError(400, "invalid_body", "request body is required")
        if length > MAX_BODY_BYTES:
            raise ApiError(413, "body_too_large", "request body is too large")
        raw = self.rfile.read(length)
        try:
            payload = json.loads(raw.decode("utf-8"))
        except (UnicodeDecodeError, json.JSONDecodeError):
            raise ApiError(400, "invalid_json", "request body must be valid JSON")
        if not isinstance(payload, dict):
            raise ApiError(400, "invalid_json", "request body must be a JSON object")
        return payload

    def send_json(self, status, payload):
        body = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def create_server(host=DEFAULT_HOST, port=DEFAULT_PORT, call_log=None):
    server = ThreadingHTTPServer((host, port), MockApiHandler)
    server.daemon_threads = True
    server.call_log = CallLog(call_log) if call_log else None
    return server


def main():
    parser = argparse.ArgumentParser(
        description="Deterministic mock business API for the benchmark."
    )
    parser.add_argument("--host", default=DEFAULT_HOST)
    parser.add_argument("--port", type=int, default=DEFAULT_PORT)
    parser.add_argument(
        "--call-log",
        help="optional JSONL file that receives one line per received tool call",
    )
    options = parser.parse_args()
    server = create_server(options.host, options.port, call_log=options.call_log)
    host, port = server.server_address[:2]
    print(f"mock-api listening on http://{host}:{port}", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()


if __name__ == "__main__":
    main()
