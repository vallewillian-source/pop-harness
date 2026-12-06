"""Run the benchmark smoke: three cases on the three harnesses.

The smoke is the proof that the three adapters talk to the same model endpoint,
offer the same tools and publish comparable per-turn records. It is not a
measurement round: the records it writes are smoke records and never enter the
final benchmark dataset.

One conversation is one case on one harness, driven by the simulated customer of
``bench/customer/customer.py``: the customer writes the first message, the
adapter sends it and returns the reply, the customer reads the reply and writes
the next message, and the loop stops when the customer signals the end
(BENCH-18) or the case turn cap is reached. The same loop runs on the three
harnesses.

For every conversation the adapter writes ``turns.jsonl`` and
``conversations.jsonl`` in the BENCH-02 schema, the customer writes its
``transcript.json`` and the judge returns one verdict. The runner validates the
records it reads from disk, joins them on ``(case_id, harness, run)`` and writes
``result.json`` with the side-by-side model, endpoint, tools, turn counts,
tokens, client and engine clocks, end reasons and verdicts.

The runner only calls the adapters, the customer, the judge and the mock API of
the benchmark; it rewrites none of them. The provider key is read by those
modules from the environment or from ``~/.secrets/opencode-go-bench`` and is
never printed, logged or written here.
"""

import argparse
import importlib.util
import json
import os
import re
import sys
import time
from datetime import datetime, timezone
from pathlib import Path

SMOKE_DIR = Path(__file__).resolve().parent
BENCH_DIR = SMOKE_DIR.parent
REPO_ROOT = BENCH_DIR.parent
CASES_FILE = BENCH_DIR / "cases" / "cases.jsonl"
TOOLS_FILE = BENCH_DIR / "mock-api" / "tools.json"
SELECTION_FILE = SMOKE_DIR / "cases.txt"
MEASURE_DIR = BENCH_DIR / "measure"
CUSTOMER_FILE = BENCH_DIR / "customer" / "customer.py"
JUDGE_FILE = BENCH_DIR / "judge" / "judge.py"
ADAPTERS = {
    "pop-harness": BENCH_DIR / "adapters" / "poph",
    "dify": BENCH_DIR / "adapters" / "dify",
    "typebot": BENCH_DIR / "adapters" / "typebot",
}
HARNESSES = ("pop-harness", "dify", "typebot")
EXPECTED_MODEL = "deepseek-v4.1-flash"
EXPECTED_TEMPERATURE = 0
EXPECTED_ENDPOINT = "https://opencode.ai/inference/go/openai/v1"
REQUIRED_CATEGORIES = ("order_lookup", "exchange", "scheduling")
END_REASONS = ("signal", "turn_cap")
VERDICT_FIELDS = ("case_id", "harness", "run", "resolved", "correct", "reason")
SECRET_FILE = Path.home() / ".secrets" / "opencode-go-bench"
EXPECTED_TURNS = len(HARNESSES) * len(REQUIRED_CATEGORIES)
NATIVE_TOOL_CALLS = {
    "pop-harness": True,
    "dify": True,
    "typebot": True,
}


class SmokeError(Exception):
    """The smoke cannot run or its records are not comparable."""


def now_iso():
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def read_text(path):
    try:
        return Path(path).read_text(encoding="utf-8")
    except OSError as error:
        raise SmokeError(f"cannot read {path}: {error}") from error


def read_json(path):
    try:
        return json.loads(read_text(path))
    except json.JSONDecodeError as error:
        raise SmokeError(f"{path} is not valid JSON: {error}") from error


def read_jsonl(path):
    records = []
    for number, line in enumerate(read_text(path).splitlines(), start=1):
        line = line.strip()
        if not line:
            continue
        try:
            records.append(json.loads(line))
        except json.JSONDecodeError as error:
            raise SmokeError(f"{path}: line {number} is not valid JSON: {error}") from error
    return records


def load_case_records(path=CASES_FILE):
    records = {}
    for entry in read_jsonl(path):
        case_id = entry.get("id")
        if isinstance(case_id, str) and case_id.strip():
            records[case_id] = entry
    return records


def read_tool_names(path=TOOLS_FILE):
    document = read_json(path)
    tools = document.get("tools")
    if not isinstance(tools, list) or not tools:
        raise SmokeError(f"{path}: expected a non-empty tools list")
    names = []
    for tool in tools:
        function = tool.get("function") if isinstance(tool, dict) else None
        name = function.get("name") if isinstance(function, dict) else None
        if not isinstance(name, str) or not name.strip():
            raise SmokeError(f"{path}: a tool has no function name")
        names.append(name)
    return names


def parse_selection(text):
    chosen = []
    for number, raw in enumerate(text.splitlines(), start=1):
        line = raw.strip()
        if not line:
            continue
        parts = line.split(None, 2)
        if len(parts) != 3:
            raise SmokeError(
                f"selection line {number} needs case_id, category and reason"
            )
        case_id, category, reason = parts
        if not reason.strip():
            raise SmokeError(f"selection line {number} has no reason")
        chosen.append(
            {"case_id": case_id, "category": category, "reason": reason.strip()}
        )
    if len(chosen) != len(REQUIRED_CATEGORIES):
        raise SmokeError(
            f"the selection needs {len(REQUIRED_CATEGORIES)} cases, got {len(chosen)}"
        )
    categories = [entry["category"] for entry in chosen]
    if categories != list(REQUIRED_CATEGORIES):
        raise SmokeError(
            "the selection must be one case of "
            + ", ".join(REQUIRED_CATEGORIES)
            + f" in that order, got {categories}"
        )
    identifiers = [entry["case_id"] for entry in chosen]
    if len(set(identifiers)) != len(identifiers):
        raise SmokeError("the selection repeats a case id")
    return chosen


def select_cases(selection, records):
    selected = []
    for entry in selection:
        record = records.get(entry["case_id"])
        if record is None:
            raise SmokeError(f"case {entry['case_id']} is not in {CASES_FILE.name}")
        if record.get("category") != entry["category"]:
            raise SmokeError(
                f"case {entry['case_id']} is {record.get('category')!r}, "
                f"not {entry['category']!r}"
            )
        limit = record.get("max_turns")
        if not isinstance(limit, int) or isinstance(limit, bool) or limit < 2:
            raise SmokeError(f"case {entry['case_id']} cannot hold more than one turn")
        selected.append({**entry, "record": record})
    return selected


def load_module(name, path):
    if name in sys.modules:
        return sys.modules[name]
    location = Path(path)
    if not location.is_file():
        raise SmokeError(f"module not found: {location}")
    spec = importlib.util.spec_from_file_location(name, location)
    if spec is None or spec.loader is None:
        raise SmokeError(f"cannot load module from {location}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


def load_benchmark_modules():
    return {
        "customer": load_module("bench09_customer", CUSTOMER_FILE),
        "judge": load_module("bench09_judge", JUDGE_FILE),
        "pop-harness": load_module(
            "bench09_poph_run_case", ADAPTERS["pop-harness"] / "run_case.py"
        ),
        "dify": load_module("bench09_dify", ADAPTERS["dify"] / "bench_dify.py"),
        "typebot": load_module(
            "bench09_typebot_run_case", ADAPTERS["typebot"] / "run_case.py"
        ),
    }


def load_schema():
    if str(MEASURE_DIR) not in sys.path:
        sys.path.insert(0, str(MEASURE_DIR))
    import schema

    return schema


def dify_state_complete(path):
    location = Path(path)
    return (location / "app-key").is_file() and (location / "stack.env").is_file()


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
    raise SmokeError(
        "Dify state not found; pass --dify-state-dir with the .state directory "
        "of the configured Dify stack (it needs app-key and stack.env)"
    )


def typebot_state():
    path = ADAPTERS["typebot"] / ".state"
    if not (path / "config.json").is_file():
        raise SmokeError(
            f"Typebot state not found at {path}; link the configured .state of the "
            "Typebot stack at bench/adapters/typebot/.state"
        )
    return path


def poph_endpoint(path=ADAPTERS["pop-harness"] / "poph-bench.toml"):
    try:
        import tomllib
    except ModuleNotFoundError:
        raise SmokeError("the POP Harness endpoint needs Python 3.11 or newer")
    try:
        document = tomllib.loads(read_text(path))
    except tomllib.TOMLDecodeError as error:
        raise SmokeError(f"{path} is not valid TOML: {error}") from error
    llm = document.get("llm") if isinstance(document, dict) else None
    if not isinstance(llm, dict):
        raise SmokeError(f"{path}: the [llm] table is missing")
    return {
        "endpoint": llm.get("url_base"),
        "model": llm.get("model"),
        "temperature": llm.get("temperature"),
        "source": str(path.relative_to(REPO_ROOT)),
    }


def find_openai_options(node):
    if isinstance(node, dict):
        if node.get("type") == "openai" and isinstance(node.get("options"), dict):
            return node["options"]
        for value in node.values():
            found = find_openai_options(value)
            if found is not None:
                return found
    elif isinstance(node, list):
        for value in node:
            found = find_openai_options(value)
            if found is not None:
                return found
    return None


def typebot_endpoint(state_dir=None):
    state = Path(state_dir) if state_dir else typebot_state()
    config = read_json(state / "config.json")
    bot_path = ADAPTERS["typebot"] / "bot.json"
    options = find_openai_options(read_json(bot_path))
    if not isinstance(options, dict):
        raise SmokeError(f"{bot_path}: the OpenAI block is missing")
    return {
        "endpoint": config.get("model_base_url"),
        "model": options.get("model") or config.get("model"),
        "temperature": options.get("temperature"),
        "source": "the stack state config.json and the bot.json OpenAI block",
    }


def read_dify_endpoint(module, state_dir):
    state = module.read_state(Path(state_dir))
    database = state.get("DIFY_DB_NAME", "dify")
    user = state.get("DIFY_DB_USER", "dify")
    statement = (
        "SELECT jsonb_build_object('endpoint_url', "
        "encrypted_config::jsonb->>'endpoint_url') "
        "FROM provider_model_credentials WHERE model_name = '"
        + module.MODEL
        + "' AND provider_name LIKE '%openai_api_compatible';"
    )
    try:
        output = module._compose(
            "exec",
            "-T",
            "db",
            "psql",
            "-U",
            user,
            "-d",
            database,
            "-t",
            "-A",
            "-c",
            statement,
            state_dir=Path(state_dir),
        )
    except Exception as error:
        return {"endpoint": None, "source": f"live credential not readable: {error}"}
    for line in reversed(str(output).splitlines()):
        line = line.strip()
        if not line:
            continue
        try:
            value = json.loads(line)
        except json.JSONDecodeError:
            continue
        return {"endpoint": value.get("endpoint_url"), "source": "live provider credential"}
    return {"endpoint": None, "source": "live provider credential returned no row"}


def dify_endpoint(module, state_dir):
    app_path = ADAPTERS["dify"] / "app-dsl.yml"
    match = re.search(r"(?m)^\s+temperature:\s*([0-9.]+)\s*$", read_text(app_path))
    temperature = int(float(match.group(1))) if match else None
    endpoint = read_dify_endpoint(module, state_dir)
    return {
        "endpoint": endpoint["endpoint"],
        "model": module.MODEL,
        "temperature": temperature,
        "source": endpoint["source"],
    }


def harness_metadata(modules, state_dir):
    poph = poph_endpoint()
    dify = dify_endpoint(modules["dify"], state_dir)
    typebot = typebot_endpoint()
    return {
        "pop-harness": {
            "endpoint": poph["endpoint"],
            "endpoint_source": poph["source"],
            "transport": "local relay forwarding to the endpoint",
            "model": poph["model"],
            "temperature": poph["temperature"],
            "temperature_source": poph["source"],
            "native_tool_calls": NATIVE_TOOL_CALLS["pop-harness"],
            "native_tool_calls_evidence": (
                "the six HTTP tools are sent to the model in the native tools array"
            ),
            "internal_ms": "the engine total from timings_json.total_ms",
            "seed": False,
        },
        "dify": {
            "endpoint": dify["endpoint"],
            "endpoint_source": dify["source"],
            "transport": "direct HTTPS call from the Dify application",
            "model": dify["model"],
            "temperature": dify["temperature"],
            "temperature_source": "the application export app-dsl.yml",
            "native_tool_calls": NATIVE_TOOL_CALLS["dify"],
            "native_tool_calls_evidence": (
                "the Function Calling agent strategy passes the six tools in the native tools parameter"
            ),
            "internal_ms": None,
            "seed": False,
        },
        "typebot": {
            "endpoint": typebot["endpoint"],
            "endpoint_source": typebot["source"],
            "transport": "direct HTTPS call from the Typebot builder with the request shim",
            "model": typebot["model"],
            "temperature": typebot["temperature"],
            "temperature_source": "the openai block of bot.json, set to 0 by the request shim",
            "native_tool_calls": NATIVE_TOOL_CALLS["typebot"],
            "native_tool_calls_evidence": (
                "the openai block declares the six OpenAI function tools and executes the returned tool calls"
            ),
            "internal_ms": None,
            "seed": False,
        },
    }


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
        raise SmokeError(
            f"judge verdict for {case_id}/{harness}/{run} is invalid: "
            + "; ".join(problems)
        )
    return {name: verdict[name] for name in VERDICT_FIELDS}


def judge_with_retry(module, transcript, attempts=3):
    last = None
    for attempt in range(1, attempts + 1):
        try:
            return module.judge_transcript(transcript)
        except Exception as error:
            last = error
            if attempt < attempts:
                time.sleep(attempt)
    raise SmokeError(
        f"judge failed for {transcript.get('case_id')}/{transcript.get('harness')}: {last}"
    )


def customer_message(customer, module, attempts=5, pause=time.sleep):
    last = None
    for attempt in range(1, attempts + 1):
        try:
            return customer.next_message(), attempt - 1
        except module.BenchApiError as error:
            last = error
            if attempt < attempts:
                pause(attempt * 2)
    raise SmokeError(
        f"the simulated customer failed for {customer.case.case_id}: {last}"
    )


def validate_export(out_dir, case_id, harness, run, schema):
    turn_path = Path(out_dir) / "turns.jsonl"
    conversation_path = Path(out_dir) / "conversations.jsonl"
    if not turn_path.is_file() or not conversation_path.is_file():
        raise SmokeError(f"{out_dir} has no turns.jsonl or conversations.jsonl")
    try:
        turns = [schema.validate_turn(record) for record in read_jsonl(turn_path)]
        conversations = [
            schema.validate_conversation(record) for record in read_jsonl(conversation_path)
        ]
    except schema.SchemaError as error:
        raise SmokeError(f"{out_dir}: {error}") from error
    if len(conversations) != 1:
        raise SmokeError(f"{conversation_path} holds {len(conversations)} conversations")
    conversation = conversations[0]
    expected = (case_id, harness, run)
    if (conversation["case_id"], conversation["harness"], conversation["run"]) != expected:
        raise SmokeError(f"{conversation_path} does not join on {expected}")
    if conversation["turns"] != len(turns):
        raise SmokeError(
            f"{conversation_path} counts {conversation['turns']} turns, "
            f"the file holds {len(turns)}"
        )
    for turn in turns:
        if (turn["case_id"], turn["harness"], turn["run"]) != expected:
            raise SmokeError(f"{turn_path} has a turn that does not join on {expected}")
        if turn["role"] != "assistant":
            raise SmokeError(f"{turn_path} has a {turn['role']!r} turn")
    total = sum(turn["wall_ms"] for turn in turns)
    if total != conversation["total_wall_ms"]:
        raise SmokeError(
            f"{conversation_path} totals {conversation['total_wall_ms']} ms, "
            f"the turns sum to {total} ms"
        )
    return turns, conversation


def clock_row(case_id, harness, run, turns, conversation):
    total = sum(turn["wall_ms"] for turn in turns)
    engine = {
        "pop-harness": "reported",
        "dify": "not exposed",
        "typebot": "not exposed",
    }[harness]
    return {
        "case_id": case_id,
        "harness": harness,
        "run": run,
        "engine_clock": engine,
        "turns": [
            {
                "turn": turn["turn"],
                "wall_ms": turn["wall_ms"],
                "internal_ms": turn["internal_ms"],
            }
            for turn in turns
        ],
        "sum_wall_ms": total,
        "recorded_total_wall_ms": conversation["total_wall_ms"],
        "matches": total == conversation["total_wall_ms"],
    }


def offered_tools(turns):
    names = set()
    for turn in turns:
        names.update(turn["tools_offered"])
    return sorted(names)


def internal_clock_ok(harness, turns):
    if harness == "pop-harness":
        return all(
            isinstance(turn["internal_ms"], int) and not isinstance(turn["internal_ms"], bool)
            for turn in turns
        )
    return all(turn["internal_ms"] is None for turn in turns)


def comparability(meta, records, clocks, expected_tools):
    problems = []
    gaps = []
    config_models = sorted({value["model"] for value in meta.values() if value.get("model")})
    record_models = sorted({record["model"] for record in records if record.get("model")})
    model_ok = all(
        value.get("model") == EXPECTED_MODEL for value in meta.values()
    ) and record_models == [EXPECTED_MODEL]
    if not model_ok:
        problems.append(
            f"model differs: configured {config_models}, recorded {record_models}"
        )
    endpoints = sorted({value["endpoint"] for value in meta.values() if value.get("endpoint")})
    base_url_ok = len(endpoints) == 1 and endpoints[0] == EXPECTED_ENDPOINT and all(
        value.get("endpoint") == EXPECTED_ENDPOINT for value in meta.values()
    )
    if not base_url_ok:
        problems.append(f"endpoint differs: {endpoints}")
    temperatures = sorted(
        {value["temperature"] for value in meta.values() if value.get("temperature") is not None}
    )
    temperature_ok = all(
        value.get("temperature") == EXPECTED_TEMPERATURE for value in meta.values()
    )
    if not temperature_ok:
        problems.append(f"temperature differs: {temperatures}")
    tools_ok = True
    for harness, value in meta.items():
        offered = sorted(
            {name for record in records if record["harness"] == harness for name in record["tools_offered"]}
        )
        if value["native_tool_calls"]:
            if offered != sorted(expected_tools):
                tools_ok = False
                problems.append(f"{harness} offers {offered}")
        else:
            gaps.append(
                {
                    "scope": harness,
                    "field": "native_tool_calls",
                    "reason": "the platform has no native function calling",
                }
            )
    turn_ok = len(records) == EXPECTED_TURNS and all(
        record["turns"] > 1 and record["end_reason"] in END_REASONS for record in records
    )
    if len(records) != EXPECTED_TURNS:
        problems.append(f"found {len(records)} conversations, expected {EXPECTED_TURNS}")
    for record in records:
        if record["turns"] <= 1:
            problems.append(
                f"{record['case_id']}/{record['harness']} has a single assistant turn"
            )
        if record["end_reason"] not in END_REASONS:
            problems.append(
                f"{record['case_id']}/{record['harness']} ended with {record['end_reason']!r}"
            )
    grouped = {}
    for record in records:
        grouped.setdefault(record["case_id"], []).append(record)
    cases_ok = len(grouped) == len(REQUIRED_CATEGORIES)
    for case_id, entries in grouped.items():
        if len(entries) != len(HARNESSES) or not all(
            entry["turns"] > 1
            and entry["end_reason"] in END_REASONS
            and entry["judge"] is not None
            for entry in entries
        ):
            cases_ok = False
            problems.append(f"case {case_id} is not comparable across the three harnesses")
            gaps.append(
                {
                    "scope": case_id,
                    "field": "conversation",
                    "reason": "the three harness conversations did not all complete",
                }
            )
    clock_matches = all(clock["matches"] for clock in clocks)
    clocks_ok = len(clocks) == EXPECTED_TURNS and clock_matches
    if len(clocks) != EXPECTED_TURNS:
        problems.append(f"found {len(clocks)} clock rows, expected {EXPECTED_TURNS}")
    if not clock_matches:
        problems.append("a conversation total_wall_ms differs from the sum of its turns")
    for clock in clocks:
        source = next(
            (record for record in records if record["case_id"] == clock["case_id"] and record["harness"] == clock["harness"]),
            None,
        )
        if source is None:
            continue
        raw = [
            {"internal_ms": turn["internal_ms"]}
            for turn in source["turn_records"]
        ]
        if not internal_clock_ok(clock["harness"], raw):
            clocks_ok = False
            problems.append(
                f"{clock['case_id']}/{clock['harness']} has the wrong engine clock shape"
            )
    judge_ok = len(records) == EXPECTED_TURNS and all(
        record.get("judge") is not None for record in records
    )
    if not judge_ok:
        problems.append("a conversation has no judge verdict")
    for scope in ("dify", "typebot"):
        gaps.append(
            {
                "scope": scope,
                "field": "internal_ms",
                "reason": "the platform exposes no engine counter, so the record carries null",
            }
        )
    gaps.append(
        {
            "scope": "all",
            "field": "seed",
            "reason": "the fixed provider call carries no seed; the comparison fixes the model, temperature and tools",
        }
    )
    gaps.append(
        {
            "scope": "typebot",
            "field": "temperature",
            "reason": "the platform SDK drops the temperature field; the request shim sets it to 0 so the provider sees the same value",
        }
    )
    for case in records:
        if case["turns"] <= 1:
            gaps.append(
                {
                    "scope": f"{case['case_id']}/{case['harness']}",
                    "field": "conversation",
                    "reason": "the conversation ended after one assistant turn and is not comparable",
                }
            )
    checks = {
        "model": model_ok,
        "temperature": temperature_ok,
        "base_url": base_url_ok,
        "tools": tools_ok,
        "turns": turn_ok,
        "cases": cases_ok,
        "clocks": clocks_ok,
        "judge": judge_ok,
    }
    checks["all"] = all(checks.values())
    checks["endpoint"] = endpoints[0] if len(endpoints) == 1 else endpoints
    checks["harnesses_with_native_tool_calls"] = sorted(
        harness for harness, value in meta.items() if value["native_tool_calls"]
    )
    checks["problems"] = problems
    checks["not_comparable"] = gaps
    return checks


def secret_text():
    try:
        return SECRET_FILE.read_text(encoding="utf-8").strip()
    except OSError:
        return ""


def assert_no_secret(payload, secret):
    if not secret:
        return
    if secret in json.dumps(payload, ensure_ascii=False):
        raise SmokeError("the provider key appears in the smoke result")


def conversation_digest(run_entry, meta):
    conversation = run_entry["conversation"]
    return {
        "case_id": run_entry["case_id"],
        "category": run_entry["category"],
        "harness": run_entry["harness"],
        "run": run_entry["run"],
        "endpoint": meta[run_entry["harness"]]["endpoint"],
        "model": run_entry["model"],
        "temperature": meta[run_entry["harness"]]["temperature"],
        "tools_offered": run_entry["tools_offered"],
        "turns": run_entry["turns"],
        "end_reason": run_entry["end_reason"],
        "customer_retries": run_entry["customer_retries"],
        "total_wall_ms": conversation["total_wall_ms"],
        "total_input_tokens": conversation["total_input_tokens"],
        "total_output_tokens": conversation["total_output_tokens"],
        "words_per_response": conversation["words_per_response"],
        "artifact": f"{run_entry['case_id']}/{run_entry['harness']}",
        "judge": run_entry["judge"],
    }


def build_result(selection, meta, runs, generated_at):
    records = [conversation_digest(run, meta) for run in runs]
    clocks = [
        clock_row(
            run["case_id"],
            run["harness"],
            run["run"],
            run["turn_records"],
            run["conversation"],
        )
        for run in runs
    ]
    clock_records = []
    for run, clock in zip(runs, clocks):
        clock_records.append(
            {
                **clock,
                "internal_clock_rule": (
                    "present on every turn"
                    if run["harness"] == "pop-harness"
                    else "null on every turn"
                ),
            }
        )
    turns_map = {
        case["case_id"]: {
            harness: next(
                record["turns"]
                for record in records
                if record["case_id"] == case["case_id"] and record["harness"] == harness
            )
            for harness in HARNESSES
        }
        for case in selection
    }
    end_reasons = {
        case["case_id"]: {
            harness: next(
                record["end_reason"]
                for record in records
                if record["case_id"] == case["case_id"] and record["harness"] == harness
            )
            for harness in HARNESSES
        }
        for case in selection
    }
    cases = []
    for case in selection:
        entries = [record for record in records if record["case_id"] == case["case_id"]]
        case_comparable = len(entries) == len(HARNESSES) and all(
            entry["turns"] > 1
            and entry["end_reason"] in END_REASONS
            and entry["judge"] is not None
            for entry in entries
        )
        cases.append(
            {
                "case_id": case["case_id"],
                "category": case["category"],
                "reason": case["reason"],
                "comparable": case_comparable,
            }
        )
    verdicts = [run["judge"] for run in runs]
    comparable = comparability(
        meta,
        [
            {
                "case_id": run["case_id"],
                "harness": run["harness"],
                "model": run["model"],
                "tools_offered": run["tools_offered"],
                "turns": run["turns"],
                "end_reason": run["end_reason"],
                "turn_records": run["turn_records"],
                "judge": run["judge"],
            }
            for run in runs
        ],
        clock_records,
        read_tool_names(),
    )
    return {
        "task": "BENCH-09",
        "kind": "smoke",
        "in_final_dataset": False,
        "note": (
            "Smoke run of the benchmark: these conversations prove comparability and "
            "are excluded from the final benchmark dataset."
        ),
        "generated_at": generated_at,
        "model": EXPECTED_MODEL,
        "temperature": EXPECTED_TEMPERATURE,
        "base_url": EXPECTED_ENDPOINT,
        "cases": cases,
        "harnesses": meta,
        "comparable": comparable,
        "turns": turns_map,
        "end_reasons": end_reasons,
        "records": records,
        "clocks": clock_records,
        "judge": verdicts,
    }


def run_one(modules, schema, case, harness, out, run, state):
    case_record = case["record"]
    out_dir = Path(out) / case["case_id"] / harness
    out_dir.mkdir(parents=True, exist_ok=True)
    customer_module = modules["customer"]
    customer_case = customer_module.Case.from_dict(case_record)
    customer = customer_module.Customer(customer_case, harness=harness, run=run)
    adapter = modules[harness]
    if harness == "dify":
        handle = adapter.open_conversation(case_record, out_dir, run=run, state_dir=state)
    else:
        handle = adapter.open_conversation(case_record, out_dir, run=run)
    retries = 0
    while not customer.finished:
        message, attempts = customer_message(customer, customer_module)
        retries += attempts
        if message is None:
            break
        reply = adapter.send_message(handle, message)
        customer.receive(reply)
    adapter.close_conversation(handle)
    if retries:
        print(
            f"run_smoke: retried the simulated customer {retries} time(s) "
            f"for {case['case_id']}/{harness}"
        )
    transcript_path = out_dir / "transcript.json"
    customer.save_transcript(transcript_path)
    turns, conversation = validate_export(
        out_dir, case["case_id"], harness, run, schema
    )
    verdict = checked_verdict(
        judge_with_retry(modules["judge"], customer.transcript()),
        case["case_id"],
        harness,
        run,
    )
    models = sorted({turn["model"] for turn in turns})
    if len(models) != 1:
        raise SmokeError(
            f"{case['case_id']}/{harness} records the model as {models}"
        )
    return {
        "case_id": case["case_id"],
        "category": case["category"],
        "harness": harness,
        "run": run,
        "model": models[0],
        "turns": len(turns),
        "end_reason": customer.end_reason,
        "customer_retries": retries,
        "tools_offered": offered_tools(turns),
        "turn_records": turns,
        "conversation": conversation,
        "judge": verdict,
        "artifact": str(out_dir.relative_to(out)),
    }


def run_smoke(out, run=1, selection_path=SELECTION_FILE, dify_state_dir=None, only=None):
    out = Path(out).expanduser().resolve()
    out.mkdir(parents=True, exist_ok=True)
    selection = select_cases(
        parse_selection(read_text(selection_path)), load_case_records()
    )
    if only:
        wanted = {name.strip() for name in only.split(",") if name.strip()}
        selection = [case for case in selection if case["case_id"] in wanted]
        if not selection:
            raise SmokeError("--only selected none of the cases of the selection")
    state = resolve_dify_state(dify_state_dir)
    modules = load_benchmark_modules()
    schema = load_schema()
    meta = harness_metadata(modules, state)
    modules["pop-harness"].runtime_for(modules["pop-harness"].resolve_options({}))
    generated_at = now_iso()
    runs = []
    try:
        for case in selection:
            for harness in HARNESSES:
                runs.append(run_one(modules, schema, case, harness, out, run, state))
    finally:
        modules["pop-harness"].stop_runtime()
    result = build_result(selection, meta, runs, generated_at)
    assert_no_secret(result, secret_text())
    target = out / "result.json"
    target.write_text(json.dumps(result, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    verdict_path = out / "verdicts.jsonl"
    with verdict_path.open("w", encoding="utf-8") as handle:
        for verdict in result["judge"]:
            handle.write(json.dumps(verdict, ensure_ascii=False) + "\n")
    return result


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="run_smoke.py",
        description="Run the three benchmark smoke cases on the three harnesses.",
    )
    parser.add_argument("--out", required=True, help="directory that receives the smoke artifacts")
    parser.add_argument("--run", type=int, default=1, help="run number written to the records")
    parser.add_argument(
        "--selection",
        default=str(SELECTION_FILE),
        help="cases.txt with one case per required category",
    )
    parser.add_argument(
        "--dify-state-dir",
        help="the configured Dify .state directory; defaults to the local one or the newest sibling stack",
    )
    parser.add_argument(
        "--only",
        help="comma-separated case ids to run from the selection, for a partial smoke",
    )
    arguments = parser.parse_args(argv)
    try:
        result = run_smoke(
            arguments.out,
            run=arguments.run,
            selection_path=Path(arguments.selection),
            dify_state_dir=arguments.dify_state_dir,
            only=arguments.only,
        )
    except SmokeError as error:
        print(f"run_smoke: {error}", file=sys.stderr)
        return 1
    for record in result["records"]:
        print(
            f"run_smoke: {record['case_id']}/{record['harness']} "
            f"turns={record['turns']} end={record['end_reason']} "
            f"wall_ms={record['total_wall_ms']} "
            f"tokens={record['total_input_tokens']}->{record['total_output_tokens']}"
        )
    print(
        "run_smoke: comparable="
        + json.dumps(
            {
                name: value
                for name, value in result["comparable"].items()
                if name not in ("problems", "not_comparable")
            },
            sort_keys=True,
        )
    )
    for problem in result["comparable"]["problems"]:
        print(f"run_smoke: problem: {problem}")
    print(f"run_smoke: wrote {Path(arguments.out).resolve() / 'result.json'}")
    return 0 if result["comparable"]["all"] else 1


if __name__ == "__main__":
    sys.exit(main())
