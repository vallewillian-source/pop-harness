"""Dify adapter for the benchmark: console setup, chat runs and measurement records.

The module has three jobs. ``configure`` bootstraps a Dify workspace: the admin account,
the ``langgenius/openai_api_compatible`` plugin, the model credential that points at the
benchmark endpoint, the six store tools as a custom API tool provider and the application
imported from ``app-dsl.yml``. The session — ``open_conversation``, ``send_message`` and
``close_conversation`` — conducts an interactive conversation against the Service API, one
message after the reply to the previous one, and turns the streamed events into the record
shapes of BENCH-02; ``run_case`` is the batch path over the same session. The record helpers
are shared with the tests.

Only the Python 3 standard library is used. The API key of the model endpoint is read
from ``~/.secrets/opencode-go-bench`` and never printed or written to a tracked file.
"""

import argparse
import base64
import http.cookiejar
import json
import re
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from datetime import datetime, timezone
from pathlib import Path

HARNESS = "dify"
MODEL = "deepseek-v4.1-flash"
MODEL_BASE_URL = "https://opencode.ai/inference/go/openai/v1"
MODEL_PROVIDER_PATH = "langgenius/openai_api_compatible/openai_api_compatible"
PLUGIN_ID = "langgenius/openai_api_compatible"
PLUGIN_VERSION = "0.0.87"
PLUGIN_UNIQUE_IDENTIFIER = (
    "langgenius/openai_api_compatible:0.0.87@"
    "f91aff12eb99ddf7a35c82403f25f086fd65391914c3f5d48ce6f702bc7274ef"
)
TOOL_PROVIDER = "mock-api"
TOOL_PROVIDER_V2 = "mock-api-v2"
MOCK_API_FOR_DIFY = "http://mock-api:18778"
MOCK_API_LOCAL = "http://127.0.0.1:18778"
MODEL_STUB_URL = "http://model_stub:8080/v1"
CREDENTIAL_SESSION = "bench07-dify-credential"
CONSOLE_URL = "http://127.0.0.1:18802/console/api"
SERVICE_URL = "http://127.0.0.1:18802/v1"
DEFAULT_STATE_DIR = Path(__file__).resolve().parent / ".state"
SECRET_FILE = Path.home() / ".secrets" / "opencode-go-bench"
DIRECTORY = Path(__file__).resolve().parent
REPOSITORY = DIRECTORY.parents[2]
TOOLS_FILE = REPOSITORY / "bench" / "mock-api" / "tools.json"
TOOLS_FILE_V2 = DIRECTORY / "tools-v2.json"
CASES_FILE = REPOSITORY / "bench" / "cases" / "cases.jsonl"
MEASURE_DIR = REPOSITORY / "bench" / "measure"
TIMESTAMP = re.compile(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d{1,6})?Z$")


class DifyError(Exception):
    """A request to Dify or to the mock API did not succeed."""


class CaseError(Exception):
    """A benchmark case or its message stream cannot be turned into a record."""


def load_measure():
    """Load the BENCH-02 schema and collector from ``bench/measure``."""
    if not (MEASURE_DIR / "schema.py").is_file():
        raise CaseError(f"measurement schema not found at {MEASURE_DIR}")
    if str(MEASURE_DIR) not in sys.path:
        sys.path.insert(0, str(MEASURE_DIR))
    import collect
    import schema

    return schema, collect


def load_tools(path=None):
    """Return the six tool definitions of the benchmark contract."""
    source = Path(path) if path else TOOLS_FILE
    try:
        document = json.loads(source.read_text(encoding="utf-8"))
    except OSError as error:
        raise CaseError(f"{source}: {error}") from error
    tools = document.get("tools")
    if not isinstance(tools, list) or not tools:
        raise CaseError(f"{source}: expected a non-empty tools list")
    return tools


def tool_names(tools):
    """Return the tool names in contract order."""
    return [tool["function"]["name"] for tool in tools]


def build_openapi(tools, server_url):
    """Build the OpenAPI 3 document Dify imports as one custom API tool provider.

    Property names, types, descriptions, required lists and enumerations are copied
    from ``bench/mock-api/tools.json``, the single source of truth for the contract.
    """
    paths = {}
    for tool in tools:
        function = tool["function"]
        parameters = function["parameters"]
        properties = {}
        for name, property_schema in parameters.get("properties", {}).items():
            entry = {
                "type": property_schema.get("type", "string"),
                "description": property_schema.get("description", ""),
            }
            if "enum" in property_schema:
                entry["enum"] = property_schema["enum"]
            properties[name] = entry
        body = {
            "type": "object",
            "properties": properties,
            "required": parameters.get("required", []),
        }
        if parameters.get("additionalProperties") is False:
            body["additionalProperties"] = False
        paths[f"/tools/{function['name']}"] = {
            "post": {
                "operationId": function["name"],
                "summary": function["description"],
                "description": function["description"],
                "requestBody": {
                    "required": True,
                    "content": {"application/json": {"schema": body}},
                },
                "responses": {"200": {"description": "The tool result."}},
            }
        }
    return {
        "openapi": "3.0.0",
        "info": {
            "title": "Benchmark store tools",
            "version": "1.0.0",
            "description": "The six store tools of the benchmark contract.",
        },
        "servers": [{"url": server_url}],
        "paths": paths,
    }


def split_sse(lines):
    """Turn an event stream into the list of JSON events Dify sent."""
    events = []
    for line in lines:
        if isinstance(line, bytes):
            line = line.decode("utf-8", "replace")
        line = line.strip()
        if not line.startswith("data:"):
            continue
        payload = line[5:].strip()
        if not payload or payload == "[DONE]":
            continue
        try:
            event = json.loads(payload)
        except json.JSONDecodeError:
            continue
        if isinstance(event, dict):
            events.append(event)
    return events


def merge_thoughts(events):
    """Return the agent thoughts of a turn, one entry per position, tools resolved."""
    positions = {}
    for event in events:
        if event.get("event") != "agent_thought":
            continue
        position = event.get("position")
        if position is None:
            position = len(positions)
        thought = positions.setdefault(position, {})
        for field in ("thought", "observation", "tool", "tool_input"):
            value = event.get(field)
            if value:
                thought[field] = value
    return [positions[position] for position in sorted(positions)]


def _json_object(value):
    if isinstance(value, dict):
        return value
    if isinstance(value, str) and value.strip():
        try:
            parsed = json.loads(value)
        except json.JSONDecodeError:
            return {}
        return parsed if isinstance(parsed, dict) else {}
    return {}


def tool_calls(events):
    """Return the tool calls of a turn as ``name``, ``args`` and ``ok`` records."""
    return tool_calls_from_thoughts(merge_thoughts(events))


def tool_calls_from_thoughts(thoughts):
    """Return the tool calls of resolved agent thoughts, in thought order."""
    calls = []
    for thought in thoughts:
        names = [name for name in str(thought.get("tool", "")).split(";") if name]
        inputs = _json_object(thought.get("tool_input"))
        observations = _json_object(thought.get("observation"))
        for name in names:
            args = inputs.get(name)
            if args is None and len(names) == 1:
                args = inputs
            if not isinstance(args, dict):
                args = {}
            observation = observations.get(name)
            if observation is None and len(names) == 1 and observations and name not in observations:
                observation = observations
            calls.append({"name": name, "args": args, "ok": _tool_ok(observation)})
    return calls


def _tool_ok(observation):
    if observation is None:
        return False
    if isinstance(observation, dict):
        return "error" not in observation
    text = str(observation).strip()
    if not text:
        return False
    if text.lower().startswith("tool invoke error"):
        return False
    try:
        parsed = json.loads(text)
    except json.JSONDecodeError:
        return True
    return not (isinstance(parsed, dict) and "error" in parsed)


def answer_text(events):
    """Return the assistant text of a turn, honouring a replacement event."""
    parts = []
    for event in events:
        kind = event.get("event")
        if kind in ("message", "agent_message"):
            parts.append(event.get("answer") or "")
        elif kind == "message_replace":
            parts = [event.get("answer") or ""]
    return "".join(parts)


def usage_of(events):
    """Return the token counters of a turn from the closing metadata."""
    usage = {}
    for event in events:
        if event.get("event") != "message_end":
            continue
        metadata = event.get("metadata")
        if isinstance(metadata, dict) and isinstance(metadata.get("usage"), dict):
            usage = metadata["usage"]
    input_tokens = _count(usage.get("prompt_tokens"))
    output_tokens = _count(usage.get("completion_tokens"))
    reasoning = _count(_nested(usage, "completion_tokens_details", "reasoning_tokens"))
    cache_read = _count(_nested(usage, "prompt_tokens_details", "cached_tokens"))
    return input_tokens, output_tokens, reasoning, cache_read


def _nested(mapping, *keys):
    value = mapping
    for key in keys:
        if not isinstance(value, dict):
            return None
        value = value.get(key)
    return value


def _count(value):
    if isinstance(value, bool) or not isinstance(value, int):
        return 0
    return value if value >= 0 else 0


def timestamp(moment=None):
    """Return an ISO-8601 UTC instant with second precision."""
    return (moment or datetime.now(timezone.utc)).strftime("%Y-%m-%dT%H:%M:%SZ")


def turn_entry(events, turn, roles, model, wall_ms, ended_at, offered, stored=None):
    """Build one normalised BENCH-02 turn entry from a Dify turn."""
    input_tokens, output_tokens, reasoning, cache_read = usage_of(events)
    if stored:
        text = stored.get("answer") or ""
        calls = tool_calls_from_thoughts(stored.get("agent_thoughts") or [])
    else:
        text = answer_text(events)
        calls = tool_calls(events)
    return {
        "turn": turn,
        "role": "assistant",
        "text": text,
        "wall_ms": int(wall_ms),
        "internal_ms": None,
        "input_tokens": input_tokens,
        "output_tokens": output_tokens,
        "reasoning_tokens": reasoning,
        "cache_read_tokens": cache_read,
        "tools_offered": list(offered),
        "tool_calls": calls,
        "jev": None,
        "model": model,
        "ts": timestamp(ended_at),
    }


def session_document(case_id, run, model, turns):
    """Wrap turn entries in the session export BENCH-02 reads."""
    return {
        "case_id": case_id,
        "harness": HARNESS,
        "run": int(run),
        "model": model,
        "reask_count": 0,
        "judge": None,
        "turns": turns,
    }


def load_case(case_id, path=None):
    """Return one case of ``cases.jsonl`` by identifier."""
    source = Path(path) if path else CASES_FILE
    try:
        lines = source.read_text(encoding="utf-8").splitlines()
    except OSError as error:
        raise CaseError(f"{source}: {error}") from error
    for line in lines:
        line = line.strip()
        if not line:
            continue
        case = json.loads(line)
        if case.get("id") == case_id:
            return case
    raise CaseError(f"{source}: case {case_id!r} not found")


def validate_messages(messages, source="messages"):
    """Return a non-empty list of non-empty client messages from ``source``."""
    if not isinstance(messages, list) or not messages:
        raise CaseError(f"{source}: expected a non-empty list of client messages")
    for position, message in enumerate(messages, start=1):
        if not isinstance(message, str) or not message.strip():
            raise CaseError(f"{source}: message {position} is not a non-empty string")
    return list(messages)


def load_messages(path):
    """Read the client messages of one conversation from a JSON file."""
    source = Path(path)
    try:
        document = json.loads(source.read_text(encoding="utf-8"))
    except OSError as error:
        raise CaseError(f"{source}: {error}") from error
    except json.JSONDecodeError as error:
        raise CaseError(f"{source}: {error}") from error
    return validate_messages(document, source=str(source))


def case_messages(case, messages=None):
    """Return the client messages of one run: the explicit list or the case first message."""
    case_id = case.get("id") if isinstance(case, dict) else None
    if messages is None:
        first = case.get("first_message") if isinstance(case, dict) else None
        if not isinstance(first, str) or not first.strip():
            raise CaseError(f"case {case_id} has no first_message")
        selected = [first]
    else:
        selected = validate_messages(messages, source=f"case {case_id} messages")
    limit = case.get("max_turns") if isinstance(case, dict) else None
    if isinstance(limit, int) and not isinstance(limit, bool) and limit > 0 and len(selected) > limit:
        raise CaseError(f"case {case_id} allows {limit} turns and {len(selected)} messages were given")
    return selected


def write_session(out_dir, session):
    """Write the session export and collect it into both BENCH-02 JSONL files."""
    schema, collect = load_measure()
    target = Path(out_dir)
    sessions = target / "sessions"
    sessions.mkdir(parents=True, exist_ok=True)
    path = sessions / f"{session['case_id']}.json"
    path.write_text(json.dumps(session, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    records, conversation = collect.session_records(session, str(path))
    collect.write_jsonl(target / "turns.jsonl", records)
    collect.write_jsonl(target / "conversations.jsonl", [conversation])
    return records, conversation


def http_json(url, method="GET", payload=None, token=None, timeout=120):
    """Send a JSON request and return the decoded body, or raise ``DifyError``."""
    data = json.dumps(payload).encode("utf-8") if payload is not None else None
    headers = {"Accept": "application/json"}
    if data is not None:
        headers["Content-Type"] = "application/json"
    if token:
        headers["Authorization"] = f"Bearer {token}"
    request = urllib.request.Request(url, data=data, method=method, headers=headers)
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            body = response.read()
    except urllib.error.HTTPError as error:
        body = error.read()
        raise DifyError(f"{method} {url} answered {error.code}: {_error_message(body)}") from error
    except urllib.error.URLError as error:
        raise DifyError(f"{method} {url} failed: {error.reason}") from error
    if not body:
        return None
    try:
        return json.loads(body)
    except json.JSONDecodeError as error:
        raise DifyError(f"{method} {url} answered something that is not JSON") from error


def _error_message(body):
    try:
        document = json.loads(body)
    except (json.JSONDecodeError, UnicodeDecodeError):
        return body.decode("utf-8", "replace")[:300]
    if isinstance(document, dict):
        for key in ("message", "error", "code"):
            if document.get(key):
                return str(document[key])[:300]
    return str(document)[:300]


class Console:
    """Session-cookie client for the Dify console API."""

    def __init__(self, base_url=CONSOLE_URL):
        self.base_url = base_url.rstrip("/")
        self.jar = http.cookiejar.CookieJar()
        self.opener = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(self.jar))

    def request(self, method, path, payload=None, timeout=120):
        url = self.base_url + path
        data = json.dumps(payload).encode("utf-8") if payload is not None else None
        headers = {"Accept": "application/json"}
        if data is not None:
            headers["Content-Type"] = "application/json"
        csrf = self.csrf_token()
        if csrf:
            headers["X-CSRF-Token"] = csrf
        request = urllib.request.Request(url, data=data, method=method, headers=headers)
        try:
            with self.opener.open(request, timeout=timeout) as response:
                body = response.read()
        except urllib.error.HTTPError as error:
            body = error.read()
            raise DifyError(f"{method} {path} answered {error.code}: {_error_message(body)}") from error
        except urllib.error.URLError as error:
            raise DifyError(f"{method} {path} failed: {error.reason}") from error
        if not body:
            return None
        try:
            return json.loads(body)
        except json.JSONDecodeError:
            return {"raw": body.decode("utf-8", "replace")}

    def csrf_token(self):
        for cookie in self.jar:
            if cookie.name in ("csrf_token", "__Host-csrf_token"):
                return cookie.value
        return None

    def get(self, path, timeout=120):
        return self.request("GET", path, timeout=timeout)

    def post(self, path, payload=None, timeout=120):
        return self.request("POST", path, payload if payload is not None else {}, timeout=timeout)

    def put(self, path, payload=None, timeout=120):
        return self.request("PUT", path, payload if payload is not None else {}, timeout=timeout)


def wait_for(label, probe, timeout=300, interval=3):
    """Call ``probe`` until it returns a truthy value or the timeout expires."""
    deadline = time.monotonic() + timeout
    last = None
    while time.monotonic() < deadline:
        try:
            value = probe()
        except Exception as error:
            last = str(error)
            value = None
        if value:
            return value
        time.sleep(interval)
    raise DifyError(f"{label} did not become ready within {timeout}s: {last or 'no response'}")


def read_state(state_dir):
    """Read the key/value state file the shell script generated."""
    path = Path(state_dir) / "stack.env"
    values = {}
    if not path.is_file():
        return values
    for line in path.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        key, value = line.split("=", 1)
        values[key] = value
    return values


def read_secret(path=SECRET_FILE):
    """Read the model endpoint key without echoing it."""
    try:
        value = Path(path).read_text(encoding="utf-8").strip()
    except OSError as error:
        raise DifyError(f"cannot read the model endpoint key from {path}: {error}") from error
    if not value:
        raise DifyError(f"the model endpoint key file {path} is empty")
    return value


def _redact(text, secret):
    return str(text).replace(secret, "[hidden]") if secret else str(text)


def ensure_setup(console, email, password):
    """Create the admin account when the workspace is still empty."""
    status = console.get("/setup")
    if isinstance(status, dict) and status.get("step") == "finished":
        return
    console.post("/setup", {"email": email, "name": "Benchmark", "password": password, "language": "en-US"})
    print("setup: admin account created")


def login(console, email, password):
    encoded = base64.b64encode(password.encode("utf-8")).decode("ascii")
    result = console.post("/login", {"email": email, "password": encoded, "remember_me": True})
    if not isinstance(result, dict) or result.get("result") != "success":
        raise DifyError(f"login failed: {result}")
    return console


def plugin_installed(console):
    try:
        listing = console.get("/workspaces/current/plugin/list")
    except DifyError:
        return False
    plugins = listing.get("plugins") if isinstance(listing, dict) else None
    if not isinstance(plugins, list):
        return False
    return any(item.get("plugin_id") == PLUGIN_ID for item in plugins if isinstance(item, dict))


def install_plugin(console):
    """Install the pinned OpenAI-compatible model plugin from the marketplace."""
    if plugin_installed(console):
        print(f"setup: plugin {PLUGIN_ID} already installed")
        return
    console.post(
        "/workspaces/current/plugin/install/marketplace",
        {"plugin_unique_identifiers": [PLUGIN_UNIQUE_IDENTIFIER]},
        timeout=600,
    )
    wait_for("plugin installation", lambda: plugin_installed(console), timeout=600)
    print(f"setup: plugin {PLUGIN_ID} {PLUGIN_VERSION} installed")


def provider_ready(console):
    try:
        listing = console.get("/workspaces/current/model-providers?model_type=llm")
    except DifyError:
        return False
    data = listing.get("data") if isinstance(listing, dict) else None
    if not isinstance(data, list):
        return False
    return any(item.get("provider") == MODEL_PROVIDER_PATH for item in data if isinstance(item, dict))


def model_credentials(api_key, endpoint_url=MODEL_BASE_URL):
    """Return the credential fields the plugin needs for the benchmark endpoint."""
    return {
        "api_key": api_key,
        "endpoint_url": endpoint_url,
        "mode": "chat",
        "context_size": "65536",
        "max_tokens_to_sample": "4096",
        "function_calling_type": "tool_call",
        "stream_function_calling": "not_supported",
        "agent_thought_support": "not_supported",
        "api_type": "chat_completions",
        "extra_headers": json.dumps({"x-opencode-session": CREDENTIAL_SESSION}),
    }


def _compose(*arguments, timeout=300, state_dir=DEFAULT_STATE_DIR):
    command = [
        "docker",
        "compose",
        "--env-file",
        str(Path(state_dir) / "stack.env"),
        *arguments,
    ]
    result = subprocess.run(
        command,
        cwd=str(DIRECTORY),
        capture_output=True,
        text=True,
        timeout=timeout,
    )
    if result.returncode != 0:
        raise DifyError(f"docker compose {' '.join(arguments)} failed: {result.stderr.strip()[:300]}")
    return result.stdout


def point_credential_at_benchmark(state_dir=DEFAULT_STATE_DIR):
    """Rewrite the stored credential endpoint after the stub validation.

    Dify validates a model credential by calling the model endpoint, and the plugin
    schema has no field for a request header. The benchmark gateway rejects a request
    without ``x-opencode-session``, so the credential is validated against the local
    stub and the stored configuration is then pointed at the benchmark endpoint.
    """
    state = read_state(state_dir)
    database = state.get("DIFY_DB_NAME", "dify")
    user = state.get("DIFY_DB_USER", "dify")
    endpoint = MODEL_BASE_URL.replace("'", "''")
    headers = json.dumps({"x-opencode-session": CREDENTIAL_SESSION}).replace("'", "''")
    statement = (
        "UPDATE provider_model_credentials SET encrypted_config = ("
        "jsonb_set("
        "jsonb_set(encrypted_config::jsonb, '{endpoint_url}', "
        f"to_jsonb('{endpoint}'::text)), "
        "'{extra_headers}', "
        f"to_jsonb('{headers}'::text))"
        ")::text WHERE model_name = '"
        + MODEL
        + "' AND provider_name LIKE '%openai_api_compatible';"
    )
    _compose(
        "exec", "-T", "db", "psql", "-U", user, "-d", database, "-v", "ON_ERROR_STOP=1", "-c", statement,
        state_dir=state_dir,
    )
    verify = (
        "SELECT jsonb_build_object("
        "'endpoint_url', encrypted_config::jsonb->>'endpoint_url', "
        "'extra_headers', encrypted_config::jsonb->>'extra_headers'"
        ") FROM provider_model_credentials WHERE model_name = '"
        + MODEL
        + "' AND provider_name LIKE '%openai_api_compatible';"
    )
    stored = _compose(
        "exec", "-T", "db", "psql", "-U", user, "-d", database, "-t", "-A", "-c", verify, state_dir=state_dir
    )
    if MODEL_BASE_URL not in stored:
        raise DifyError(f"the stored model credential was not updated: {stored.strip()}")
    _compose(
        "exec",
        "-T",
        "redis",
        "sh",
        "-c",
        'redis-cli --no-auth-warning -a "$REDIS_PASSWORD" FLUSHALL >/dev/null',
        state_dir=state_dir,
    )
    _compose("restart", "api", timeout=600, state_dir=state_dir)
    wait_for(
        "API after restart",
        lambda: http_json("http://127.0.0.1:18802/health", timeout=10),
        timeout=300,
        interval=2,
    )
    print(f"setup: model credential pointed at {MODEL_BASE_URL}")


def _create_or_update_credential(console, api_key, endpoint_url, update):
    path = f"/workspaces/current/model-providers/{MODEL_PROVIDER_PATH}/models/credentials"
    credentials = model_credentials(api_key, endpoint_url)
    payload = {"model": MODEL, "model_type": "llm", "credentials": credentials, "name": "bench-07"}
    if not update:
        console.post(path, payload, timeout=300)
        return
    current = console.get(
        f"/workspaces/current/model-providers/{MODEL_PROVIDER_PATH}/models/credentials"
        f"?model={urllib.parse.quote(MODEL)}&model_type=llm"
    )
    credential_id = current.get("current_credential_id") if isinstance(current, dict) else None
    if not credential_id:
        raise DifyError("the existing model credential has no identifier")
    console.put(path, {**payload, "credential_id": credential_id}, timeout=300)


def configure_model(console, api_key, state_dir=DEFAULT_STATE_DIR):
    """Create the provider credential and the custom model, then make it active."""
    wait_for("model provider", lambda: provider_ready(console), timeout=600)
    rewritten = False
    try:
        _create_or_update_credential(console, api_key, MODEL_BASE_URL, update=False)
        print(f"setup: model {MODEL} created")
    except DifyError as error:
        message = _redact(error, api_key).lower()
        if "missingsessionid" not in message and "x-opencode-session" not in message:
            if "already" not in message and "exists" not in message:
                raise
            _create_or_update_credential(console, api_key, MODEL_STUB_URL, update=True)
            rewritten = True
        else:
            try:
                _create_or_update_credential(console, api_key, MODEL_STUB_URL, update=False)
            except DifyError as second:
                second_message = _redact(second, api_key).lower()
                if "already" not in second_message and "exists" not in second_message:
                    raise
                _create_or_update_credential(console, api_key, MODEL_STUB_URL, update=True)
            rewritten = True
        print(f"setup: model {MODEL} validated through the local credential stub")
    if rewritten:
        point_credential_at_benchmark(state_dir)
    current = console.get(
        f"/workspaces/current/model-providers/{MODEL_PROVIDER_PATH}/models/credentials"
        f"?model={urllib.parse.quote(MODEL)}&model_type=llm"
    )
    credential_id = current.get("current_credential_id") if isinstance(current, dict) else None
    if credential_id:
        console.post(
            f"/workspaces/current/model-providers/{MODEL_PROVIDER_PATH}/models",
            {"model": MODEL, "model_type": "llm", "config_from": "custom-model", "credential_id": credential_id},
        )


def configure_tools(console, provider=TOOL_PROVIDER, tools_file=None):
    """Create the six contract tools as one custom API tool provider."""
    schema = json.dumps(build_openapi(load_tools(tools_file), MOCK_API_FOR_DIFY), ensure_ascii=False)
    payload = {
        "provider": provider,
        "icon": {"content": "🛠️", "background": "#E0F2FE"},
        "credentials": {"auth_type": "none"},
        "schema_type": "openapi",
        "schema": schema,
        "privacy_policy": "",
        "custom_disclaimer": "",
        "labels": [],
    }
    try:
        console.get(f"/workspaces/current/tool-provider/api/get?provider={provider}")
        console.post(
            "/workspaces/current/tool-provider/api/update",
            {**payload, "original_provider": provider},
            timeout=300,
        )
        print(f"setup: tool provider {provider} updated")
    except DifyError:
        console.post("/workspaces/current/tool-provider/api/add", payload, timeout=300)
        print(f"setup: tool provider {provider} created")


def app_state(state_dir, name="app.json"):
    path = Path(state_dir) / name
    if not path.is_file():
        return {}
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return {}


def save_app_state(state_dir, values, name="app.json"):
    path = Path(state_dir) / name
    path.write_text(json.dumps(values, indent=2) + "\n", encoding="utf-8")
    path.chmod(0o600)


def portable_dsl(console, content, provider=TOOL_PROVIDER):
    """Point the exported tool references at the local API tool provider.

    A Dify export stores the UUID of the custom API tool provider, which is created
    per workspace. The export stays as Dify wrote it and the identifier is replaced
    at import time so the same file works on a fresh workspace.
    """
    providers = console.get("/workspaces/current/tools/api")
    provider_id = None
    for item in providers if isinstance(providers, list) else []:
        if isinstance(item, dict) and item.get("name") == provider:
            provider_id = item.get("id")
            break
    if not provider_id:
        raise DifyError(f"tool provider {provider} is not available")
    return re.sub(r"(provider_id:\s*)[0-9a-fA-F-]{36}", r"\g<1>" + provider_id, content)


def ensure_app(console, state_dir, dsl_name="app-dsl.yml", state_name="app.json", provider=TOOL_PROVIDER):
    """Import an application DSL once and reuse the application afterwards."""
    state = app_state(state_dir, state_name)
    app_id = state.get("app_id")
    if app_id:
        try:
            console.get(f"/apps/{app_id}")
            return app_id
        except DifyError:
            app_id = None
    dsl = portable_dsl(console, (DIRECTORY / dsl_name).read_text(encoding="utf-8"), provider)
    response = console.post("/apps/imports", {"mode": "yaml-content", "yaml_content": dsl}, timeout=300)
    app_id = response.get("app_id") if isinstance(response, dict) else None
    if not app_id:
        raise DifyError(f"the application import did not return an app id: {response}")
    save_app_state(state_dir, {"app_id": app_id}, state_name)
    print(f"setup: application imported as {app_id}")
    return app_id


def ensure_api_key(console, state_dir, app_id, key_name="app-key", state_name="app.json"):
    """Return an existing Service API key of the application or create one."""
    path = Path(state_dir) / key_name
    state = app_state(state_dir, state_name)
    if (
        path.is_file()
        and path.read_text(encoding="utf-8").strip()
        and state.get("api_key_app_id") == app_id
    ):
        return path.read_text(encoding="utf-8").strip()
    listing = console.get(f"/apps/{app_id}/api-keys")
    data = listing.get("data") if isinstance(listing, dict) else None
    if isinstance(data, list) and data:
        token = data[0].get("token")
    else:
        created = console.post(f"/apps/{app_id}/api-keys")
        token = created.get("token") if isinstance(created, dict) else None
    if not token:
        raise DifyError("the application has no Service API key")
    path.write_text(token + "\n", encoding="utf-8")
    path.chmod(0o600)
    save_app_state(state_dir, {**state, "app_id": app_id, "api_key_app_id": app_id}, state_name)
    return token


def export_dsl(app_id, target):
    """Export the application configuration without credentials into ``target``."""
    console = Console()
    state = read_state(DEFAULT_STATE_DIR)
    login(console, state["DIFY_ADMIN_EMAIL"], state["DIFY_ADMIN_PASSWORD"])
    document = console.get(f"/apps/{app_id}/export?include_secret=false")
    content = document.get("data") if isinstance(document, dict) else None
    if not isinstance(content, str):
        raise DifyError("the export did not return YAML content")
    Path(target).write_text(content, encoding="utf-8")
    return content


def configure(state_dir=DEFAULT_STATE_DIR, v2=False):
    """Bring a fresh workspace to the benchmark configuration.

    Without ``v2`` the call configures the V1 provider and application exactly as
    before. With ``v2`` it adds the ``mock-api-v2`` provider and imports the V2
    application in ``app-v2.json`` with its key in ``app-key-v2``, leaving the V1
    application and key untouched.
    """
    state_dir = Path(state_dir).expanduser().resolve()
    state = read_state(state_dir)
    for key in ("DIFY_ADMIN_EMAIL", "DIFY_ADMIN_PASSWORD"):
        if not state.get(key):
            raise DifyError(f"{Path(state_dir) / 'stack.env'} has no {key}; run setup.sh")
    console = Console()
    wait_for("console API", lambda: console.get("/setup"), timeout=300)
    ensure_setup(console, state["DIFY_ADMIN_EMAIL"], state["DIFY_ADMIN_PASSWORD"])
    login(console, state["DIFY_ADMIN_EMAIL"], state["DIFY_ADMIN_PASSWORD"])
    install_plugin(console)
    api_key = read_secret()
    configure_model(console, api_key, state_dir)
    if v2:
        configure_tools(console, TOOL_PROVIDER_V2, TOOLS_FILE_V2)
        app_id = ensure_app(console, state_dir, "app-dsl-v2.yml", "app-v2.json", TOOL_PROVIDER_V2)
        ensure_api_key(console, state_dir, app_id, "app-key-v2", "app-v2.json")
        print(f"setup: V2 application {app_id} is ready at {SERVICE_URL}")
        return
    configure_tools(console)
    app_id = ensure_app(console, state_dir)
    ensure_api_key(console, state_dir, app_id)
    print(f"setup: application {app_id} is ready at {SERVICE_URL}")


def stream_turn(query, conversation_id, app_key, user="bench-07", timeout=300):
    """Send one user message and return its events, wall time and conversation id."""
    body = {"inputs": {}, "query": query, "response_mode": "streaming", "user": user}
    if conversation_id:
        body["conversation_id"] = conversation_id
    request = urllib.request.Request(
        f"{SERVICE_URL}/chat-messages",
        data=json.dumps(body).encode("utf-8"),
        method="POST",
        headers={
            "Authorization": f"Bearer {app_key}",
            "Content-Type": "application/json",
            "Accept": "text/event-stream",
        },
    )
    started = time.monotonic()
    lines = []
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            for line in response:
                lines.append(line)
                decoded = line.decode("utf-8", "replace").strip()
                if decoded == "data: [DONE]":
                    break
                if decoded.startswith("data:"):
                    try:
                        event = json.loads(decoded[5:].strip())
                    except json.JSONDecodeError:
                        continue
                    if isinstance(event, dict) and event.get("event") == "message_end":
                        break
    except urllib.error.HTTPError as error:
        raise DifyError(f"chat-messages answered {error.code}: {_error_message(error.read())}") from error
    except urllib.error.URLError as error:
        raise DifyError(f"chat-messages failed: {error.reason}") from error
    ended = time.monotonic()
    events = split_sse(lines)
    for event in events:
        if event.get("event") == "error":
            raise DifyError(f"chat-messages returned an error event: {event.get('message') or event}")
    conversation = next(
        (event.get("conversation_id") for event in events if event.get("conversation_id")),
        conversation_id,
    )
    message_id = None
    for event in events:
        if event.get("event") == "message_end":
            message_id = event.get("id") or event.get("message_id") or message_id
        if not message_id:
            message_id = event.get("message_id")
    return events, int((ended - started) * 1000), conversation, message_id


def fetch_message(app_key, conversation_id, message_id, user="bench-07", timeout=60):
    """Read the stored assistant message, with its resolved agent thoughts."""
    query = urllib.parse.urlencode({"conversation_id": conversation_id, "user": user, "limit": 20})
    document = http_json(f"{SERVICE_URL}/messages?{query}", token=app_key, timeout=timeout)
    items = document.get("data") if isinstance(document, dict) else None
    if not isinstance(items, list):
        return None
    for item in items:
        if isinstance(item, dict) and item.get("id") == message_id:
            return item
    return None


def check_mock_api(url=MOCK_API_LOCAL):
    """Fail early when the benchmark business API is not listening."""
    try:
        document = http_json(f"{url}/health", timeout=10)
    except DifyError as error:
        raise DifyError(f"{url}/health is not answering: {error}") from error
    if not isinstance(document, dict) or document.get("status") != "ok":
        raise DifyError(f"{url}/health did not report ok")
    return document


class Conversation:
    """One open conversation against the Dify application.

    The handle carries the ``conversation_id`` Dify returns, so every later message is
    sent in the same conversation, and the turn entries collected so far. A handle is
    used once: ``close_conversation`` writes the exports and the handle refuses new
    messages afterwards.
    """

    def __init__(self, case, out_dir, run, app_key, offered):
        self.case = case
        self.case_id = case.get("id")
        self.out_dir = Path(out_dir)
        self.run = int(run)
        self.app_key = app_key
        self.offered = list(offered)
        self.conversation_id = None
        self.turns = []
        self.closed = False
        self.records = None
        self.conversation = None

    def limit(self):
        value = self.case.get("max_turns")
        if isinstance(value, int) and not isinstance(value, bool) and value > 0:
            return value
        return None


def open_conversation(
    case,
    out_dir,
    run=1,
    state_dir=DEFAULT_STATE_DIR,
    app_key=None,
    mock_api=MOCK_API_LOCAL,
):
    """Open one conversation of one case and return its handle.

    ``case`` is a case record from ``cases.jsonl`` or its identifier. The handle holds
    the output directory, the Service API key, the tools offered by the application and
    the ``conversation_id``, which stays empty until the first reply. Nothing is sent and
    nothing is written here.
    """
    record = load_case(case) if isinstance(case, str) else case
    if not isinstance(record, dict) or not record.get("id"):
        raise CaseError("open_conversation expects a case record with an id")
    if app_key:
        key = app_key.strip()
    else:
        try:
            key = (Path(state_dir) / "app-key").read_text(encoding="utf-8").strip()
        except OSError as error:
            raise CaseError(f"cannot read the application Service API key: {error}; run setup.sh") from error
    if not key:
        raise CaseError("the application Service API key is empty; run setup.sh")
    check_mock_api(mock_api)
    return Conversation(record, out_dir, run, key, tool_names(load_tools()))


def send_message(handle, message):
    """Send one client message, wait for the reply and return the assistant text.

    The message and its reply are one turn of the conversation. When the handle already
    has a ``conversation_id`` it is sent with the request, so Dify answers in the context
    of the messages before it. The turn carries the client wall clock of its own
    ``POST /chat-messages`` and ``internal_ms`` stays ``null``.
    """
    if not isinstance(handle, Conversation):
        raise CaseError("send_message expects the handle open_conversation returned")
    if handle.closed:
        raise CaseError(f"the conversation of case {handle.case_id} is already closed")
    if not isinstance(message, str) or not message.strip():
        raise CaseError(f"case {handle.case_id}: a client message must be a non-empty string")
    position = len(handle.turns) + 1
    limit = handle.limit()
    if limit is not None and position > limit:
        raise CaseError(f"case {handle.case_id} allows {limit} turns and {position} were sent")
    events, wall_ms, returned_id, message_id = stream_turn(
        message, handle.conversation_id, handle.app_key
    )
    if not returned_id:
        raise CaseError(f"turn {position} of case {handle.case_id} did not return a conversation id")
    if handle.conversation_id and returned_id != handle.conversation_id:
        raise CaseError(
            f"turn {position} of case {handle.case_id} answered in conversation {returned_id} "
            f"instead of {handle.conversation_id}"
        )
    handle.conversation_id = returned_id
    stored = None
    if message_id:
        try:
            stored = fetch_message(handle.app_key, returned_id, message_id)
        except DifyError:
            stored = None
    entry = turn_entry(
        events,
        turn=position,
        roles=("user", "assistant"),
        model=MODEL,
        wall_ms=wall_ms,
        ended_at=datetime.now(timezone.utc),
        offered=handle.offered,
        stored=stored,
    )
    handle.turns.append(entry)
    return entry["text"]


def close_conversation(handle):
    """Write both BENCH-02 exports of the conversation and return ``(turns, conversation)``.

    The session export carries one assistant turn per client message. Closing twice
    returns the records written the first time and writes nothing again.
    """
    if not isinstance(handle, Conversation):
        raise CaseError("close_conversation expects the handle open_conversation returned")
    if handle.closed:
        return handle.records, handle.conversation
    if not handle.turns:
        raise CaseError(f"the conversation of case {handle.case_id} has no assistant turn to write")
    session = session_document(handle.case_id, handle.run, MODEL, handle.turns)
    records, conversation = write_session(handle.out_dir, session)
    handle.records = records
    handle.conversation = conversation
    handle.closed = True
    return records, conversation


def run_case(
    case_id,
    out_dir,
    run=1,
    state_dir=DEFAULT_STATE_DIR,
    app_key=None,
    mock_api=MOCK_API_LOCAL,
    messages=None,
):
    """Conduct one conversation of one case and write the BENCH-02 exports.

    The batch path is a particular case of the session: ``open_conversation`` opens it,
    ``send_message`` sends each client message in order — the second only after the reply
    to the first — and ``close_conversation`` writes the exports. The first call opens the
    conversation and every later call sends the ``conversation_id`` Dify returned, so the
    application keeps the context of the messages before it. Each assistant reply becomes
    one turn, with the client wall clock of its own request.
    """
    case = load_case(case_id)
    selected = case_messages(case, messages)
    handle = open_conversation(case, out_dir, run=run, state_dir=state_dir, app_key=app_key, mock_api=mock_api)
    for message in selected:
        send_message(handle, message)
    records, conversation = close_conversation(handle)
    return records, conversation, handle.conversation_id


def main(argv=None):
    parser = argparse.ArgumentParser(prog="bench_dify.py", description="Dify adapter for the benchmark.")
    subparsers = parser.add_subparsers(dest="command", required=True)
    configure_parser = subparsers.add_parser("configure", help="configure the Dify workspace")
    configure_parser.add_argument("--state-dir", default=str(DEFAULT_STATE_DIR))
    configure_parser.add_argument(
        "--v2",
        action="store_true",
        help="also configure the V2 tool provider and application, leaving V1 intact",
    )
    run_parser = subparsers.add_parser("run", help="run one case and write the exports")
    run_parser.add_argument("--case", required=True)
    run_parser.add_argument("--out", required=True)
    run_parser.add_argument("--run", type=int, default=1)
    run_parser.add_argument("--state-dir", default=str(DEFAULT_STATE_DIR))
    run_parser.add_argument("--app-key")
    run_parser.add_argument("--mock-api", default=MOCK_API_LOCAL)
    run_parser.add_argument("--messages", help="JSON file with the client messages of the conversation")
    export_parser = subparsers.add_parser("export", help="export the application DSL")
    export_parser.add_argument("--app-id", required=True)
    export_parser.add_argument("--target", required=True)
    arguments = parser.parse_args(argv)
    try:
        if arguments.command == "configure":
            configure(Path(arguments.state_dir), v2=arguments.v2)
        elif arguments.command == "run":
            messages = load_messages(arguments.messages) if arguments.messages else None
            records, conversation, conversation_id = run_case(
                arguments.case,
                arguments.out,
                run=arguments.run,
                state_dir=Path(arguments.state_dir),
                app_key=arguments.app_key,
                mock_api=arguments.mock_api,
                messages=messages,
            )
            print(
                json.dumps(
                    {
                        "case": conversation["case_id"],
                        "harness": conversation["harness"],
                        "turns": conversation["turns"],
                        "wall_ms": conversation["total_wall_ms"],
                        "input_tokens": conversation["total_input_tokens"],
                        "output_tokens": conversation["total_output_tokens"],
                        "conversation_id": conversation_id,
                        "csv": str(Path(arguments.out)),
                    },
                    ensure_ascii=False,
                )
            )
            return 0
        elif arguments.command == "export":
            content = export_dsl(arguments.app_id, arguments.target)
            print(f"export: wrote {len(content)} characters to {arguments.target}")
            return 0
    except (DifyError, CaseError) as error:
        secret = ""
        if SECRET_FILE.is_file():
            try:
                secret = read_secret()
            except DifyError:
                secret = ""
        print(f"bench_dify: {_redact(error, secret)}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
