"""Schema and validator for the benchmark measurement records.

The benchmark writes one JSON object per line in ``turns.jsonl`` and one JSON
object per line in ``conversations.jsonl``. The two files join on
``(case_id, harness, run)``. Every harness emits the same fields, so a
comparison never depends on the platform that produced the record.

A field is required unless this module says otherwise. ``internal_ms`` and
``jev`` are required keys that may hold ``null``: a platform that does not
expose an internal timing or a gate layer records the absence instead of
inventing a value. ``judge`` is a required key that may hold ``null`` until the
judge step fills it, joining on ``(case_id, harness, run)``. The reasoning and
cache-read counters are required integers, and a platform that does not report
them records ``0``.

``validate_turn`` and ``validate_conversation`` return the record unchanged or
raise ``SchemaError``. They reject a missing field, an unknown field and a
value of the wrong type, so a typo in an adapter fails at collection time
instead of producing a silent ``null`` in the comparison.
"""

import re
from datetime import datetime

HARNESSES = ("pop-harness", "dify", "typebot", "rasa")

ROLES = ("user", "assistant")

TURN_FIELDS = (
    "case_id",
    "harness",
    "run",
    "turn",
    "role",
    "text",
    "wall_ms",
    "internal_ms",
    "input_tokens",
    "output_tokens",
    "reasoning_tokens",
    "cache_read_tokens",
    "tools_offered",
    "tool_calls",
    "jev",
    "model",
    "ts",
)

TURN_NULLABLE = ("internal_ms", "jev")

CONVERSATION_FIELDS = (
    "case_id",
    "harness",
    "run",
    "turns",
    "reask_count",
    "words_per_response",
    "total_wall_ms",
    "total_input_tokens",
    "total_output_tokens",
    "total_cache_read_tokens",
    "judge",
)

CONVERSATION_NULLABLE = ("judge",)

TOOL_CALL_FIELDS = ("name", "args", "ok")

JEV_FIELDS = ("gate", "decision")

JUDGE_FIELDS = ("resolved", "correct", "reason")

TIMESTAMP = re.compile(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d{1,6})?Z$")


class SchemaError(ValueError):
    """A measurement record does not follow the schema."""


def validate_turn(record):
    """Check one ``turns.jsonl`` record and return it."""
    _object(record, "turn")
    _fields(record, TURN_FIELDS, "turn")
    _case(record, "turn")
    _int(record, "run", "turn", minimum=1)
    _int(record, "turn", "turn", minimum=1)
    _choice(record, "role", "turn", ROLES)
    _string(record, "text", "turn", allow_empty=True)
    _int(record, "wall_ms", "turn")
    _int_or_null(record, "internal_ms", "turn")
    _int(record, "input_tokens", "turn")
    _int(record, "output_tokens", "turn")
    _int(record, "reasoning_tokens", "turn")
    _int(record, "cache_read_tokens", "turn")
    _names(record, "tools_offered", "turn")
    _tool_calls(record, "turn")
    _jev(record, "turn")
    _string(record, "model", "turn")
    _timestamp(record, "ts", "turn")
    return record


def validate_conversation(record):
    """Check one ``conversations.jsonl`` record and return it."""
    _object(record, "conversation")
    _fields(record, CONVERSATION_FIELDS, "conversation")
    _case(record, "conversation")
    _int(record, "run", "conversation", minimum=1)
    _int(record, "turns", "conversation", minimum=1)
    _int(record, "reask_count", "conversation")
    _int(record, "words_per_response", "conversation")
    _int(record, "total_wall_ms", "conversation")
    _int(record, "total_input_tokens", "conversation")
    _int(record, "total_output_tokens", "conversation")
    _int(record, "total_cache_read_tokens", "conversation")
    _judge(record, "conversation")
    return record


def _fail(path, message):
    raise SchemaError(f"{path}: {message}")


def _object(value, path):
    if not isinstance(value, dict):
        _fail(path, f"expected an object, got {type(value).__name__}")
    return value


def _fields(record, expected, path):
    missing = [name for name in expected if name not in record]
    if missing:
        _fail(path, "missing required field(s): " + ", ".join(missing))
    unknown = sorted(name for name in record if name not in expected)
    if unknown:
        _fail(path, "unknown field(s): " + ", ".join(unknown))
    return record


def _case(record, path):
    _string(record, "case_id", path)
    harness = record["harness"]
    if not isinstance(harness, str):
        _fail(f"{path}.harness", f"expected a string, got {type(harness).__name__}")
    if harness not in HARNESSES:
        _fail(f"{path}.harness", f"expected one of {', '.join(HARNESSES)}, got {harness!r}")
    return harness


def _int(record, name, path, minimum=0):
    value = record[name]
    if isinstance(value, bool) or not isinstance(value, int):
        _fail(f"{path}.{name}", f"expected an integer, got {_kind(value)}")
    if value < minimum:
        _fail(f"{path}.{name}", f"expected an integer >= {minimum}, got {value}")
    return value


def _int_or_null(record, name, path):
    value = record[name]
    if value is None:
        return None
    return _int(record, name, path)


def _string(record, name, path, allow_empty=False):
    value = record[name]
    if not isinstance(value, str):
        _fail(f"{path}.{name}", f"expected a string, got {_kind(value)}")
    if not allow_empty and not value.strip():
        _fail(f"{path}.{name}", "expected a non-empty string")
    return value


def _choice(record, name, path, allowed):
    value = _string(record, name, path)
    if value not in allowed:
        _fail(f"{path}.{name}", f"expected one of {', '.join(allowed)}, got {value!r}")
    return value


def _names(record, name, path):
    value = record[name]
    if not isinstance(value, list):
        _fail(f"{path}.{name}", f"expected a list, got {_kind(value)}")
    for index, item in enumerate(value):
        if not isinstance(item, str):
            _fail(f"{path}.{name}[{index}]", f"expected a string, got {_kind(item)}")
        if not item.strip():
            _fail(f"{path}.{name}[{index}]", "expected a non-empty string")
    return value


def _tool_calls(record, path):
    value = record["tool_calls"]
    if not isinstance(value, list):
        _fail(f"{path}.tool_calls", f"expected a list, got {_kind(value)}")
    for index, call in enumerate(value):
        at = f"{path}.tool_calls[{index}]"
        _object(call, at)
        _fields(call, TOOL_CALL_FIELDS, at)
        _string(call, "name", at)
        if not isinstance(call["args"], dict):
            _fail(f"{at}.args", f"expected an object, got {_kind(call['args'])}")
        if not isinstance(call["ok"], bool):
            _fail(f"{at}.ok", f"expected a boolean, got {_kind(call['ok'])}")
    return value


def _jev(record, path):
    value = record["jev"]
    if value is None:
        return None
    at = f"{path}.jev"
    _object(value, at)
    _fields(value, JEV_FIELDS, at)
    _string(value, "gate", at)
    _string(value, "decision", at)
    return value


def _judge(record, path):
    value = record["judge"]
    if value is None:
        return None
    at = f"{path}.judge"
    _object(value, at)
    _fields(value, JUDGE_FIELDS, at)
    for name in ("resolved", "correct"):
        if not isinstance(value[name], bool):
            _fail(f"{at}.{name}", f"expected a boolean, got {_kind(value[name])}")
    _string(value, "reason", at)
    return value


def _timestamp(record, name, path):
    value = record[name]
    if not isinstance(value, str):
        _fail(f"{path}.{name}", f"expected a string, got {_kind(value)}")
    if not TIMESTAMP.match(value):
        _fail(f"{path}.{name}", f"expected an ISO-8601 UTC instant such as 2026-12-05T20:00:00Z, got {value!r}")
    try:
        datetime.strptime(value[:19], "%Y-%m-%dT%H:%M:%S")
    except ValueError:
        _fail(f"{path}.{name}", f"expected a real calendar instant, got {value!r}")
    return value


def _kind(value):
    if value is None:
        return "null"
    if isinstance(value, bool):
        return "boolean"
    return type(value).__name__
