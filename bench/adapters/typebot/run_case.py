"""Run one benchmark case against the pinned Typebot bot and export the records.

The adapter talks to the Typebot preview chat API, which is the same engine the
published viewer uses. ``open_conversation`` opens a chat, ``send_message``
carries one client message at a time so the simulated customer can answer
between turns, and ``close_conversation`` writes the export. The command line
``--messages`` is the short form that sends a prepared list through the same
session.

Every client message is a ``startChat`` call, and each call after the first
sends the ``sessionId`` the previous call returned, so the bot keeps the same
chat. The bot declares the six benchmark tools inside its OpenAI block. Each
tool call goes to the mock business API, which runs as the ``bench-mock``
compose service on port 18779 and appends every call to the shared
``--call-log`` file at ``.state/mock/call-log.jsonl``; this script reads that
file for the turn window after the turn.

The wall clock is measured per turn, around that turn's ``startChat`` call. The
conversation total is the sum of those per-turn clocks.

The public chat API does not return token usage, so the adapter reads the two
usage variables that the OpenAI block saves from the pinned ChatSession row
after each turn. When that read fails (for example, the database container is
not reachable) the counters stay at 0 and the run still produces both files.

Typebot's OpenAI block has no seed option. ``SEED_SUPPORTED`` is False and no
``seed`` field is sent to the model endpoint; the README records this for the
methodology.
"""

import argparse
import json
import os
import re
import subprocess
import sys
import time
import urllib.error
import urllib.request
from datetime import datetime, timezone
from pathlib import Path

ADAPTER_DIR = Path(__file__).resolve().parent
REPO_DIR = ADAPTER_DIR.parents[2]
MEASURE_DIR = REPO_DIR / "bench" / "measure"
CASES_PATH = REPO_DIR / "bench" / "cases" / "cases.jsonl"

sys.path.insert(0, str(MEASURE_DIR))

import collect

HARNESS = "typebot"
SEED_SUPPORTED = False
DEFAULT_BASE_URL = "http://localhost:18810"
MODEL = "deepseek-v4.1-flash"
TOOL_NAMES = (
    "search_knowledge",
    "get_order",
    "start_exchange",
    "list_slots",
    "book_slot",
    "transfer_to_department",
)
COMPOSE_FILE = ADAPTER_DIR / "docker-compose.yml"
CALL_LOG = ADAPTER_DIR / ".state" / "mock" / "call-log.jsonl"
SESSION_ID = re.compile(r"^[A-Za-z0-9_-]+$")


class AdapterError(Exception):
    """The case cannot run against the pinned Typebot stack."""


def load_config():
    path = ADAPTER_DIR / ".state" / "config.json"
    if not path.exists():
        raise AdapterError(f"missing {path}; run setup.sh first")
    with path.open(encoding="utf-8") as handle:
        config = json.load(handle)
    token_path = ADAPTER_DIR / ".state" / "api-token"
    if not token_path.exists():
        raise AdapterError(f"missing {token_path}; run setup.sh first")
    config["api_token"] = token_path.read_text(encoding="utf-8").strip()
    return config


def http_json(base_url, method, path, body=None, token=None, timeout=300):
    data = None if body is None else json.dumps(body).encode("utf-8")
    headers = {"Accept": "application/json"}
    if data is not None:
        headers["Content-Type"] = "application/json"
    if token:
        headers["Authorization"] = f"Bearer {token}"
    request = urllib.request.Request(base_url + path, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            raw = response.read()
    except urllib.error.HTTPError as error:
        detail = error.read().decode("utf-8", "replace")
        raise AdapterError(f"{method} {path} failed with {error.code}: {detail[:2000]}")
    if not raw:
        return None
    return json.loads(raw)


def load_case(case_id):
    with CASES_PATH.open(encoding="utf-8") as handle:
        for line in handle:
            case = json.loads(line)
            if case["id"] == case_id:
                return case
    raise AdapterError(f"case {case_id} not found in {CASES_PATH}")


def mock_api_healthy():
    probe = subprocess.run(
        [
            "docker",
            "compose",
            "-f",
            str(COMPOSE_FILE),
            "exec",
            "-T",
            "bench-mock",
            "python",
            "-c",
            "import urllib.request;print(urllib.request.urlopen('http://127.0.0.1:18779/health').status)",
        ],
        capture_output=True,
        text=True,
        check=False,
    )
    return probe.returncode == 0 and "200" in probe.stdout


def ensure_mock_api():
    try:
        if mock_api_healthy():
            return
    except OSError:
        pass
    command = ["docker", "compose", "-f", str(COMPOSE_FILE), "up", "-d", "bench-mock"]
    result = subprocess.run(command, capture_output=True, text=True, check=False)
    if result.returncode != 0:
        raise AdapterError(f"cannot start bench-mock: {result.stderr.strip()[:1000]}")
    deadline = time.monotonic() + 60
    while time.monotonic() < deadline:
        if mock_api_healthy():
            return
        time.sleep(1)
    raise AdapterError("bench-mock did not become healthy")


def read_call_log():
    if not CALL_LOG.exists():
        return []
    records = []
    with CALL_LOG.open(encoding="utf-8") as handle:
        for line in handle:
            line = line.strip()
            if not line:
                continue
            try:
                record = json.loads(line)
            except json.JSONDecodeError:
                continue
            if isinstance(record, dict) and record.get("tool"):
                records.append(record)
    return records


def calls_in_window(records, start_epoch, end_epoch, floor=None):
    lower = start_epoch - 1 if floor is None else max(start_epoch - 1, floor)
    calls = []
    for record in records:
        try:
            when = datetime.fromisoformat(str(record["ts"]).replace("Z", "+00:00")).timestamp()
        except (KeyError, TypeError, ValueError):
            continue
        if not lower <= when <= end_epoch + 1:
            continue
        arguments = record.get("arguments")
        calls.append(
            {
                "name": record["tool"],
                "args": arguments if isinstance(arguments, dict) else {},
                "ok": True,
            }
        )
    return calls


def message_text(message):
    content = message.get("content") or {}
    kind = content.get("type")
    if kind == "markdown":
        return content.get("markdown") or ""
    if kind == "richText":
        return rich_text(content.get("richText"))
    if isinstance(content.get("richText"), (dict, list)):
        return rich_text(content["richText"])
    return content.get("text") or ""


def rich_text(node):
    if isinstance(node, str):
        return node
    if isinstance(node, list):
        return "\n".join(part for part in (rich_text(item) for item in node) if part)
    if isinstance(node, dict):
        if "text" in node and isinstance(node["text"], str):
            return node["text"]
        if "children" in node:
            return rich_text(node["children"])
        return ""
    return ""


def read_usage(session_id):
    """Return (prompt tokens, completion tokens) from the pinned ChatSession row."""
    if not SESSION_ID.match(session_id):
        return 0, 0
    command = [
        "docker",
        "compose",
        "-f",
        str(COMPOSE_FILE),
        "exec",
        "-T",
        "typebot-db",
        "psql",
        "-U",
        "postgres",
        "-d",
        "typebot",
        "-tAc",
        f"SELECT state::text FROM \"ChatSession\" WHERE id = '{session_id}'",
    ]
    try:
        result = subprocess.run(command, capture_output=True, text=True, timeout=30, check=False)
    except (OSError, subprocess.TimeoutExpired):
        return 0, 0
    if result.returncode != 0:
        return 0, 0
    try:
        state = json.loads(result.stdout.strip())
        variables = state["typebotsQueue"][0]["typebot"]["variables"]
    except (ValueError, KeyError, IndexError, TypeError):
        return 0, 0
    values = {variable.get("name"): variable.get("value") for variable in variables}
    return as_int(values.get("Prompt Tokens")), as_int(values.get("Completion Tokens"))


def as_int(value):
    try:
        return max(int(value), 0)
    except (TypeError, ValueError):
        return 0


def timestamp(epoch):
    return datetime.fromtimestamp(epoch, timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def build_records(case, exchanges, run=1):
    offered = list(TOOL_NAMES)
    entries = []
    for exchange in exchanges:
        tool_calls = [
            {"name": call["name"], "args": call["args"], "ok": bool(call["ok"])}
            for call in exchange["calls"]
            if call["name"] in TOOL_NAMES
        ]
        entries.append(
            {
                "turn": len(entries) + 1,
                "role": "assistant",
                "text": exchange["reply"],
                "wall_ms": exchange["wall_ms"],
                "internal_ms": None,
                "input_tokens": exchange["prompt_tokens"],
                "output_tokens": exchange["completion_tokens"],
                "reasoning_tokens": 0,
                "cache_read_tokens": 0,
                "tools_offered": offered,
                "tool_calls": tool_calls,
                "jev": None,
                "model": MODEL,
                "ts": timestamp(exchange["started_at"]),
            }
        )
    identifier = case_identifier(case)
    session = {
        "case_id": identifier,
        "harness": HARNESS,
        "run": run,
        "model": MODEL,
        "turns": entries,
    }
    return collect.session_records(session, source=identifier)


def case_identifier(case):
    if isinstance(case, dict):
        value = case.get("id") or case.get("case_id")
    else:
        value = getattr(case, "case_id", None) or getattr(case, "id", None)
    if not value:
        raise AdapterError("the case has no identifier")
    return str(value)


def load_messages(path):
    try:
        document = json.loads(Path(path).read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as error:
        raise AdapterError(f"cannot read {path}: {error}") from error
    if not isinstance(document, list) or not document:
        raise AdapterError(f"{path} must hold a non-empty list of client messages")
    messages = []
    for index, text in enumerate(document):
        if not isinstance(text, str) or not text.strip():
            raise AdapterError(f"{path}: message {index + 1} must be a non-empty string")
        messages.append(text.strip())
    return messages


class Conversation:
    """An open chat with the pinned bot: one client message per call, closed into the export."""

    def __init__(self, case, out_dir, run, base_url, typebot_id, token):
        self.case = case
        self.out_dir = Path(out_dir)
        self.run = run
        self.base_url = base_url
        self.typebot_id = typebot_id
        self.token = token
        self.session_id = None
        self.previous_finished_at = None
        self.exchanges = []


def open_conversation(case, out_dir, run=1):
    case_identifier(case)
    config = load_config()
    base_url = os.environ.get("TYPEBOT_BASE_URL", config.get("base_url", DEFAULT_BASE_URL))
    ensure_mock_api()
    return Conversation(case, out_dir, run, base_url, config["typebot_id"], config["api_token"])


def send_message(handle, message):
    if not isinstance(message, str) or not message.strip():
        raise AdapterError("the client message must be a non-empty string")
    text = message.strip()
    started_at = time.time()
    started = time.monotonic()
    body = {
        "message": {"type": "text", "text": text},
        "isStreamEnabled": False,
        "textBubbleContentFormat": "markdown",
    }
    if handle.session_id:
        body["sessionId"] = handle.session_id
    response = http_json(
        handle.base_url,
        "POST",
        f"/api/v1/typebots/{handle.typebot_id}/preview/startChat",
        body,
        token=handle.token,
    )
    wall_ms = round((time.monotonic() - started) * 1000)
    finished_at = time.time()
    session_id = response.get("sessionId")
    if not session_id:
        raise AdapterError(f"startChat returned no session: {response}")
    replies = [
        message_text(item)
        for item in response.get("messages", [])
        if item.get("type") == "text" and message_text(item).strip()
    ]
    if not replies:
        raise AdapterError(f"the bot sent no text message: {response}")
    calls = calls_in_window(read_call_log(), started_at, finished_at, floor=handle.previous_finished_at)
    handle.previous_finished_at = finished_at
    handle.session_id = session_id
    prompt_tokens, completion_tokens = read_usage(session_id)
    reply = "\n".join(replies)
    handle.exchanges.append(
        {
            "message": text,
            "reply": reply,
            "wall_ms": wall_ms,
            "calls": calls,
            "prompt_tokens": prompt_tokens,
            "completion_tokens": completion_tokens,
            "started_at": started_at,
        }
    )
    return reply


def close_conversation(handle):
    turns, conversation = build_records(handle.case, handle.exchanges, run=handle.run)
    handle.out_dir.mkdir(parents=True, exist_ok=True)
    collect.write_jsonl(handle.out_dir / "turns.jsonl", turns)
    collect.write_jsonl(handle.out_dir / "conversations.jsonl", [conversation])
    return turns, conversation


def run(case_id, out_dir, messages=None, run=1):
    case = load_case(case_id)
    texts = list(messages) if messages else [case["first_message"]]
    handle = open_conversation(case, out_dir, run=run)
    for text in texts:
        send_message(handle, text)
    turns, conversation = close_conversation(handle)
    print(
        f"run_case: {case_id} wrote {len(turns)} turn(s) and 1 conversation to {handle.out_dir} "
        f"({len(handle.exchanges)} exchange(s), {conversation['total_wall_ms']} ms)"
    )
    return turns, conversation


def main(argv=None):
    parser = argparse.ArgumentParser(description="Run one case against the pinned Typebot bot.")
    parser.add_argument("--case", required=True, help="case id from bench/cases/cases.jsonl")
    parser.add_argument("--harness", default=HARNESS, choices=[HARNESS], help="must be typebot")
    parser.add_argument(
        "--messages",
        help="JSON file with the list of client messages; defaults to the case first message",
    )
    parser.add_argument("--out", required=True, help="directory that receives turns.jsonl and conversations.jsonl")
    parser.add_argument("--run", type=int, default=1, help="run number of the case")
    arguments = parser.parse_args(argv)
    try:
        messages = load_messages(arguments.messages) if arguments.messages else None
        run(arguments.case, arguments.out, messages=messages, run=arguments.run)
    except AdapterError as error:
        print(f"run_case: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
