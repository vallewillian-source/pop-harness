"""Run benchmark cases against one private POP Harness instance.

The command provisions an instance of its own under a data directory outside
the repository, on port 18790, with the six benchmark tools declared for its
organization and the fixed provider endpoint in ``[llm]``. It starts the mock
business API when it is not running, forwards the model calls through
``chat_relay.py`` so the provider receives the session header the harness
cannot send, and keeps one instance, one mock API and one relay for every case
of the invocation.

Each case is one conversation: the client sends its messages one after the
other on the same adapter conversation, the harness answers each one and the
client times the whole request and wait of every turn. The invocation can carry
several cases (``--case`` repeated), so the embedding model of the Jev G3 gate
is installed once, before the first conversation, and never inside a measured
window.

The simulated customer of the benchmark is interactive: it reads the answer
before it writes the next message. The module therefore exposes the same path
as a session:

``open_conversation(case, out_dir, run)`` opens the conversation and keeps the
instance up, ``send_message(handle, message)`` sends one client message, waits
for the answer, records the client clock of that turn and returns the reply
text, and ``close_conversation(handle)`` writes the exports and returns their
records. The ``--messages`` batch of the command line is a case of the session:
it opens, sends every message and closes.

The answers are exported by ``export_turns.py`` into ``turns.jsonl``,
``conversations.jsonl``, ``jev_calls.jsonl`` and the ``client_timings.json``
sidecar, in the BENCH-02 schema. The provider key is read from
``BENCH_OPENCODE_KEY`` or from ``~/.secrets/opencode-go-bench`` and never enters
a file, a log line or the printed output.
"""

import argparse
import atexit
import json
import os
import re
import subprocess
import sys
import time
from pathlib import Path
from urllib.error import HTTPError, URLError
from urllib.request import Request, urlopen

ADAPTER_DIR = Path(__file__).resolve().parent
ROOT = ADAPTER_DIR.parents[2]
if str(ADAPTER_DIR) not in sys.path:
    sys.path.insert(0, str(ADAPTER_DIR))

import chat_relay
import export_turns

BASE_CONFIG = ADAPTER_DIR / "poph-bench.toml"
TOOLS_CONFIG = ADAPTER_DIR / "tools.toml"
TOOLS_CONFIG_V2 = ADAPTER_DIR / "tools-v2.toml"
INSTRUCTIONS = ADAPTER_DIR / "agent-instructions.json"
INSTRUCTIONS_V2 = ADAPTER_DIR / "agent-instructions-v2.json"
GUARDS_V2 = ADAPTER_DIR / "agent-jev-v2.json"
CASES = ROOT / "bench" / "cases" / "cases.jsonl"
MOCK_API = ROOT / "bench" / "mock-api" / "server.py"

DEFAULT_PORT = 18790
DEFAULT_MOCK_PORT = 18777
DEFAULT_RELAY_PORT = 18791
DEFAULT_DATA_DIR = Path.home() / ".cache" / "poph-bench"
DEFAULT_POPH = Path.home() / ".cache" / "poph-local-stack" / "poph"
KEY_FILE = Path.home() / ".secrets" / "opencode-go-bench"
TYPESAFE_KEY_FILE = Path.home() / ".secrets" / "typesafe-api-key"

ORG_SLUG = "bench-harness"
ORG_NAME = "Bench Harness"
AGENT_SLUG = "bench-assistant"
AGENT_NAME = "Bench Assistant"
MODEL = "deepseek-v4.1-flash"
TOOL_AUTH_ENV = "POPH_HTTP_TOOL_BENCH"
TOOL_AUTH_VALUE = "Bearer bench-06"
TYPESAFE_ENV = "TYPESAFE_API_KEY"
MODEL_FILES = ("model_int8.onnx", "tokenizer.json")
HARNESS = "pop-harness"
TERMINAL_TOOLS = ("transfer_to_department",)
TURN_TIMEOUT_SECONDS = 240
CLIENT_TIMINGS = export_turns.CLIENT_TIMINGS
OPTION_NAMES = ("data_dir", "port", "mock_port", "relay_port", "poph", "no_jev", "v2")

_RUNTIME = None


class RunError(Exception):
    """The case cannot run with the current environment."""


class ConversationEnded(RunError):
    """The harness refused the message because the conversation left the agent."""


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="run_case.py",
        description="Run benchmark cases on one private POP Harness instance.",
    )
    parser.add_argument(
        "--case",
        action="append",
        required=True,
        help=(
            "case id from bench/cases/cases.jsonl; repeat it to run several "
            "cases against the same instance"
        ),
    )
    parser.add_argument("--harness", default=HARNESS, help="harness name written to the records")
    parser.add_argument("--out", required=True, help="directory for the exported records")
    parser.add_argument("--run", type=int, default=1, help="run number written to the records")
    parser.add_argument(
        "--messages",
        help=(
            "JSON file with the client messages of the case, one turn per "
            "message; it replaces first_message and needs exactly one --case"
        ),
    )
    parser.add_argument("--data-dir", default=str(DEFAULT_DATA_DIR), help="private data directory")
    parser.add_argument("--port", type=int, default=DEFAULT_PORT, help="harness port")
    parser.add_argument("--mock-port", type=int, default=DEFAULT_MOCK_PORT, help="mock API port")
    parser.add_argument("--relay-port", type=int, default=DEFAULT_RELAY_PORT, help="relay port")
    parser.add_argument(
        "--no-jev",
        action="store_true",
        help="run without the Jev even when the key file or the environment has a key",
    )
    parser.add_argument(
        "--v2",
        action="store_true",
        help="provision the V2 instructions and tools, leaving the V1 defaults untouched",
    )
    parser.add_argument("--poph", default=os.environ.get("POPH_BIN", str(DEFAULT_POPH)))
    arguments = parser.parse_args(argv)
    if arguments.harness != HARNESS:
        print(f"run_case: the {HARNESS} adapter writes harness={HARNESS}", file=sys.stderr)
        return 2
    try:
        result = run(arguments)
    except (RunError, export_turns.ExportError, OSError) as error:
        print(f"run_case: {error}", file=sys.stderr)
        return 1
    for case in result["cases"]:
        print(
            f"run_case: {case['case_id']} wrote {case['turns']} turn(s) "
            f"to {case['out']}"
        )
        print(f"run_case: tools_offered={case['tools_offered']}")
        print(f"run_case: tool_calls={case['tool_calls']}")
        print(
            f"run_case: wall_ms={case['wall_ms']} "
            f"internal_ms={case['internal_ms']} "
            f"total_wall_ms={case['total_wall_ms']}"
        )
        if result["jev_available"] and not case["jev_decisions"]:
            print(
                "run_case: WARNING: the Jev key is set but no gate decision was "
                f"recorded in {case['case_id']}"
            )
        for call in case["jev_calls"]:
            print(
                f"run_case: jev_call case={case['case_id']} turn={call['turn']} "
                f"calls={call['calls']} questions={call['questions']} "
                f"ms={call['ms']} tokens={call['tokens']} "
                f"decisions={call['decisions']}"
            )
    if result["jev_available"]:
        print("run_case: jev=on")
    else:
        print(
            f"run_case: jev=off ({result['jev_reason']}); "
            f"turns.jsonl records jev={export_turns.JEV_UNAVAILABLE}"
        )
    return 0


def run(arguments):
    """Run every case of the invocation through the session API."""
    options = resolve_options(options_from_arguments(arguments))
    cases = load_cases(arguments.case)
    overrides = load_messages(arguments.messages) if arguments.messages else None
    if overrides is not None and len(cases) != 1:
        raise RunError("--messages needs exactly one --case")
    plans = [
        {
            "case": case,
            "messages": client_messages(case, overrides),
            "out": case_output_dir(arguments.out, case["id"], len(cases)),
        }
        for case in cases
    ]
    runtime = runtime_for(options)
    try:
        results = []
        for plan in plans:
            handle = open_conversation(
                plan["case"], plan["out"], run=arguments.run, **options
            )
            for message in plan["messages"]:
                send_message(handle, message)
            turns, conversation = close_conversation(handle)
            results.append(
                case_result(plan["case"], plan["out"], turns, conversation)
            )
        return {
            "cases": results,
            "jev_available": runtime["jev_available"],
            "jev_reason": runtime["jev_reason"],
        }
    finally:
        shutdown()


def case_result(case, out_dir, turns, conversation):
    return {
        "case_id": case["id"],
        "out": Path(out_dir),
        "turns": len(turns),
        "tools_offered": sorted(
            {name for record in turns for name in record["tools_offered"]}
        ),
        "tool_calls": [call for record in turns for call in record["tool_calls"]],
        "wall_ms": [record["wall_ms"] for record in turns],
        "internal_ms": [record["internal_ms"] for record in turns],
        "total_wall_ms": conversation["total_wall_ms"],
        "jev_decisions": any(record["jev"] for record in turns),
        "jev_calls": read_jev_calls(Path(out_dir) / "jev_calls.jsonl"),
    }


def option_defaults():
    return {
        "data_dir": str(DEFAULT_DATA_DIR),
        "port": DEFAULT_PORT,
        "mock_port": DEFAULT_MOCK_PORT,
        "relay_port": DEFAULT_RELAY_PORT,
        "poph": os.environ.get("POPH_BIN", str(DEFAULT_POPH)),
        "no_jev": False,
        "v2": False,
    }


def options_from_arguments(arguments):
    return {
        "data_dir": arguments.data_dir,
        "port": arguments.port,
        "mock_port": arguments.mock_port,
        "relay_port": arguments.relay_port,
        "poph": arguments.poph,
        "no_jev": arguments.no_jev,
        "v2": arguments.v2,
    }


def resolve_options(options):
    """Fill the session options with the defaults and refuse a typo."""
    resolved = option_defaults()
    unknown = sorted(set(options) - set(OPTION_NAMES))
    if unknown:
        raise RunError(f"unknown session option(s): {', '.join(unknown)}")
    resolved.update(options)
    resolved["data_dir"] = str(Path(resolved["data_dir"]).expanduser().resolve())
    for name in ("port", "mock_port", "relay_port"):
        value = resolved[name]
        if isinstance(value, bool) or not isinstance(value, int):
            raise RunError(f"{name} must be a port number")
    resolved["no_jev"] = bool(resolved["no_jev"])
    resolved["v2"] = bool(resolved["v2"])
    return resolved


def runtime_for(options):
    """Return the running instance, starting it once with these options."""
    global _RUNTIME
    if _RUNTIME is not None:
        if _RUNTIME["options"] != options:
            raise RunError(
                "the harness instance is already running with other options; "
                "call shutdown() before opening another one"
            )
        return _RUNTIME
    _RUNTIME = start_runtime(options)
    return _RUNTIME


def start_runtime(options):
    """Provision the instance and start everything a session needs, once."""
    data_dir = Path(options["data_dir"])
    data_dir.mkdir(parents=True, exist_ok=True)
    (data_dir / "logs").mkdir(exist_ok=True)
    binary = Path(options["poph"]).expanduser().resolve()
    if not binary.is_file():
        raise RunError(f"harness binary not found: {binary}")
    key = read_key()
    typesafe_key = read_typesafe_key()
    if options["no_jev"]:
        jev_available = False
        jev_reason = "--no-jev"
    elif typesafe_key:
        jev_available = True
        jev_reason = ""
    else:
        jev_available = False
        jev_reason = f"{TYPESAFE_ENV} is not set and {TYPESAFE_KEY_FILE.name} is missing"
    instance = provision(
        binary, data_dir, options["port"], options["mock_port"], v2=options["v2"]
    )
    model_installed = ensure_model(
        binary, instance["config"], data_dir, jev_available
    )
    nonce = int(time.time() * 1000)
    started = []
    relay = None
    try:
        started += start_mock_api(options["mock_port"], data_dir)
        relay, _ = chat_relay.start(
            port=options["relay_port"], session_id=f"bench-06-{nonce}"
        )
        started += start_harness(
            binary,
            instance["config"],
            data_dir,
            key,
            typesafe_key if jev_available else "",
            options["port"],
            options["relay_port"],
        )
        token = create_token(binary, instance["config"])
    except BaseException:
        for process in reversed(started):
            stop_process(process)
        if relay is not None:
            chat_relay.stop(relay)
        raise
    runtime = {
        "options": options,
        "instance": instance,
        "port": options["port"],
        "token": token,
        "started": started,
        "relay": relay,
        "jev_available": jev_available,
        "jev_reason": jev_reason,
        "model_installed": model_installed,
        "call_log": data_dir / "mock-calls.jsonl",
        "stopped": False,
    }
    atexit.register(stop_runtime, runtime)
    return runtime


def stop_runtime(runtime=None):
    """Stop the services the session started; safe to call more than once."""
    global _RUNTIME
    target = _RUNTIME if runtime is None else runtime
    if target is None:
        return
    if not target.get("stopped"):
        target["stopped"] = True
        for process in reversed(target["started"]):
            stop_process(process)
        if target["relay"] is not None:
            chat_relay.stop(target["relay"])
    if target is _RUNTIME:
        _RUNTIME = None


def shutdown():
    """Stop the instance and the services the session started."""
    stop_runtime()


def open_conversation(case, out_dir, run=1, **options):
    """Open one adapter conversation and keep the instance up.

    The handle carries the case, the conversation id, the output directory and
    the turns already sent. The services stay up after this call and after
    ``close_conversation``; they stop on ``shutdown()`` or at process exit.
    """
    if isinstance(run, bool) or not isinstance(run, int) or run < 1:
        raise RunError("run must be a positive integer")
    case = case_data(case)
    runtime = runtime_for(resolve_options(options))
    nonce = int(time.time() * 1000)
    conversation = create_conversation(
        runtime["port"],
        runtime["instance"]["org_id"],
        runtime["instance"]["agent_id"],
        f"{case['id']}:{run}:{nonce}",
        runtime["token"],
    )
    return {
        "case": case,
        "case_id": case["id"],
        "run": run,
        "out_dir": Path(out_dir),
        "conversation_id": conversation,
        "runtime": runtime,
        "nonce": nonce,
        "timings": [],
        "exchanges": [],
        "closed": False,
    }


def send_message(handle, message):
    """Send one client message, wait for the answer and return the reply text."""
    if not isinstance(handle, dict) or handle.get("closed"):
        raise RunError("the conversation is closed")
    if not isinstance(message, str) or not message.strip():
        raise RunError("send_message needs a non-empty client message")
    turn = len(handle["exchanges"]) + 1
    limit = handle["case"].get("max_turns")
    if isinstance(limit, int) and 0 < limit < turn:
        raise RunError(f"case {handle['case_id']} allows {limit} turn(s)")
    runtime = handle["runtime"]
    try:
        turn_id, wall_ms, reply = send_turn(
            runtime["port"],
            runtime["instance"]["org_id"],
            handle["conversation_id"],
            message,
            f"turn-{handle['nonce']}-{turn}",
            runtime["token"],
        )
    except ConversationEnded:
        if not handle["exchanges"]:
            raise
        reply = handle["exchanges"][-1]["reply"]
        handle["ended_by_agent"] = True
        handle["exchanges"].append({"message": message, "reply": reply})
        return reply
    if not isinstance(reply, str):
        raise RunError(f"turn {turn_id} succeeded without a reply text")
    handle["timings"].append(
        {
            "turn": len(handle["timings"]) + 1,
            "turn_id": turn_id,
            "wall_ms": wall_ms,
        }
    )
    handle["exchanges"].append({"message": message, "reply": reply})
    return reply


def conversation_ended(handle):
    """True when the harness refused a message because the conversation left the agent."""
    return bool(isinstance(handle, dict) and handle.get("ended_by_agent"))


def close_conversation(handle):
    """Write the exports of the session and return its turn records.

    The records come back so the driver can hand the transcript to the judge
    without reading the files again. The client clock is written first, and the
    BENCH-02 export reads it back, so both paths of the adapter share one
    measurement.
    """
    if not isinstance(handle, dict) or handle.get("closed"):
        raise RunError("the conversation is already closed")
    runtime = handle["runtime"]
    timing_path = write_client_timings(
        handle["out_dir"], handle["case_id"], handle["conversation_id"], handle["timings"]
    )
    turns, conversation = export_turns.export_conversation(
        runtime["instance"]["db"],
        handle["out_dir"],
        conversation_id=handle["conversation_id"],
        jev_available=runtime["jev_available"],
        call_log=runtime["call_log"],
        client_timings=timing_path,
    )
    handle["closed"] = True
    return turns, conversation


def case_data(case):
    """Return the id, the first message and the turn ceiling of a case.

    A case may arrive as the id, as the object of ``bench/cases/cases.jsonl``
    or as the ``Case`` of the simulated customer, so the session accepts all
    three without the driver converting anything.
    """
    if isinstance(case, str):
        entry = load_case(case)
        return {
            "id": entry["id"],
            "first_message": entry["first_message"],
            "max_turns": entry.get("max_turns"),
        }
    if isinstance(case, dict):
        case_id = case.get("id") or case.get("case_id")
        first_message = case.get("first_message")
        limit = case.get("max_turns")
    else:
        case_id = getattr(case, "case_id", None) or getattr(case, "id", None)
        first_message = getattr(case, "first_message", None)
        limit = getattr(case, "max_turns", None)
    if not isinstance(case_id, str) or not case_id.strip():
        raise RunError("the case has no id")
    if not isinstance(first_message, str) or not first_message.strip():
        raise RunError(f"case {case_id} has no first_message")
    if isinstance(limit, bool) or not isinstance(limit, int):
        limit = None
    return {"id": case_id, "first_message": first_message, "max_turns": limit}


def read_key():
    value = os.environ.get("BENCH_OPENCODE_KEY", "").strip()
    if value:
        return value
    if not KEY_FILE.is_file():
        raise RunError(
            "provider key missing: set BENCH_OPENCODE_KEY or write the key file"
        )
    value = KEY_FILE.read_text(encoding="utf-8").strip()
    if not value:
        raise RunError("provider key file is empty")
    return value


def read_typesafe_key():
    value = os.environ.get(TYPESAFE_ENV, "").strip()
    if value:
        return value
    if not TYPESAFE_KEY_FILE.is_file():
        return ""
    return TYPESAFE_KEY_FILE.read_text(encoding="utf-8").strip()


def read_jev_calls(path):
    if not path.is_file():
        return []
    records = []
    with path.open(encoding="utf-8") as handle:
        for line in handle:
            line = line.strip()
            if not line:
                continue
            try:
                records.append(json.loads(line))
            except json.JSONDecodeError:
                continue
    return records


def load_cases(case_ids):
    """Load every case of the invocation, refusing a repeated id."""
    cases = []
    seen = set()
    for case_id in case_ids:
        if case_id in seen:
            raise RunError(f"case repeated: {case_id}")
        seen.add(case_id)
        cases.append(load_case(case_id))
    return cases


def load_case(case_id):
    if not CASES.is_file():
        raise RunError(f"case file not found: {CASES}")
    with CASES.open(encoding="utf-8") as handle:
        for line in handle:
            line = line.strip()
            if not line:
                continue
            entry = json.loads(line)
            if entry.get("id") == case_id:
                if not entry.get("first_message"):
                    raise RunError(f"case {case_id} has no first_message")
                return entry
    raise RunError(f"case not found: {case_id}")


def load_messages(path):
    """Read the client messages that replace ``first_message`` of the case."""
    source = Path(path).expanduser()
    try:
        payload = json.loads(source.read_text(encoding="utf-8"))
    except OSError as error:
        raise RunError(f"messages file not readable: {source}: {error}")
    except json.JSONDecodeError as error:
        raise RunError(f"messages file is not valid JSON: {source}: {error}")
    if not isinstance(payload, list) or not payload:
        raise RunError(f"messages file must hold a non-empty JSON list: {source}")
    messages = []
    for index, value in enumerate(payload, start=1):
        if not isinstance(value, str) or not value.strip():
            raise RunError(f"messages[{index}] must be a non-empty string: {source}")
        messages.append(value)
    return messages


def client_messages(case, overrides=None):
    """Return the client messages of one case, bounded by its ``max_turns``."""
    messages = list(overrides) if overrides else [case["first_message"]]
    limit = case.get("max_turns")
    if isinstance(limit, int) and not isinstance(limit, bool) and 0 < limit < len(messages):
        raise RunError(
            f"case {case['id']} allows {limit} turn(s), got {len(messages)} message(s)"
        )
    return messages


def case_output_dir(out_dir, case_id, cases):
    """Return the export directory: the root for one case, one subdirectory each otherwise."""
    base = Path(out_dir)
    return base if cases == 1 else base / case_id


def write_client_timings(out_dir, case_id, conversation_id, timings):
    """Write the client clock of one conversation next to its exports."""
    target = Path(out_dir)
    target.mkdir(parents=True, exist_ok=True)
    path = target / CLIENT_TIMINGS
    payload = {
        "case_id": case_id,
        "conversation_id": conversation_id,
        "turns": timings,
    }
    path.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
    return path


def provision(binary, data_dir, port, mock_port, v2=False):
    config = data_dir / "runtime.toml"
    bootstrap = data_dir / "bootstrap.toml"
    instructions = INSTRUCTIONS_V2 if v2 else INSTRUCTIONS
    write_config(bootstrap, render_config(data_dir, port, mock_port, None, v2=v2))
    run_cli(binary, bootstrap, ["migrate"])
    org_id = ensure_org(binary, bootstrap)
    write_config(config, render_config(data_dir, port, mock_port, org_id, v2=v2))
    agent_id = ensure_agent(binary, config)
    ensure_instructions(binary, config, agent_id, instructions)
    ensure_guards(binary, config, v2=v2)
    return {
        "config": config,
        "org_id": org_id,
        "agent_id": agent_id,
        "db": data_dir / "harness.db",
    }


def render_config(data_dir, port, mock_port, org_id, v2=False):
    base = BASE_CONFIG.read_text(encoding="utf-8")
    base = base.replace('"__DATA_DIR__"', json.dumps(str(data_dir)))
    base = re.sub(r"(?m)^port = \d+$", f"port = {port}", base)
    base = base.replace(
        f"http://127.0.0.1:{DEFAULT_MOCK_PORT}/", f"http://127.0.0.1:{mock_port}/"
    )
    if org_id is None:
        return base
    tools = (TOOLS_CONFIG_V2 if v2 else TOOLS_CONFIG).read_text(encoding="utf-8")
    tools = tools.replace("__ORG_ID__", org_id)
    tools = tools.replace(
        f"http://127.0.0.1:{DEFAULT_MOCK_PORT}/", f"http://127.0.0.1:{mock_port}/"
    )
    return base.rstrip() + "\n\n" + tools


def write_config(path, text):
    path.write_text(text, encoding="utf-8")


def run_cli(binary, config, arguments, sensitive=False):
    command = [str(binary), "--config", str(config)] + arguments
    result = subprocess.run(command, capture_output=True, text=True)
    if result.returncode != 0:
        message = "command failed" if sensitive else (result.stderr or result.stdout).strip()
        raise RunError(f"{' '.join(arguments[:2])} failed: {message}")
    return result.stdout


def ensure_org(binary, config):
    listed = json.loads(run_cli(binary, config, ["org", "list", "--offline", "--json"]))
    for org in listed.get("orgs", []):
        if org.get("slug") == ORG_SLUG:
            return org["id"]
    created = json.loads(
        run_cli(
            binary,
            config,
            [
                "org",
                "create",
                "--offline",
                "--name",
                ORG_NAME,
                "--slug",
                ORG_SLUG,
                "--json",
            ],
        )
    )
    return created["org"]["id"]


def ensure_agent(binary, config):
    listed = json.loads(
        run_cli(binary, config, ["--org", ORG_SLUG, "agent", "list", "--offline", "--json"])
    )
    for agent in listed.get("agentes", []):
        if agent.get("slug") == AGENT_SLUG:
            return agent["id"]
    created = json.loads(
        run_cli(
            binary,
            config,
            [
                "--org",
                ORG_SLUG,
                "agent",
                "create",
                "--offline",
                "--name",
                AGENT_NAME,
                "--slug",
                AGENT_SLUG,
                "--provider",
                "openai_compativel",
                "--model",
                MODEL,
                "--temperature",
                "0",
                "--json",
            ],
        )
    )
    return created["agent"]["id"]


def ensure_instructions(binary, config, agent_id, source=None):
    listed = json.loads(
        run_cli(
            binary,
            config,
            ["--org", ORG_SLUG, "instructions", "list", "--offline", "--json"],
        )
    )
    for record in listed.get("instructions", []):
        if record.get("agent_id") == agent_id:
            return
    run_cli(
        binary,
        config,
        [
            "--org",
            ORG_SLUG,
            "instructions",
            "create",
            AGENT_SLUG,
            "--offline",
            "--file",
            str(source or INSTRUCTIONS),
            "--json",
        ],
    )


def load_guard_payload(path=None):
    """Return the guard configuration of the V2 agent as one compact JSON line."""
    source = Path(path or GUARDS_V2)
    try:
        payload = json.loads(source.read_text(encoding="utf-8"))
    except OSError as error:
        raise RunError(f"guard configuration not readable: {source}: {error}")
    except json.JSONDecodeError as error:
        raise RunError(f"guard configuration is not valid JSON: {source}: {error}")
    if not isinstance(payload, dict):
        raise RunError(f"guard configuration must be a JSON object: {source}")
    guards = payload.get("guards")
    if not isinstance(guards, dict) or not guards:
        raise RunError(f"guard configuration has no guards: {source}")
    return json.dumps(payload, separators=(",", ":"))


def ensure_guards(binary, config, v2=False):
    """Write the V2 guard configuration on the benchmark agent.

    The update needs the version the agent list read, so the version is read
    again on every invocation. When the agent already carries the same guard
    object the command is skipped, which keeps a resumed run idempotent.
    """
    if not v2:
        return False
    payload = load_guard_payload()
    wanted = json.loads(payload)
    listed = json.loads(
        run_cli(binary, config, ["--org", ORG_SLUG, "agent", "list", "--offline", "--json"])
    )
    for agent in listed.get("agentes", []):
        if agent.get("slug") != AGENT_SLUG:
            continue
        if agent.get("jev") == wanted:
            return False
        version = agent.get("version")
        if isinstance(version, bool) or not isinstance(version, int):
            raise RunError(f"agent {AGENT_SLUG} has no version in the list")
        run_cli(
            binary,
            config,
            [
                "--org",
                ORG_SLUG,
                "agent",
                "update",
                AGENT_SLUG,
                "--offline",
                "--if-match",
                str(version),
                "--jev-json",
                payload,
                "--json",
            ],
        )
        return True
    raise RunError(f"agent not found after provisioning: {AGENT_SLUG}")


def create_token(binary, config):
    label = f"bench-06-{int(time.time())}"
    output = run_cli(
        binary,
        config,
        ["--org", ORG_SLUG, "token", "create", "--offline", "--label", label, "--json"],
        sensitive=True,
    )
    parsed = json.loads(output)
    token = parsed.get("valor_do_token")
    if not token:
        raise RunError("the token command returned no value")
    return token


def ensure_model(binary, config, data_dir, jev_available):
    """Install the embedding model that makes the G3 gate applicable.

    The call happens once per invocation, before the first conversation, so a
    download never falls inside a measured turn and the second conversation of
    the invocation never installs the model again.
    """
    if not jev_available:
        return False
    models = data_dir / "models"
    if all((models / name).is_file() for name in MODEL_FILES):
        print(f"run_case: embedding model already installed at {models}; not installing")
        return False
    print("run_case: installing the embedding model required by the Jev G3 gate")
    try:
        result = subprocess.run(
            [str(binary), "--config", str(config), "model", "install"],
            capture_output=True,
            text=True,
            timeout=900,
        )
        returncode = result.returncode
    except subprocess.TimeoutExpired:
        returncode = 1
    if returncode != 0:
        print(
            "run_case: WARNING: the embedding model is not installed; "
            "G3 is not applicable and the Jev may record no decision",
            file=sys.stderr,
        )
        return False
    return True


def start_mock_api(port, data_dir):
    if healthy(f"http://127.0.0.1:{port}/health"):
        raise RunError(
            f"mock API port {port} is already in use; stop that service or pass --mock-port"
        )
    call_log = data_dir / "mock-calls.jsonl"
    log = (data_dir / "logs" / "mock-api.log").open("w", encoding="utf-8")
    process = subprocess.Popen(
        [
            sys.executable,
            str(MOCK_API),
            "--port",
            str(port),
            "--call-log",
            str(call_log),
        ],
        stdout=log,
        stderr=subprocess.STDOUT,
    )
    log.close()
    wait_health(f"http://127.0.0.1:{port}/health", process, log.name)
    return [process]


def start_harness(binary, config, data_dir, key, typesafe_key, port, relay_port):
    base = f"http://127.0.0.1:{port}"
    if healthy(f"{base}/healthz"):
        raise RunError(
            f"harness port {port} is already in use; stop that instance or pass --port"
        )
    environment = os.environ.copy()
    environment["BENCH_OPENCODE_KEY"] = key
    environment["POPH_LLM_URL_BASE"] = f"http://127.0.0.1:{relay_port}/v1"
    environment[TOOL_AUTH_ENV] = TOOL_AUTH_VALUE
    if typesafe_key:
        environment[TYPESAFE_ENV] = typesafe_key
    else:
        environment.pop(TYPESAFE_ENV, None)
    log = (data_dir / "logs" / "harness.log").open("w", encoding="utf-8")
    process = subprocess.Popen(
        [str(binary), "--config", str(config), "serve"],
        stdout=log,
        stderr=subprocess.STDOUT,
        env=environment,
    )
    log.close()
    wait_health(f"{base}/healthz", process, log.name)
    return [process]


def wait_health(url, process, log_path, deadline_seconds=30):
    deadline = time.time() + deadline_seconds
    while time.time() < deadline:
        if process.poll() is not None:
            raise RunError(f"service stopped before it was ready; see {log_path}")
        if healthy(url):
            return
        time.sleep(0.2)
    raise RunError(f"service did not answer at {url}; see {log_path}")


def healthy(url):
    try:
        with urlopen(url, timeout=1) as response:
            return response.status == 200
    except (HTTPError, URLError, OSError):
        return False


def create_conversation(port, org_id, agent_id, external_ref, token):
    status, body = request_json(
        "POST",
        f"http://127.0.0.1:{port}/admin/v1/orgs/{org_id}/agents/{agent_id}/adapter-conversations",
        token,
        {"channel": "email", "external_ref": external_ref, "create_case": False},
    )
    if status not in (200, 201):
        raise RunError(f"conversation creation failed: {status} {body}")
    return body["id"]


def send_turn(
    port,
    org_id,
    conversation,
    text,
    idempotency_key,
    token,
    request=None,
    sleep=None,
    clock=None,
    timeout=TURN_TIMEOUT_SECONDS,
):
    """Create one turn and wait for it, timing the request and the wait.

    ``wall_ms`` is the client clock from the moment the request leaves to the
    moment the server reports the turn as succeeded. The engine total is not
    read here; ``export_turns.py`` takes it from ``timings_json.total_ms``. The
    reply text is the one the turn state carries, so a session can hand it to
    the customer without reading the database.
    """
    call = request or request_json
    pause = sleep or time.sleep
    now = clock or time.monotonic
    base = (
        f"http://127.0.0.1:{port}/admin/v1/orgs/{org_id}"
        f"/adapter-conversations/{conversation}"
    )
    started = now()
    status, body = call(
        "POST",
        f"{base}/turns",
        token,
        {"text": text, "idempotency_key": idempotency_key},
    )
    if status == 409 and body.get("code") == "conversation_closed":
        raise ConversationEnded(
            "the conversation left the agent: "
            f"{body.get('message') or 'conversation_closed'}"
        )
    if status not in (200, 202):
        raise RunError(f"turn creation failed: {status} {body}")
    turn_id = body["turn_id"]
    deadline = started + timeout
    while True:
        if deadline - now() <= 0:
            raise RunError(f"turn {turn_id} did not finish in time")
        status, state = call("GET", f"{base}/turns/{turn_id}", token)
        if status != 200:
            raise RunError(f"turn polling failed: {status} {state}")
        if state.get("status") == "succeeded":
            return (
                turn_id,
                round((now() - started) * 1000),
                state.get("reply_text"),
            )
        if state.get("status") in ("failed", "cancelled"):
            raise RunError(f"turn ended as {state['status']}: {state.get('error_code')}")
        pause(1)


def request_json(method, url, token, payload=None):
    data = json.dumps(payload).encode("utf-8") if payload is not None else None
    request = Request(
        url,
        data=data,
        method=method,
        headers={
            "Authorization": f"Bearer {token}",
            "Content-Type": "application/json",
        },
    )
    try:
        with urlopen(request, timeout=30) as response:
            return response.status, json.loads(response.read() or b"{}")
    except HTTPError as error:
        raw = error.read()
        try:
            body = json.loads(raw or b"{}")
        except json.JSONDecodeError:
            body = {"raw": raw.decode("utf-8", "replace")}
        return error.code, body


def stop_process(process):
    if process.poll() is not None:
        return
    process.terminate()
    try:
        process.wait(timeout=10)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait(timeout=5)


if __name__ == "__main__":
    sys.exit(main())
