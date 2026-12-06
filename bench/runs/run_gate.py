"""Run the benchmark resolution gate on the three harnesses.

The gate is the subset of thirty cases of ``bench/cases/subset-30.json`` run
three times on every harness: 30 cases x 3 runs x 3 harnesses = 270
conversations. It decides whether the benchmark may proceed to the full round:
a harness passes when the median of its three resolution rates is at least 60%.

The runner calls the components of the benchmark and rewrites none of them:
the cases come from ``bench/cases``, each conversation runs through the session
API of the adapter in ``bench/adapters``, the simulated customer of
``bench/customer`` writes the messages, and ``bench/judge`` returns one verdict
per transcript. The loop is the same for the three harnesses and is
interactive: the customer writes the first message, the adapter sends it and
returns the reply, the customer reads the reply and writes the next message,
and the conversation ends when the customer signals the end (BENCH-18) or the
case turn cap is reached.

The POP Harness instance is provisioned once, before the first conversation,
and stays up for the whole round, so the embedding model of the Jev G3 gate is
installed outside the measured turns. The competitor stacks are expected to be
up before the runner starts; the runner checks them and starts no container.

The provider key comes from ``~/.secrets/opencode-go-bench`` or from
``POPH_BENCH_API_KEY`` and is copied into the environment of the components.
It is never printed, logged or written to a result file.
"""

import argparse
import hashlib
import importlib.util
import json
import os
import socket
import statistics
import sys
import time
import urllib.error
import urllib.request
from collections import Counter, defaultdict
from datetime import datetime, timezone
from pathlib import Path

RUNS_DIR = Path(__file__).resolve().parent
BENCH_DIR = RUNS_DIR.parent
REPO_ROOT = BENCH_DIR.parent
CASES_FILE = BENCH_DIR / "cases" / "cases.jsonl"
SUBSET_FILE = BENCH_DIR / "cases" / "subset-30.json"
MEASURE_DIR = BENCH_DIR / "measure"
CUSTOMER_FILE = BENCH_DIR / "customer" / "customer.py"
JUDGE_FILE = BENCH_DIR / "judge" / "judge.py"
ADAPTERS = {
    "pop-harness": BENCH_DIR / "adapters" / "poph",
    "dify": BENCH_DIR / "adapters" / "dify",
    "typebot": BENCH_DIR / "adapters" / "typebot",
}
HARNESSES = ("pop-harness", "dify", "typebot")
HARNESS_LABELS = {
    "pop-harness": "POP Harness",
    "dify": "Dify",
    "typebot": "Typebot",
}
GATE_THRESHOLD = 0.60
MAX_TURNS = 12
VERDICT_FIELDS = ("case_id", "harness", "run", "resolved", "correct", "reason")
SECRET_FILE = Path.home() / ".secrets" / "opencode-go-bench"
SECRET_ENV = "POPH_BENCH_API_KEY"
POPH_KEY_ENV = "BENCH_OPENCODE_KEY"
TYPESAFE_ENV = "TYPESAFE_API_KEY"
TYPESAFE_KEY_FILE = Path.home() / ".secrets" / "typesafe-api-key"
QUOTA_URL = "https://opencode.ai/inference/go/v1/usage"
QUOTA_NEAR_CEILING_PERCENT = 90
DOUBLED_PRICE_WINDOWS = ((1, 4), (6, 10))
DIFY_HEALTH = "http://127.0.0.1:18778/health"
TYPEBOT_HEALTH = "http://127.0.0.1:18779/health"
POPH_PORTS = (18777, 18790, 18791)
USER_AGENT = "pop-harness-bench/0.1"
HARNESS_ORDER = {name: index for index, name in enumerate(HARNESSES)}
END_REASONS = ("signal", "turn_cap", "transferred")


class GateError(Exception):
    """The gate cannot run or its records are not complete."""


class Secret:
    __slots__ = ("_value",)

    def __init__(self, value):
        if not isinstance(value, str) or not value.strip():
            raise GateError("the benchmark API key is empty")
        self._value = value.strip()

    def reveal(self):
        return self._value

    def __repr__(self):
        return "Secret('[hidden]')"

    def __str__(self):
        return "[hidden]"


def display_path(path):
    try:
        return Path(path).resolve().relative_to(REPO_ROOT).as_posix()
    except ValueError:
        return str(Path(path))


def now_iso(moment=None):
    moment = datetime.now(timezone.utc) if moment is None else moment
    return moment.strftime("%Y-%m-%dT%H:%M:%SZ")


def read_secret(path=SECRET_FILE, environ=None):
    environment = os.environ if environ is None else environ
    for name in (SECRET_ENV, POPH_KEY_ENV):
        value = environment.get(name, "").strip()
        if value:
            return Secret(value)
    location = Path(path)
    try:
        text = location.read_text(encoding="utf-8").strip()
    except OSError:
        raise GateError(
            f"benchmark API key not found in {SECRET_ENV}, {POPH_KEY_ENV} or {location}"
        ) from None
    if not text:
        raise GateError(f"benchmark API key file is empty: {location}")
    return Secret(text.splitlines()[0].strip())


def export_key(secret):
    return secret.reveal()


def install_secret_environment(secret):
    os.environ[SECRET_ENV] = export_key(secret)
    os.environ[POPH_KEY_ENV] = export_key(secret)
    if not os.environ.get(TYPESAFE_ENV, "").strip() and TYPESAFE_KEY_FILE.is_file():
        value = TYPESAFE_KEY_FILE.read_text(encoding="utf-8").strip()
        if value:
            os.environ[TYPESAFE_ENV] = value


def redact(text, secret=None):
    rendered = str(text)
    if isinstance(secret, Secret):
        rendered = rendered.replace(secret.reveal(), "[hidden]")
    return rendered


def read_text(path):
    try:
        return Path(path).read_text(encoding="utf-8")
    except OSError as error:
        raise GateError(f"cannot read {path}: {error}") from error


def read_json(path):
    try:
        return json.loads(read_text(path))
    except json.JSONDecodeError as error:
        raise GateError(f"{path} is not valid JSON: {error}") from error


def read_jsonl(path):
    records = []
    for number, line in enumerate(read_text(path).splitlines(), start=1):
        line = line.strip()
        if not line:
            continue
        try:
            records.append(json.loads(line))
        except json.JSONDecodeError as error:
            raise GateError(f"{path}: line {number} is not valid JSON: {error}") from error
    return records


def write_json(path, payload):
    location = Path(path)
    location.parent.mkdir(parents=True, exist_ok=True)
    temporary = location.with_name(location.name + ".tmp")
    temporary.write_text(
        json.dumps(payload, indent=2, ensure_ascii=False, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    temporary.replace(location)


def write_jsonl(path, records):
    location = Path(path)
    location.parent.mkdir(parents=True, exist_ok=True)
    temporary = location.with_name(location.name + ".tmp")
    with temporary.open("w", encoding="utf-8") as handle:
        for record in records:
            handle.write(json.dumps(record, ensure_ascii=False, sort_keys=True) + "\n")
    temporary.replace(location)


def load_module(name, path):
    if name in sys.modules:
        return sys.modules[name]
    location = Path(path)
    if not location.is_file():
        raise GateError(f"module not found: {location}")
    specification = importlib.util.spec_from_file_location(name, location)
    if specification is None or specification.loader is None:
        raise GateError(f"cannot load module from {location}")
    module = importlib.util.module_from_spec(specification)
    sys.modules[name] = module
    specification.loader.exec_module(module)
    return module


def load_benchmark_modules():
    return {
        "customer": load_module("bench10_customer", CUSTOMER_FILE),
        "judge": load_module("bench10_judge", JUDGE_FILE),
        "pop-harness": load_module(
            "bench10_poph_run_case", ADAPTERS["pop-harness"] / "run_case.py"
        ),
        "dify": load_module("bench10_dify", ADAPTERS["dify"] / "bench_dify.py"),
        "typebot": load_module(
            "bench10_typebot_run_case", ADAPTERS["typebot"] / "run_case.py"
        ),
    }


def load_schema():
    if str(MEASURE_DIR) not in sys.path:
        sys.path.insert(0, str(MEASURE_DIR))
    import schema

    return schema


def load_cases(path=CASES_FILE):
    records = {}
    for entry in read_jsonl(path):
        case_id = entry.get("id")
        if isinstance(case_id, str) and case_id.strip():
            records[case_id] = entry
    return records


def load_subset(path=SUBSET_FILE, cases_path=CASES_FILE):
    identifiers = read_json(path)
    if not isinstance(identifiers, list) or not identifiers:
        raise GateError(f"{path}: expected a non-empty list of case ids")
    records = load_cases(cases_path)
    selected = []
    seen = set()
    for case_id in identifiers:
        if not isinstance(case_id, str) or not case_id.strip():
            raise GateError(f"{path}: invalid case id {case_id!r}")
        if case_id in seen:
            raise GateError(f"{path}: repeated case id {case_id}")
        seen.add(case_id)
        if case_id not in records:
            raise GateError(f"case {case_id} is not in {cases_path.name}")
        selected.append(records[case_id])
    return selected


def case_exclusion(case, harness):
    mark = case.get("not_comparable")
    if mark is None or mark is False:
        return None
    if mark is True:
        return "marked not comparable for this harness"
    if isinstance(mark, str):
        return "marked not comparable" if mark == harness else None
    if isinstance(mark, dict):
        value = mark.get(harness)
        if value is None:
            value = mark.get("all")
        if value is True:
            return "marked not comparable for this harness"
        if isinstance(value, str) and value.strip():
            return value.strip()
        return None
    if isinstance(mark, list) and harness in mark:
        return "marked not comparable for this harness"
    return None


def doubled_price_window(moment):
    if moment.weekday() > 4:
        return None
    hour = moment.hour + moment.minute / 60 + moment.second / 3600
    for start, end in DOUBLED_PRICE_WINDOWS:
        if start <= hour < end:
            return {"start_hour_utc": start, "end_hour_utc": end}
    return None


def price_window(started_at, finished_at):
    started_window = doubled_price_window(started_at)
    finished_window = doubled_price_window(finished_at)
    outside = started_window is None and finished_window is None
    if outside:
        note = "The whole round ran outside the doubled-price windows."
    elif started_window is not None:
        note = "The round started inside a doubled-price window."
    else:
        note = "The round crossed into a doubled-price window before it finished."
    return {
        "timezone": "UTC",
        "started_at": now_iso(started_at),
        "finished_at": now_iso(finished_at),
        "doubled_price_windows_utc": [
            {"weekdays": "Mon-Fri", "start": "01:00", "end": "04:00"},
            {"weekdays": "Mon-Fri", "start": "06:00", "end": "10:00"},
        ],
        "started_in_doubled_window": started_window is not None,
        "finished_in_doubled_window": finished_window is not None,
        "outside_doubled_price_windows": outside,
        "valid": outside,
        "note": note,
    }


def urllib_quota_transport(url, headers, timeout):
    request = urllib.request.Request(url, headers=headers, method="GET")
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            return response.read().decode("utf-8")
    except urllib.error.HTTPError as error:
        detail = error.read().decode("utf-8", "replace")[:300]
        raise GateError(f"quota endpoint failed with {error.code}: {detail}") from None
    except urllib.error.URLError as error:
        raise GateError(f"quota endpoint is unreachable: {error.reason}") from None


def read_quota(secret, transport=None, timeout=30):
    active = urllib_quota_transport if transport is None else transport
    headers = {
        "Authorization": f"Bearer {export_key(secret)}",
        "Accept": "application/json",
        "User-Agent": USER_AGENT,
    }
    raw = active(QUOTA_URL, headers, timeout)
    try:
        document = json.loads(raw)
    except ValueError:
        raise GateError("the quota endpoint returned a non-JSON document") from None
    usage = document.get("usage")
    if not isinstance(usage, dict):
        raise GateError("the quota endpoint returned a document without usage")
    return {"captured_at": now_iso(), "usage": usage}


def quota_percentages(quota):
    percentages = {}
    usage = quota.get("usage") if isinstance(quota, dict) else None
    if not isinstance(usage, dict):
        return percentages
    for name, window in usage.items():
        if isinstance(window, dict) and isinstance(window.get("percent"), (int, float)):
            percentages[name] = float(window["percent"])
    return percentages


def quota_near_ceiling(quota, limit=QUOTA_NEAR_CEILING_PERCENT):
    usage = quota.get("usage") if isinstance(quota, dict) else None
    if not isinstance(usage, dict) or not usage:
        return True
    for name, window in usage.items():
        if not isinstance(window, dict):
            return True
        if window.get("status") not in (None, "ok"):
            return True
        percent = window.get("percent")
        if not isinstance(percent, (int, float)):
            return True
        if float(percent) >= limit:
            return True
    return False


def quota_delta(before, after):
    first = quota_percentages(before)
    second = quota_percentages(after)
    return {
        name: round(second[name] - first[name], 3)
        for name in sorted(set(first) & set(second))
    }


def port_is_open(port, host="127.0.0.1", timeout=1.0):
    try:
        with socket.create_connection((host, port), timeout=timeout):
            return True
    except OSError:
        return False


def health(url, timeout=5):
    request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            body = response.read().decode("utf-8", "replace")
    except (urllib.error.HTTPError, urllib.error.URLError, OSError) as error:
        raise GateError(f"{url} did not answer: {error}") from None
    try:
        document = json.loads(body)
    except ValueError:
        raise GateError(f"{url} did not return JSON") from None
    if document.get("status") != "ok":
        raise GateError(f"{url} did not report ok: {document}")
    return document


def dify_state_complete(path):
    location = Path(path)
    return (
        (location / "app-key").is_file()
        and (location / "stack.env").is_file()
        and (location / "app.json").is_file()
    )


def resolve_dify_state(given=None):
    candidates = []
    if given:
        candidates = [Path(given)]
    else:
        from_environment = os.environ.get("BENCH_DIFY_STATE_DIR")
        if from_environment:
            candidates = [Path(from_environment)]
        else:
            local = ADAPTERS["dify"] / ".state"
            if dify_state_complete(local):
                candidates = [local]
            else:
                workspace = REPO_ROOT.parent
                found = sorted(
                    workspace.glob("bench-*/bench/adapters/dify/.state/stack.env"),
                    key=lambda path: path.stat().st_mtime,
                    reverse=True,
                )
                candidates = [path.parent for path in found]
    for candidate in candidates:
        path = Path(candidate).expanduser()
        if dify_state_complete(path):
            return path.resolve()
    raise GateError(
        "Dify state not found; pass --dify-state-dir with the .state directory "
        "of the configured Dify stack"
    )


def typebot_state():
    path = ADAPTERS["typebot"] / ".state"
    if not (path / "config.json").is_file() or not (path / "api-token").is_file():
        raise GateError(
            f"Typebot state not found at {path}; link the configured .state of "
            "the Typebot stack at bench/adapters/typebot/.state"
        )
    return path


def preflight(
    dify_state_dir=None, quota_transport=None, moment=None, harnesses=HARNESSES
):
    selected = set(harnesses)
    secret = read_secret()
    install_secret_environment(secret)
    state = None
    if "dify" in selected:
        state = resolve_dify_state(dify_state_dir)
        health(DIFY_HEALTH)
    if "typebot" in selected:
        typebot_state()
        health(TYPEBOT_HEALTH)
    occupied = [port for port in POPH_PORTS if port_is_open(port)]
    if occupied:
        raise GateError(
            "the POP Harness ports are already in use: "
            + ", ".join(str(port) for port in occupied)
            + "; stop the old instance before the gate"
        )
    started = datetime.now(timezone.utc) if moment is None else moment
    inside = doubled_price_window(started)
    if inside is not None:
        raise GateError(
            "the gate would start inside a doubled-price window "
            f"({inside['start_hour_utc']:02d}:00-{inside['end_hour_utc']:02d}:00 UTC, "
            "Monday to Friday); wait for the window to close"
        )
    before = read_quota(secret, transport=quota_transport)
    if quota_near_ceiling(before):
        raise GateError(
            "the benchmark quota is near the ceiling: "
            + json.dumps(quota_percentages(before), sort_keys=True)
            + "; do not start the gate"
        )
    return {
        "secret": secret,
        "dify_state": str(state) if state is not None else None,
        "typebot_state": (
            str(ADAPTERS["typebot"] / ".state") if "typebot" in selected else None
        ),
        "quota_before": before,
        "started_at": started,
    }


def open_adapter_conversation(adapter, harness, case, out_dir, run, state):
    if harness == "dify":
        return adapter.open_conversation(case, out_dir, run=run, state_dir=state)
    return adapter.open_conversation(case, out_dir, run=run)


def validate_verdict_shape(verdict):
    problems = []
    if not isinstance(verdict, dict):
        return ["the verdict is not an object"]
    for name in VERDICT_FIELDS:
        if name not in verdict:
            problems.append(f"missing field: {name}")
    unknown = sorted(set(verdict) - set(VERDICT_FIELDS))
    if unknown:
        problems.append("unknown field(s): " + ", ".join(unknown))
    for name in ("case_id", "harness"):
        value = verdict.get(name)
        if not isinstance(value, str) or not value.strip():
            problems.append(f"{name} must be a non-empty string")
    if "run" in verdict:
        value = verdict["run"]
        if isinstance(value, bool) or not isinstance(value, int) or value < 1:
            problems.append("run must be a positive integer")
    for name in ("resolved", "correct"):
        if name in verdict and not isinstance(verdict[name], bool):
            problems.append(f"{name} must be a boolean")
    if "reason" in verdict:
        value = verdict["reason"]
        if not isinstance(value, str) or not value.strip():
            problems.append("reason must be a non-empty string")
    return problems


def checked_verdict(verdict, case_id, harness, run):
    problems = validate_verdict_shape(verdict)
    for name, expected in (("case_id", case_id), ("harness", harness), ("run", run)):
        if verdict.get(name) != expected:
            problems.append(f"{name} is {verdict.get(name)!r}, expected {expected!r}")
    if problems:
        raise GateError(
            f"judge verdict for {case_id}/{harness}/{run} is invalid: "
            + "; ".join(problems)
        )
    return {name: verdict[name] for name in VERDICT_FIELDS}


def judge_with_retry(module, transcript, attempts=3, pause=time.sleep):
    last = None
    for attempt in range(1, attempts + 1):
        try:
            return module.judge_transcript(transcript)
        except Exception as error:
            last = error
            if attempt < attempts:
                pause(attempt)
    raise GateError(f"the judge failed for {transcript.get('case_id')}: {last}")


def customer_message(customer, module, attempts=5, pause=time.sleep):
    last = None
    for attempt in range(1, attempts + 1):
        try:
            return customer.next_message(), attempt - 1
        except module.BenchApiError as error:
            last = error
            if attempt < attempts:
                pause(attempt * 2)
    raise GateError(
        f"the simulated customer failed for {customer.case.case_id}: {last}"
    )


def validate_export(out_dir, case_id, harness, run, schema):
    turn_path = Path(out_dir) / "turns.jsonl"
    conversation_path = Path(out_dir) / "conversations.jsonl"
    if not turn_path.is_file() or not conversation_path.is_file():
        raise GateError(f"{out_dir} has no turns.jsonl or conversations.jsonl")
    try:
        turns = [schema.validate_turn(record) for record in read_jsonl(turn_path)]
        conversations = [
            schema.validate_conversation(record)
            for record in read_jsonl(conversation_path)
        ]
    except schema.SchemaError as error:
        raise GateError(f"{out_dir}: {error}") from error
    if len(conversations) != 1:
        raise GateError(f"{conversation_path} holds {len(conversations)} conversations")
    conversation = conversations[0]
    expected = (case_id, harness, run)
    if (conversation["case_id"], conversation["harness"], conversation["run"]) != expected:
        raise GateError(f"{conversation_path} does not join on {expected}")
    if conversation["turns"] != len(turns):
        raise GateError(
            f"{conversation_path} counts {conversation['turns']} turns, "
            f"the file holds {len(turns)}"
        )
    for turn in turns:
        if (turn["case_id"], turn["harness"], turn["run"]) != expected:
            raise GateError(f"{turn_path} has a turn that does not join on {expected}")
        if turn["role"] != "assistant":
            raise GateError(f"{turn_path} has a {turn['role']!r} turn")
    total = sum(turn["wall_ms"] for turn in turns)
    if total != conversation["total_wall_ms"]:
        raise GateError(
            f"{conversation_path} totals {conversation['total_wall_ms']} ms, "
            f"the turns sum to {total} ms"
        )
    return turns, conversation


def offered_tools(turns):
    names = set()
    for turn in turns:
        names.update(turn["tools_offered"])
    return sorted(names)


def flatten_tool_calls(turns):
    calls = []
    for turn in turns:
        calls.extend(turn["tool_calls"])
    return calls


def case_models(turns):
    return sorted({turn["model"] for turn in turns})


def ended_with_terminal_tool(turns, terminal_tools):
    if not terminal_tools:
        return False
    return any(
        call["ok"] and call["name"] in terminal_tools
        for turn in turns
        for call in turn["tool_calls"]
    )


def conversation_left_agent(adapter, handle):
    ended = getattr(adapter, "conversation_ended", None)
    return bool(ended is not None and ended(handle))


def record_from_parts(
    case,
    harness,
    run,
    turns,
    conversation,
    verdict,
    transcript,
    end_reason,
    customer_turns,
    customer_retries,
    failure,
    secret,
    terminal_tools=(),
):
    valid_conversation = turns is not None and conversation is not None
    turn_records = turns if valid_conversation else []
    conducted = valid_conversation and (
        len(turn_records) > 1 or ended_with_terminal_tool(turn_records, terminal_tools)
    )
    valid = valid_conversation and verdict is not None
    reason = None
    if failure is not None:
        reason = failure
    elif valid and not conducted:
        reason = "single_assistant_turn"
    resolved = bool(valid and conducted and verdict["resolved"])
    correct = bool(valid and conducted and verdict["correct"])
    exclusion = case_exclusion(case, harness)
    models = case_models(turn_records) if turn_records else []
    return {
        "case_id": case["id"],
        "category": case.get("category"),
        "harness": harness,
        "run": run,
        "model": models[0] if len(models) == 1 else (models or None),
        "models": models,
        "turns": len(turn_records),
        "customer_turns": customer_turns,
        "customer_retries": customer_retries,
        "end_reason": end_reason,
        "tools_offered": offered_tools(turn_records),
        "tool_calls": flatten_tool_calls(turn_records),
        "turn_records": turn_records,
        "conversation": conversation if valid_conversation else None,
        "verdict": verdict,
        "transcript": transcript,
        "valid_conversation": valid_conversation,
        "valid": valid,
        "conducted": conducted,
        "resolved": resolved,
        "correct": correct,
        "failure": failure,
        "failure_reason": reason,
        "excluded": exclusion,
        "evaluated": exclusion is None,
    }


def run_conversation(
    modules,
    schema,
    case,
    harness,
    out_dir,
    run,
    state,
    secret,
    pause=time.sleep,
):
    out_dir = Path(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    for stale in ("failure.json",):
        target = out_dir / stale
        if target.exists():
            target.unlink()
    customer_module = modules["customer"]
    customer_case = customer_module.Case.from_dict(case)
    limit = case.get("max_turns")
    if isinstance(limit, bool) or not isinstance(limit, int) or limit < 1:
        limit = MAX_TURNS
    customer = customer_module.Customer(
        customer_case, harness=harness, run=run, max_turns=limit
    )
    adapter = modules[harness]
    handle = None
    turns = None
    conversation = None
    transcript = None
    verdict = None
    end_reason = None
    customer_turns = 0
    retries = 0
    failure = None
    started = time.monotonic()
    try:
        handle = open_adapter_conversation(adapter, harness, case, out_dir, run, state)
        while not customer.finished:
            message, attempts = customer_message(customer, customer_module, pause=pause)
            retries += attempts
            if message is None:
                break
            if not isinstance(message, str) or not message.strip():
                raise GateError(
                    f"the simulated customer produced an empty message for {case['id']}"
                )
            reply = adapter.send_message(handle, message)
            if conversation_left_agent(adapter, handle):
                end_reason = "transferred"
                break
            if not isinstance(reply, str) or not reply.strip():
                raise GateError(
                    f"{case['id']}/{harness}/{run} returned an empty reply"
                )
            customer.receive(reply)
        customer_turns = customer.turns_taken
        if end_reason is None:
            end_reason = customer.end_reason
        turns, conversation = adapter.close_conversation(handle)
        customer.save_transcript(out_dir / "transcript.json")
        transcript = customer.transcript()
    except Exception as error:
        customer_turns = customer.turns_taken
        end_reason = customer.end_reason
        failure = f"conversation_failed: {redact(error, secret)}"
    if failure is None:
        try:
            turns, conversation = validate_export(
                out_dir, case["id"], harness, run, schema
            )
        except Exception as error:
            failure = f"invalid_export: {redact(error, secret)}"
            turns = None
            conversation = None
    if failure is None:
        try:
            verdict = checked_verdict(
                judge_with_retry(modules["judge"], customer.transcript(), pause=pause),
                case["id"],
                harness,
                run,
            )
            write_json(out_dir / "verdict.json", verdict)
        except Exception as error:
            failure = f"judge_failed: {redact(error, secret)}"
    if transcript is None and (out_dir / "transcript.json").is_file():
        try:
            transcript = read_json(out_dir / "transcript.json")
        except GateError:
            transcript = None
    record = record_from_parts(
        case,
        harness,
        run,
        turns,
        conversation,
        verdict,
        transcript,
        end_reason,
        customer_turns,
        retries,
        failure,
        secret,
        terminal_tools=getattr(adapter, "TERMINAL_TOOLS", ()),
    )
    record["duration_ms"] = round((time.monotonic() - started) * 1000)
    if record["conversation"] is None:
        record["turn_records"] = []
    meta = {
        "case_id": case["id"],
        "category": case.get("category"),
        "harness": harness,
        "run": run,
        "end_reason": end_reason,
        "customer_turns": customer_turns,
        "customer_retries": retries,
        "valid_conversation": record["valid_conversation"],
        "valid": record["valid"],
        "conducted": record["conducted"],
        "resolved": record["resolved"],
        "correct": record["correct"],
        "failure": record["failure"],
        "failure_reason": record["failure_reason"],
        "excluded": record["excluded"],
        "evaluated": record["evaluated"],
        "model": record["model"],
        "turns": record["turns"],
        "duration_ms": record["duration_ms"],
        "saved_at": now_iso(),
    }
    write_json(out_dir / "meta.json", meta)
    if failure is not None and not record["valid_conversation"]:
        write_json(
            out_dir / "failure.json",
            {
                "case_id": case["id"],
                "harness": harness,
                "run": run,
                "failure": failure,
                "saved_at": now_iso(),
            },
        )
    check_no_secret(record, secret)
    return record


def check_no_secret(record, secret):
    if secret is None:
        return
    value = secret.reveal()
    if not value:
        return
    for name in ("transcript", "verdict", "failure", "conversation", "turn_records"):
        payload = record.get(name)
        if payload is not None and value in json.dumps(payload, ensure_ascii=False):
            raise GateError(f"the provider key appears in the {name} of a conversation")


def resume_conversation(modules, schema, case, harness, out_dir, run, secret):
    out_dir = Path(out_dir)
    meta_path = out_dir / "meta.json"
    needed = (
        meta_path,
        out_dir / "turns.jsonl",
        out_dir / "conversations.jsonl",
        out_dir / "transcript.json",
        out_dir / "verdict.json",
    )
    if not all(path.is_file() for path in needed):
        return None
    try:
        meta = read_json(meta_path)
    except GateError:
        return None
    identity = (case["id"], harness, run)
    if (meta.get("case_id"), meta.get("harness"), meta.get("run")) != identity:
        return None
    if not meta.get("valid") or meta.get("failure"):
        return None
    try:
        turns, conversation = validate_export(
            out_dir, case["id"], harness, run, schema
        )
        transcript = read_json(out_dir / "transcript.json")
        verdict = checked_verdict(
            read_json(out_dir / "verdict.json"), case["id"], harness, run
        )
    except GateError:
        return None
    record = record_from_parts(
        case,
        harness,
        run,
        turns,
        conversation,
        verdict,
        transcript,
        meta.get("end_reason"),
        meta.get("customer_turns", 0),
        meta.get("customer_retries", 0),
        None,
        secret,
        terminal_tools=getattr(modules[harness], "TERMINAL_TOOLS", ()),
    )
    record["duration_ms"] = meta.get("duration_ms", 0)
    record["resumed"] = True
    check_no_secret(record, secret)
    return record


def mean(values):
    values = list(values)
    if not values:
        return None
    return statistics.mean(values)


def median(values):
    values = list(values)
    if not values:
        return 0.0
    return statistics.median(values)


def resolved_only_metrics(records, harness):
    selected = [
        record
        for record in records
        if record["harness"] == harness
        and record["evaluated"]
        and record["resolved"]
    ]
    if not selected:
        return {
            "conversations": 0,
            "mean_wall_ms": None,
            "mean_input_tokens": None,
            "mean_output_tokens": None,
            "mean_total_tokens": None,
            "total_wall_ms": 0,
            "total_input_tokens": 0,
            "total_output_tokens": 0,
        }
    walls = [record["conversation"]["total_wall_ms"] for record in selected]
    inputs = [record["conversation"]["total_input_tokens"] for record in selected]
    outputs = [record["conversation"]["total_output_tokens"] for record in selected]
    totals = [first + second for first, second in zip(inputs, outputs)]
    return {
        "conversations": len(selected),
        "mean_wall_ms": round(statistics.mean(walls), 3),
        "mean_input_tokens": round(statistics.mean(inputs), 3),
        "mean_output_tokens": round(statistics.mean(outputs), 3),
        "mean_total_tokens": round(statistics.mean(totals), 3),
        "total_wall_ms": sum(walls),
        "total_input_tokens": sum(inputs),
        "total_output_tokens": sum(outputs),
    }


def total_cost_metrics(records, harness):
    selected = [
        record
        for record in records
        if record["harness"] == harness
        and record["evaluated"]
        and record["conversation"] is not None
    ]
    resolved = sum(1 for record in selected if record["resolved"])
    walls = [record["conversation"]["total_wall_ms"] for record in selected]
    inputs = [record["conversation"]["total_input_tokens"] for record in selected]
    outputs = [record["conversation"]["total_output_tokens"] for record in selected]
    total_wall = sum(walls)
    total_input = sum(inputs)
    total_output = sum(outputs)
    return {
        "conversations": len(selected),
        "resolved": resolved,
        "total_wall_ms": total_wall,
        "total_input_tokens": total_input,
        "total_output_tokens": total_output,
        "wall_ms_per_resolved": round(total_wall / resolved, 3) if resolved else None,
        "input_tokens_per_resolved": (
            round(total_input / resolved, 3) if resolved else None
        ),
        "output_tokens_per_resolved": (
            round(total_output / resolved, 3) if resolved else None
        ),
        "total_tokens_per_resolved": (
            round((total_input + total_output) / resolved, 3) if resolved else None
        ),
    }


def variance_table(records, harness, runs):
    active = [
        record
        for record in records
        if record["harness"] == harness
        and record["evaluated"]
        and record["conversation"] is not None
    ]
    by_case = defaultdict(dict)
    for record in active:
        by_case[record["case_id"]][record["run"]] = record
    rows = []
    maximum = max((record["turns"] for record in active), default=0)
    for turn_index in range(1, maximum + 1):
        wall_stdevs = []
        input_stdevs = []
        output_stdevs = []
        total_stdevs = []
        wall_values = []
        input_values = []
        output_values = []
        total_values = []
        cases_included = 0
        for run_map in by_case.values():
            if len(run_map) != runs:
                continue
            if not all(len(record["turn_records"]) >= turn_index for record in run_map.values()):
                continue
            cases_included += 1
            walls = [
                run_map[run]["turn_records"][turn_index - 1]["wall_ms"]
                for run in sorted(run_map)
            ]
            inputs = [
                run_map[run]["turn_records"][turn_index - 1]["input_tokens"]
                for run in sorted(run_map)
            ]
            outputs = [
                run_map[run]["turn_records"][turn_index - 1]["output_tokens"]
                for run in sorted(run_map)
            ]
            totals = [first + second for first, second in zip(inputs, outputs)]
            wall_values.extend(walls)
            input_values.extend(inputs)
            output_values.extend(outputs)
            total_values.extend(totals)
            if len(walls) >= 2:
                wall_stdevs.append(statistics.stdev(walls))
                input_stdevs.append(statistics.stdev(inputs))
                output_stdevs.append(statistics.stdev(outputs))
                total_stdevs.append(statistics.stdev(totals))
        if not wall_values:
            continue
        rows.append(
            {
                "turn": turn_index,
                "cases": cases_included,
                "stdev_cases": len(wall_stdevs),
                "values": len(wall_values),
                "mean_wall_ms": round(statistics.mean(wall_values), 3),
                "within_case_stdev_wall_ms": (
                    round(statistics.mean(wall_stdevs), 3) if wall_stdevs else None
                ),
                "mean_input_tokens": round(statistics.mean(input_values), 3),
                "within_case_stdev_input_tokens": (
                    round(statistics.mean(input_stdevs), 3) if input_stdevs else None
                ),
                "mean_output_tokens": round(statistics.mean(output_values), 3),
                "within_case_stdev_output_tokens": (
                    round(statistics.mean(output_stdevs), 3) if output_stdevs else None
                ),
                "mean_total_tokens": round(statistics.mean(total_values), 3),
                "within_case_stdev_total_tokens": (
                    round(statistics.mean(total_stdevs), 3) if total_stdevs else None
                ),
            }
        )
    return {
        "runs": runs,
        "definition": (
            "Per turn number, the within-case standard deviation across the runs, "
            "averaged over the cases that reached that turn in every run."
        ),
        "turns": rows,
    }


def harness_summary(records, cases, harness, runs):
    per_run = []
    for run in range(1, runs + 1):
        entries = {
            record["case_id"]: record
            for record in records
            if record["harness"] == harness and record["run"] == run
        }
        evaluated_cases = [
            case for case in cases if case_exclusion(case, harness) is None
        ]
        valid = sum(
            1 for case in cases if entries.get(case["id"], {}).get("valid")
        )
        resolved = sum(
            1
            for case in evaluated_cases
            if entries.get(case["id"], {}).get("resolved")
        )
        correct = sum(
            1
            for case in evaluated_cases
            if entries.get(case["id"], {}).get("correct")
        )
        single_turn = [
            case["id"]
            for case in evaluated_cases
            if entries.get(case["id"], {}).get("valid")
            and not entries[case["id"]].get("conducted")
        ]
        failures = [
            {
                "case_id": case["id"],
                "reason": entries.get(case["id"], {}).get("failure_reason")
                or "missing_conversation",
            }
            for case in cases
            if not entries.get(case["id"], {}).get("valid")
        ]
        per_run.append(
            {
                "run": run,
                "cases": len(cases),
                "evaluated": len(evaluated_cases),
                "attempted": len(entries),
                "valid": valid,
                "resolved": resolved,
                "correct": correct,
                "single_turn": len(single_turn),
                "failed": len(failures),
                "resolution_rate": (
                    round(resolved / len(evaluated_cases), 6)
                    if evaluated_cases
                    else 0.0
                ),
                "correct_rate": (
                    round(correct / len(evaluated_cases), 6)
                    if evaluated_cases
                    else 0.0
                ),
                "complete": valid == len(cases),
                "single_turn_cases": single_turn,
                "failures": failures,
            }
        )
    evaluated = sum(entry["evaluated"] for entry in per_run)
    resolved_total = sum(entry["resolved"] for entry in per_run)
    correct_total = sum(entry["correct"] for entry in per_run)
    valid_total = sum(entry["valid"] for entry in per_run)
    single_turn_total = sum(entry["single_turn"] for entry in per_run)
    failures = [
        {"run": entry["run"], **failure}
        for entry in per_run
        for failure in entry["failures"]
    ]
    not_comparable = [
        {"case_id": case["id"], "reason": case_exclusion(case, harness)}
        for case in cases
        if case_exclusion(case, harness) is not None
    ]
    end_reasons = Counter(
        record["end_reason"]
        for record in records
        if record["harness"] == harness and record["end_reason"] in END_REASONS
    )
    models = sorted(
        {
            model
            for record in records
            if record["harness"] == harness
            for model in record.get("models") or []
        }
    )
    return {
        "label": HARNESS_LABELS[harness],
        "runs": runs,
        "cases": len(cases),
        "conversations": valid_total,
        "evaluated_conversations": evaluated,
        "median_resolution_rate": round(
            median([entry["resolution_rate"] for entry in per_run]), 6
        ),
        "median_correct_rate": round(
            median([entry["correct_rate"] for entry in per_run]), 6
        ),
        "resolution_rate_overall": (
            round(resolved_total / evaluated, 6) if evaluated else 0.0
        ),
        "correct_rate_overall": (
            round(correct_total / evaluated, 6) if evaluated else 0.0
        ),
        "resolved": resolved_total,
        "correct": correct_total,
        "single_turn": single_turn_total,
        "complete": valid_total == len(cases) * runs,
        "per_run": per_run,
        "failures": failures,
        "not_comparable": not_comparable,
        "end_reasons": {
            name: end_reasons.get(name, 0) for name in END_REASONS
        },
        "models": models,
        "resolved_only": resolved_only_metrics(records, harness),
        "total_cost_to_resolve_all": total_cost_metrics(records, harness),
        "variance": variance_table(records, harness, runs),
    }


def gate_decision(summaries, runs, complete, window_valid, scope_complete=True):
    below = []
    for harness in HARNESSES:
        if harness not in summaries:
            continue
        rate = summaries[harness]["median_resolution_rate"]
        if rate + 1e-9 < GATE_THRESHOLD:
            below.append(
                {
                    "harness": harness,
                    "median_resolution_rate": rate,
                    "per_run_resolution_rates": [
                        entry["resolution_rate"]
                        for entry in summaries[harness]["per_run"]
                    ],
                }
            )
    passed = bool(scope_complete and complete and window_valid and not below)
    if not scope_complete:
        decision = "partial"
    elif not complete:
        decision = "incomplete"
    elif not window_valid:
        decision = "invalid_window"
    elif below:
        decision = "failed"
    else:
        decision = "passed"
    rates = {
        harness: summaries[harness]["median_resolution_rate"]
        for harness in summaries
    }
    correct = {
        harness: summaries[harness]["median_correct_rate"]
        for harness in summaries
    }
    if decision == "passed":
        summary = (
            "PASSED: median resolution "
            + ", ".join(
                f"{HARNESS_LABELS[harness]} {rates[harness] * 100:.1f}%"
                for harness in summaries
            )
            + f" (threshold {GATE_THRESHOLD * 100:.0f}%); median correct "
            + ", ".join(
                f"{HARNESS_LABELS[harness]} {correct[harness] * 100:.1f}%"
                for harness in summaries
            )
            + "; BENCH-11 may run."
        )
    elif decision == "failed":
        summary = (
            "FAILED: median resolution below "
            f"{GATE_THRESHOLD * 100:.0f}% for "
            + ", ".join(
                f"{HARNESS_LABELS[item['harness']]} "
                f"{item['median_resolution_rate'] * 100:.1f}%"
                for item in below
            )
            + " ("
            + ", ".join(
                f"{HARNESS_LABELS[harness]} {rates[harness] * 100:.1f}%"
                for harness in summaries
            )
            + "); BENCH-11 is blocked."
        )
    elif decision == "partial":
        summary = "PARTIAL: the run did not cover the full 30 cases, 3 runs and 3 harnesses; BENCH-11 is blocked."
    elif decision == "invalid_window":
        summary = "INVALID WINDOW: the round was not entirely outside the doubled-price windows; BENCH-11 is blocked."
    else:
        summary = (
            "INCOMPLETE: the run did not produce all conversations with a verdict; "
            "BENCH-11 is blocked."
        )
    return {
        "metric": "median resolution rate over the runs of the subset",
        "threshold": GATE_THRESHOLD,
        "passed": passed,
        "decision": decision,
        "summary": summary,
        "complete": complete,
        "scope_complete": scope_complete,
        "window_valid": window_valid,
        "runs": runs,
        "below_threshold": below,
        "harnesses": {
            harness: {
                "median_resolution_rate": summaries[harness]["median_resolution_rate"],
                "median_correct_rate": summaries[harness]["median_correct_rate"],
                "resolution_rate_overall": summaries[harness]["resolution_rate_overall"],
                "correct_rate_overall": summaries[harness]["correct_rate_overall"],
                "per_run": summaries[harness]["per_run"],
            }
            for harness in summaries
        },
        "blocked_task": None if passed else "BENCH-11",
        "single_turn_total": sum(
            summaries[harness]["single_turn"] for harness in summaries
        ),
        "failure_total": sum(
            len(summaries[harness]["failures"]) for harness in summaries
        ),
    }


def conversation_index(records):
    rows = []
    for record in records:
        conversation = record["conversation"]
        rows.append(
            {
                "case_id": record["case_id"],
                "category": record["category"],
                "harness": record["harness"],
                "run": record["run"],
                "model": record["model"],
                "turns": record["turns"],
                "customer_turns": record["customer_turns"],
                "end_reason": record["end_reason"],
                "valid": record["valid"],
                "conducted": record["conducted"],
                "resolved": record["resolved"],
                "correct": record["correct"],
                "excluded": record["excluded"],
                "evaluated": record["evaluated"],
                "failure_reason": record["failure_reason"],
                "total_wall_ms": (
                    conversation["total_wall_ms"] if conversation is not None else None
                ),
                "total_input_tokens": (
                    conversation["total_input_tokens"]
                    if conversation is not None
                    else None
                ),
                "total_output_tokens": (
                    conversation["total_output_tokens"]
                    if conversation is not None
                    else None
                ),
                "duration_ms": record.get("duration_ms"),
            }
        )
    return sorted(
        rows,
        key=lambda row: (
            HARNESS_ORDER.get(row["harness"], 99),
            row["run"],
            row["case_id"],
        ),
    )


def write_dataset(out, records, cases, harnesses, runs, subset_path, started, finished, complete):
    gate_dir = Path(out) / "gate"
    gate_dir.mkdir(parents=True, exist_ok=True)
    ordered = sorted(
        records,
        key=lambda record: (
            HARNESS_ORDER.get(record["harness"], 99),
            record["run"],
            record["case_id"],
        ),
    )
    turns = []
    conversations = []
    verdicts = []
    transcripts = []
    failures = []
    for record in ordered:
        for turn in record["turn_records"]:
            turns.append(turn)
        if record["conversation"] is not None:
            conversations.append(record["conversation"])
        if record["verdict"] is not None:
            verdicts.append(record["verdict"])
        if record["transcript"] is not None:
            transcripts.append(record["transcript"])
        if not record["valid"] or not record["conducted"]:
            failures.append(
                {
                    "case_id": record["case_id"],
                    "harness": record["harness"],
                    "run": record["run"],
                    "turns": record["turns"],
                    "end_reason": record["end_reason"],
                    "valid": record["valid"],
                    "conducted": record["conducted"],
                    "reason": record["failure_reason"],
                }
            )
    index = conversation_index(ordered)
    write_jsonl(gate_dir / "turns.jsonl", turns)
    write_jsonl(gate_dir / "conversations.jsonl", conversations)
    write_jsonl(gate_dir / "verdicts.jsonl", verdicts)
    write_jsonl(gate_dir / "transcripts.jsonl", transcripts)
    write_jsonl(gate_dir / "issues.jsonl", failures)
    write_jsonl(gate_dir / "conversations-index.jsonl", index)
    write_json(
        gate_dir / "manifest.json",
        {
            "task": "BENCH-10",
            "kind": "resolution_gate",
            "subset": display_path(subset_path),
            "subset_sha256": hashlib.sha256(
                Path(subset_path).read_bytes()
            ).hexdigest(),
            "cases": [case["id"] for case in cases],
            "case_count": len(cases),
            "runs": runs,
            "harnesses": list(harnesses),
            "started_at": now_iso(started),
            "finished_at": now_iso(finished),
            "conversations_expected": len(cases) * len(harnesses) * runs,
            "conversations_recorded": len(records),
            "turns": len(turns),
            "conversations": len(conversations),
            "verdicts": len(verdicts),
            "transcripts": len(transcripts),
            "issues": len(failures),
            "complete": complete,
        },
    )
    return {
        "directory": "gate",
        "turns": "gate/turns.jsonl",
        "conversations": "gate/conversations.jsonl",
        "conversations_index": "gate/conversations-index.jsonl",
        "verdicts": "gate/verdicts.jsonl",
        "transcripts": "gate/transcripts.jsonl",
        "issues": "gate/issues.jsonl",
        "manifest": "gate/manifest.json",
        "conversation_directories": "gate/<harness>/<case_id>/run-<run>/",
    }


def build_result(
    records,
    cases,
    harnesses,
    runs,
    subset_path,
    started,
    finished,
    quota_before,
    quota_after,
    complete,
    error,
    out,
    scope_complete=True,
):
    summaries = {
        harness: harness_summary(records, cases, harness, runs)
        for harness in harnesses
        if harness in HARNESSES
    }
    window = price_window(started, finished)
    gate = gate_decision(summaries, runs, complete, window["valid"], scope_complete)
    dataset = write_dataset(
        out, records, cases, harnesses, runs, subset_path, started, finished, complete
    )
    expected = len(cases) * len(harnesses) * runs
    models = {
        harness: sorted(
            {
                model
                for record in records
                if record["harness"] == harness
                for model in record.get("models") or []
            }
        )
        for harness in harnesses
    }
    quota = {
        "endpoint": QUOTA_URL,
        "before": quota_before,
        "after": quota_after,
        "near_ceiling_limit_percent": QUOTA_NEAR_CEILING_PERCENT,
        "near_ceiling": quota_near_ceiling(quota_before)
        or (
            False
            if isinstance(quota_after, dict) and "usage" not in quota_after
            else quota_near_ceiling(quota_after)
        ),
        "delta_percent": quota_delta(quota_before, quota_after),
    }
    result = {
        "task": "BENCH-10",
        "kind": "resolution_gate",
        "in_full_round": False,
        "generated_at": now_iso(),
        "duration_seconds": round((finished - started).total_seconds(), 3),
        "subset": {
            "path": display_path(subset_path),
            "sha256": hashlib.sha256(Path(subset_path).read_bytes()).hexdigest(),
            "case_count": len(cases),
            "runs": runs,
            "harnesses": list(harnesses),
            "expected_conversations": expected,
        },
        "window": window,
        "quota": quota,
        "gate": gate,
        "harnesses": summaries,
        "conversations": conversation_index(records),
        "dataset": {
            **dataset,
            "conversations_expected": expected,
            "conversations_recorded": len(records),
            "complete": complete,
        },
        "models": models,
        "errors": [error] if error else [],
    }
    return result


def print_progress(record):
    verdict = record["verdict"]
    resolved = "resolved" if record["resolved"] else "not-resolved"
    if verdict is None:
        verdict_text = "no-verdict"
    else:
        verdict_text = resolved
    print(
        f"run_gate: {record['case_id']}/{record['harness']}/run-{record['run']} "
        f"turns={record['turns']} end={record['end_reason']} "
        f"valid={record['valid']} conducted={record['conducted']} "
        f"verdict={verdict_text} reason={record['failure_reason'] or 'none'}",
        flush=True,
    )


def run_gate(
    out,
    runs=3,
    subset_path=SUBSET_FILE,
    only=None,
    limit=None,
    harnesses=HARNESSES,
    resume=False,
    dify_state_dir=None,
    quota_transport=None,
    pause=time.sleep,
):
    out = Path(out).expanduser().resolve()
    out.mkdir(parents=True, exist_ok=True)
    if runs < 1:
        raise GateError("--runs must be at least 1")
    selected_harnesses = tuple(
        harness for harness in HARNESSES if harness in set(harnesses)
    )
    if not selected_harnesses:
        raise GateError("no harness selected")
    cases = load_subset(subset_path)
    if only:
        wanted = {name.strip() for name in only.split(",") if name.strip()}
        cases = [case for case in cases if case["id"] in wanted]
        if not cases:
            raise GateError("--only selected none of the subset cases")
    if limit is not None:
        if limit < 1:
            raise GateError("--limit must be at least 1")
        cases = cases[:limit]
    prepared = preflight(
        dify_state_dir=dify_state_dir,
        quota_transport=quota_transport,
        harnesses=selected_harnesses,
    )
    secret = prepared["secret"]
    modules = load_benchmark_modules()
    schema = load_schema()
    started = prepared["started_at"]
    print(
        "run_gate: starting gate with "
        f"{len(cases)} case(s), {len(selected_harnesses)} harness(es), "
        f"{runs} run(s) at {now_iso(started)}",
        flush=True,
    )
    records = []
    failure_streak = 0
    error = None
    try:
        modules["pop-harness"].runtime_for(
            modules["pop-harness"].resolve_options({})
        )
        for run in range(1, runs + 1):
            for harness in selected_harnesses:
                for case in cases:
                    out_dir = out / "gate" / harness / case["id"] / f"run-{run}"
                    record = None
                    if resume:
                        record = resume_conversation(
                            modules, schema, case, harness, out_dir, run, secret
                        )
                        if record is not None:
                            record["resumed"] = True
                    if record is None:
                        record = run_conversation(
                            modules,
                            schema,
                            case,
                            harness,
                            out_dir,
                            run,
                            prepared["dify_state"],
                            secret,
                            pause=pause,
                        )
                        if (
                            not record["valid"]
                            and record["failure"]
                            and record["failure"].startswith(
                                ("conversation_failed", "invalid_export")
                            )
                        ):
                            print(
                                f"run_gate: retrying {case['id']}/{harness}/run-{run} "
                                "after a conversation failure",
                                flush=True,
                            )
                            record = run_conversation(
                                modules,
                                schema,
                                case,
                                harness,
                                out_dir,
                                run,
                                prepared["dify_state"],
                                secret,
                                pause=pause,
                            )
                    records.append(record)
                    print_progress(record)
                    if not record["valid"]:
                        failure_streak += 1
                    else:
                        failure_streak = 0
                    if failure_streak >= 5:
                        raise GateError(
                            "aborting after five consecutive conversation failures; "
                            "the last one was "
                            + str(record["failure_reason"])
                        )
    except GateError as caught:
        error = redact(caught, secret)
    except Exception as caught:
        error = redact(caught, secret)
    finally:
        modules["pop-harness"].stop_runtime()
        finished = datetime.now(timezone.utc)
    quota_after = None
    try:
        quota_after = read_quota(secret, transport=quota_transport)
    except GateError as caught:
        quota_after = {"captured_at": now_iso(), "error": redact(caught, secret)}
    complete = (
        error is None
        and len(records) == len(cases) * len(selected_harnesses) * runs
        and all(record["valid"] for record in records)
    )
    scope_complete = (
        len(cases) == 30
        and set(selected_harnesses) == set(HARNESSES)
        and runs == 3
    )
    result = build_result(
        records,
        cases,
        selected_harnesses,
        runs,
        subset_path,
        started,
        finished,
        prepared["quota_before"],
        quota_after,
        complete,
        error,
        out,
        scope_complete,
    )
    write_json(out / "gate-result.json", result)
    return result


def build_parser():
    parser = argparse.ArgumentParser(
        prog="run_gate.py",
        description=(
            "Run the benchmark resolution gate: 30 cases, 3 runs, 3 harnesses."
        ),
    )
    parser.add_argument(
        "--out",
        required=True,
        help="directory that receives the gate artifacts and gate-result.json",
    )
    parser.add_argument(
        "--runs", type=int, default=3, help="number of runs of the subset (default: 3)"
    )
    parser.add_argument(
        "--subset",
        default=str(SUBSET_FILE),
        help="JSON list of case ids (default: bench/cases/subset-30.json)",
    )
    parser.add_argument(
        "--only",
        help="comma-separated case ids to run from the subset, for a partial gate",
    )
    parser.add_argument(
        "--limit", type=int, help="first N cases of the subset, for a partial gate"
    )
    parser.add_argument(
        "--harness",
        action="append",
        choices=HARNESSES,
        dest="harnesses",
        help="harness to run; repeat it; defaults to all three",
    )
    parser.add_argument(
        "--resume",
        action="store_true",
        help="reuse the conversations already complete under --out",
    )
    parser.add_argument(
        "--dify-state-dir",
        help="the configured Dify .state directory; defaults to the local one or the newest sibling stack",
    )
    return parser


def main(argv=None):
    parser = build_parser()
    arguments = parser.parse_args(argv)
    try:
        result = run_gate(
            arguments.out,
            runs=arguments.runs,
            subset_path=Path(arguments.subset),
            only=arguments.only,
            limit=arguments.limit,
            harnesses=tuple(arguments.harnesses or HARNESSES),
            resume=arguments.resume,
            dify_state_dir=arguments.dify_state_dir,
        )
    except GateError as error:
        print(f"run_gate: {error}", file=sys.stderr)
        return 1
    gate = result["gate"]
    print(f"run_gate: {gate['summary']}", flush=True)
    print(f"run_gate: window {result['window']['note']}", flush=True)
    print(
        "run_gate: quota before "
        + json.dumps(quota_percentages(result["quota"]["before"]), sort_keys=True)
        + " after "
        + json.dumps(
            quota_percentages(result["quota"]["after"]),
            sort_keys=True,
        ),
        flush=True,
    )
    print(f"run_gate: wrote {Path(arguments.out).resolve() / 'gate-result.json'}")
    return 0 if gate["decision"] in ("passed", "failed") else 2


if __name__ == "__main__":
    sys.exit(main())
