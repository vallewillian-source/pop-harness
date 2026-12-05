"""Run one benchmark case against the pinned Typebot bot and export the records.

The adapter talks to the Typebot preview chat API, which is the same engine the
published viewer uses. The bot declares the six benchmark tools inside its
OpenAI block. Each tool call goes to the mock business API, which runs as the
``bench-mock`` compose service on port 18779 and logs every call to stdout;
this script reads that log after the turn.

The public chat API does not return token usage, so the adapter reads the two
usage variables that the OpenAI block saves from the pinned ChatSession row.
When that read fails (for example, the database container is not reachable) the
counters stay at 0 and the run still produces both files.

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


def ensure_mock_api():
    command = ["docker", "compose", "-f", str(COMPOSE_FILE), "up", "-d", "bench-mock"]
    result = subprocess.run(command, capture_output=True, text=True, check=False)
    if result.returncode != 0:
        raise AdapterError(f"cannot start bench-mock: {result.stderr.strip()[:1000]}")
    deadline = time.monotonic() + 60
    while time.monotonic() < deadline:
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
        if probe.returncode == 0 and "200" in probe.stdout:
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


def calls_in_window(records, start_epoch, end_epoch):
    calls = []
    for record in records:
        try:
            when = datetime.fromisoformat(str(record["ts"]).replace("Z", "+00:00")).timestamp()
        except (KeyError, TypeError, ValueError):
            continue
        if not start_epoch - 1 <= when <= end_epoch + 1:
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


def build_records(case, replies, wall_ms, calls, case_started_at, prompt_tokens=0, completion_tokens=0):
    offered = list(TOOL_NAMES)
    tool_calls = [
        {"name": call["name"], "args": call["args"], "ok": bool(call["ok"])}
        for call in calls
        if call["name"] in TOOL_NAMES
    ]
    ts = timestamp(case_started_at)
    entries = [
        {
            "turn": 1,
            "role": "user",
            "text": case["first_message"],
            "wall_ms": 0,
            "internal_ms": None,
            "input_tokens": 0,
            "output_tokens": 0,
            "reasoning_tokens": 0,
            "cache_read_tokens": 0,
            "tools_offered": offered,
            "tool_calls": [],
            "jev": None,
            "model": MODEL,
            "ts": ts,
        }
    ]
    for index, text in enumerate(replies):
        entries.append(
            {
                "turn": len(entries) + 1,
                "role": "assistant",
                "text": text,
                "wall_ms": wall_ms if index == 0 else 0,
                "internal_ms": None,
                "input_tokens": prompt_tokens if index == 0 else 0,
                "output_tokens": completion_tokens if index == 0 else 0,
                "reasoning_tokens": 0,
                "cache_read_tokens": 0,
                "tools_offered": offered,
                "tool_calls": tool_calls if index == 0 else [],
                "jev": None,
                "model": MODEL,
                "ts": ts,
            }
        )
    session = {
        "case_id": case["id"],
        "harness": HARNESS,
        "run": 1,
        "model": MODEL,
        "turns": entries,
    }
    return collect.session_records(session, source=case["id"])


def run(case_id, out_dir):
    case = load_case(case_id)
    config = load_config()
    base_url = os.environ.get("TYPEBOT_BASE_URL", config.get("base_url", DEFAULT_BASE_URL))
    token = config["api_token"]

    ensure_mock_api()
    started_at = time.time()
    started = time.monotonic()
    response = http_json(
        base_url,
        "POST",
        f"/api/v1/typebots/{config['typebot_id']}/preview/startChat",
        {
            "message": {"type": "text", "text": case["first_message"]},
            "isStreamEnabled": False,
            "textBubbleContentFormat": "markdown",
        },
        token=token,
    )
    wall_ms = round((time.monotonic() - started) * 1000)
    finished_at = time.time()
    session_id = response.get("sessionId")
    if not session_id:
        raise AdapterError(f"startChat returned no session: {response}")
    replies = [
        message_text(message)
        for message in response.get("messages", [])
        if message.get("type") == "text" and message_text(message).strip()
    ]
    if not replies:
        raise AdapterError(f"the bot sent no text message: {response}")
    calls = calls_in_window(read_call_log(), started_at, finished_at)
    prompt_tokens, completion_tokens = read_usage(session_id)
    turns, conversation = build_records(
        case,
        replies,
        wall_ms,
        calls,
        started_at,
        prompt_tokens=prompt_tokens,
        completion_tokens=completion_tokens,
    )

    out = Path(out_dir)
    out.mkdir(parents=True, exist_ok=True)
    collect.write_jsonl(out / "turns.jsonl", turns)
    collect.write_jsonl(out / "conversations.jsonl", [conversation])
    print(
        f"run_case: {case_id} wrote {len(turns)} turn(s) and 1 conversation to {out} "
        f"({len(turns[1]['tool_calls'])} tool call(s), {wall_ms} ms)"
    )
    return turns, conversation


def main(argv=None):
    parser = argparse.ArgumentParser(description="Run one case against the pinned Typebot bot.")
    parser.add_argument("--case", required=True, help="case id from bench/cases/cases.jsonl")
    parser.add_argument("--harness", default=HARNESS, choices=[HARNESS], help="must be typebot")
    parser.add_argument("--out", required=True, help="directory that receives turns.jsonl and conversations.jsonl")
    arguments = parser.parse_args(argv)
    try:
        run(arguments.case, arguments.out)
    except AdapterError as error:
        print(f"run_case: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
