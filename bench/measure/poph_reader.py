"""Read the turn records the POP Harness already stores and map them to the schema.

The harness records one row per turn with ``input_tokens``, ``output_tokens``,
``tools_json``, ``timings_json`` and ``jev_json`` (``crates/poph-store`` and
``crates/poph-server/src/api/test_chat.rs``). This module reads those values
and never recomputes them:

* ``wall_ms`` is ``timings_json.total_ms``, the turn total the harness measured;
* ``internal_ms`` is ``timings_json.assembly_ms``, the share the harness spent
  before the model call, and it stays ``null`` when the record has none;
* ``model`` is ``timings_json.model``;
* ``tools_offered`` is ``tools_json.names`` and ``tool_calls`` is
  ``tools_json.calls``, where a call is successful when the harness marked it
  ``executed``;
* ``jev`` is the first decision in ``jev_json.decisoes`` (gate and choice);
* ``ts`` renders ``finished_at`` (epoch milliseconds) as an ISO-8601 UTC
  instant and falls back to ``started_at`` while the turn is still running;
* ``reasoning_tokens`` and ``cache_read_tokens`` are ``0``, because the harness
  records only the input and output counters.

The reasoning, cache and assistant text are the caller's, because the turn row
does not carry them: the caller passes the reply text and the role. A row that
has no ``total_ms`` raises ``ValueError``: a turn the harness never measured
cannot enter the comparison as a zero.
"""

import json
from datetime import datetime, timezone

HARNESS = "pop-harness"


def turn_record(row, case_id, run, turn, text, role="assistant"):
    """Map one stored turn row to a ``turns.jsonl`` record."""
    wall_ms, internal_ms, model = timing_parts(_field(row, ("timings_json", "times_json", "timings")))
    tools_offered, tool_calls = tool_parts(_tools_of(row))
    return {
        "case_id": case_id,
        "harness": HARNESS,
        "run": run,
        "turn": turn,
        "role": role,
        "text": text,
        "wall_ms": wall_ms,
        "internal_ms": internal_ms,
        "input_tokens": _counter(row, "input_tokens"),
        "output_tokens": _counter(row, "output_tokens"),
        "reasoning_tokens": 0,
        "cache_read_tokens": 0,
        "tools_offered": tools_offered,
        "tool_calls": tool_calls,
        "jev": jev_part(_field(row, ("jev_json", "jev"))),
        "model": model,
        "ts": timestamp(row.get("finished_at") or row.get("started_at")),
    }


def timing_parts(timings):
    """Return ``wall_ms``, ``internal_ms`` and ``model`` from ``timings_json``."""
    record = decoded(timings)
    if not isinstance(record, dict):
        record = {}
    wall_ms = record.get("total_ms")
    if isinstance(wall_ms, bool) or not isinstance(wall_ms, int):
        raise ValueError(f"timings_json has no total_ms integer, got {wall_ms!r}")
    internal_ms = record.get("assembly_ms")
    if isinstance(internal_ms, bool) or not isinstance(internal_ms, int):
        internal_ms = None
    model = record.get("model")
    return wall_ms, internal_ms, model if isinstance(model, str) else ""


def tool_parts(tools):
    """Return ``tools_offered`` and ``tool_calls`` from ``tools_json``."""
    record = decoded(tools)
    if not isinstance(record, dict):
        record = {}
    names = record.get("names")
    calls = record.get("calls")
    offered = [name for name in names if isinstance(name, str)] if isinstance(names, list) else []
    mapped = [_call(call) for call in calls if isinstance(call, dict)] if isinstance(calls, list) else []
    return offered, mapped


def jev_part(jev):
    """Return ``{"gate", "decision"}`` from the first decided gate in ``jev_json``."""
    record = decoded(jev)
    if not isinstance(record, dict):
        return None
    decisions = record.get("decisoes")
    if not isinstance(decisions, list):
        return None
    for decision in decisions:
        if not isinstance(decision, dict):
            continue
        gate = decision.get("gate")
        choice = decision.get("escolha")
        if isinstance(gate, str) and gate.strip() and isinstance(choice, str) and choice.strip():
            return {"gate": gate, "decision": choice}
    return None


def timestamp(epoch_ms):
    """Render epoch milliseconds as an ISO-8601 UTC instant."""
    if isinstance(epoch_ms, bool) or not isinstance(epoch_ms, int):
        raise ValueError(f"turn timestamp must be epoch milliseconds, got {epoch_ms!r}")
    seconds, millis = divmod(epoch_ms, 1000)
    base = datetime.fromtimestamp(seconds, tz=timezone.utc).strftime("%Y-%m-%dT%H:%M:%S")
    return f"{base}.{millis:03d}Z" if millis else f"{base}Z"


def decoded(value):
    """Decode a JSON column that may arrive as text, as an object or as ``None``."""
    if isinstance(value, (dict, list)):
        return value
    if not isinstance(value, str):
        return None
    text = value.strip()
    if not text:
        return None
    try:
        return json.loads(text)
    except json.JSONDecodeError:
        return None


def _field(row, names):
    for name in names:
        value = row.get(name)
        if value is not None:
            return value
    return None


def _tools_of(row):
    raw = row.get("tools_json")
    if raw is not None:
        return raw
    return {"names": row.get("tools") or [], "calls": row.get("tool_calls") or []}


def _counter(row, name):
    value = row.get(name)
    if isinstance(value, bool) or not isinstance(value, int):
        raise ValueError(f"turn {name} must be an integer, got {value!r}")
    return value


def _call(record):
    state = record.get("state")
    return {
        "name": record.get("name") if isinstance(record.get("name"), str) else "",
        "args": _args(record.get("arguments")),
        "ok": state == "executed",
    }


def _args(value):
    parsed = decoded(value)
    if isinstance(parsed, dict):
        return parsed
    if isinstance(parsed, list):
        return {"items": parsed}
    return {"summary": value if isinstance(value, str) else ""}
