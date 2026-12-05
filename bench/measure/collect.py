"""Collect a session export into ``turns.jsonl`` and ``conversations.jsonl``.

An export is one JSON object per session, and ``--input`` takes a directory of
``*.json`` exports or a single export file. A session names the case, the
harness, the run and the turns, and the collector writes two JSONL files in
``--out``: one line per turn and one line per session, joined by
``(case_id, harness, run)``.

A turn entry has two shapes:

* a normalised measurement, used by every platform that is not the POP Harness:
  ``turn``, ``role``, ``text``, ``wall_ms``, ``input_tokens``,
  ``output_tokens``, ``tools_offered``, ``tool_calls`` and ``ts`` are required,
  and ``internal_ms``, ``jev``, ``reasoning_tokens``, ``cache_read_tokens`` and
  ``model`` are optional (``internal_ms`` and ``jev`` default to ``null``, the
  two counters to ``0`` and ``model`` to the session model);
* a stored POP Harness row: the entry carries ``timings_json`` (or
  ``times_json``), ``tools_json``, ``jev_json``, ``started_at`` and
  ``finished_at``, and the collector maps it through ``poph_reader`` instead of
  reading a wall clock the export measured.

An export with an unknown field is an error, so a typo in an adapter fails at
collection time. The collector refuses two sessions with the same join key and
refuses a session whose turns repeat a turn number.
"""

import argparse
import json
import sys
from pathlib import Path

import poph_reader
import schema

SESSION_REQUIRED = ("case_id", "harness", "run", "turns")
SESSION_OPTIONAL = ("model", "reask_count", "judge")

TURN_REQUIRED = (
    "turn",
    "role",
    "text",
    "wall_ms",
    "input_tokens",
    "output_tokens",
    "tools_offered",
    "tool_calls",
    "ts",
)
TURN_OPTIONAL = ("internal_ms", "jev", "reasoning_tokens", "cache_read_tokens", "model")

STORED_REQUIRED = ("turn", "role", "text", "input_tokens", "output_tokens")
STORED_OPTIONAL = (
    "model",
    "timings_json",
    "times_json",
    "tools_json",
    "jev_json",
    "started_at",
    "finished_at",
)

STORED_MARKS = ("timings_json", "times_json", "tools_json", "jev_json")


class CollectError(Exception):
    """The export cannot be collected into the measurement schema."""


def collect(input_path, out_dir):
    """Read every export under ``input_path`` and write both JSONL files to ``out_dir``."""
    paths = exports_of(Path(input_path))
    if not paths:
        raise CollectError(f"no session export found in {input_path}")
    turns = []
    conversations = []
    keys = set()
    for path in paths:
        records, conversation = session_records(load_session(path), path)
        turns.extend(records)
        key = (conversation["case_id"], conversation["harness"], conversation["run"])
        if key in keys:
            raise CollectError(f"{path}: repeated session key {key[0]}/{key[1]}/{key[2]}")
        keys.add(key)
        conversations.append(conversation)
    target = Path(out_dir)
    target.mkdir(parents=True, exist_ok=True)
    write_jsonl(target / "turns.jsonl", turns)
    write_jsonl(target / "conversations.jsonl", conversations)
    return turns, conversations


def exports_of(input_path):
    """Return the export files of a path, sorted by name."""
    if input_path.is_dir():
        return sorted(path for path in input_path.glob("*.json") if path.is_file())
    if input_path.is_file():
        return [input_path]
    raise CollectError(f"no such file or directory: {input_path}")


def load_session(path):
    """Read one session export, with the file name in every error message."""
    try:
        text = Path(path).read_text(encoding="utf-8")
    except OSError as error:
        raise CollectError(f"{path}: {error}") from error
    try:
        session = json.loads(text)
    except json.JSONDecodeError as error:
        raise CollectError(f"{path}: invalid JSON: {error}") from error
    if not isinstance(session, dict):
        raise CollectError(f"{path}: a session export must be a JSON object")
    return session


def session_records(session, source="session"):
    """Return the validated turn records and the conversation record of one session."""
    _fields(session, SESSION_REQUIRED, SESSION_OPTIONAL, source, "session")
    entries = session["turns"]
    if not isinstance(entries, list) or not entries:
        raise CollectError(f"{source}: session.turns must be a non-empty list")
    records = []
    numbers = set()
    for index, entry in enumerate(entries):
        at = f"session.turns[{index}]"
        _object(entry, source, at)
        stored = _stored(entry)
        required = STORED_REQUIRED if stored else TURN_REQUIRED
        optional = STORED_OPTIONAL if stored else TURN_OPTIONAL
        _fields(entry, required, optional, source, at)
        number = entry["turn"]
        if isinstance(number, int) and not isinstance(number, bool):
            if number in numbers:
                raise CollectError(f"{source}: {at}.turn repeats the turn number {number}")
            numbers.add(number)
        record = _stored_record(entry, session) if stored else _turn_record(entry, session)
        records.append(_checked(schema.validate_turn, record, source))
    conversation = _conversation(session, records)
    return records, _checked(schema.validate_conversation, conversation, source)


def conversation_record(case_id, harness, run, turns, judge=None, reask_count=0):
    """Sum the turn records of one session into a ``conversations.jsonl`` record.

    The totals cover every turn of the session. The word count covers the
    assistant replies only, and ``words_per_response`` is their mean rounded to
    the nearest integer.
    """
    replies = [turn for turn in turns if turn["role"] == "assistant"]
    words = sum(len(turn["text"].split()) for turn in replies)
    return {
        "case_id": case_id,
        "harness": harness,
        "run": run,
        "turns": len(turns),
        "reask_count": reask_count,
        "words_per_response": round(words / len(replies)) if replies else 0,
        "total_wall_ms": sum(turn["wall_ms"] for turn in turns),
        "total_input_tokens": sum(turn["input_tokens"] for turn in turns),
        "total_output_tokens": sum(turn["output_tokens"] for turn in turns),
        "total_cache_read_tokens": sum(turn["cache_read_tokens"] for turn in turns),
        "judge": judge,
    }


def write_jsonl(path, records):
    """Write one JSON object per line, in the order the records were built."""
    with Path(path).open("w", encoding="utf-8") as handle:
        for record in records:
            handle.write(json.dumps(record, ensure_ascii=False))
            handle.write("\n")


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="collect.py",
        description="Collect benchmark session exports into turns.jsonl and conversations.jsonl.",
    )
    parser.add_argument("--input", required=True, help="session export file or directory of *.json exports")
    parser.add_argument("--out", required=True, help="directory that receives turns.jsonl and conversations.jsonl")
    arguments = parser.parse_args(argv)
    try:
        turns, conversations = collect(Path(arguments.input), Path(arguments.out))
    except CollectError as error:
        print(f"collect: {error}", file=sys.stderr)
        return 1
    print(
        f"collect: wrote {len(turns)} turn(s) and {len(conversations)} conversation(s) "
        f"to {Path(arguments.out)}"
    )
    return 0


def _stored(entry):
    return not entry.get("wall_ms") and any(mark in entry for mark in STORED_MARKS)


def _turn_record(entry, session):
    return {
        "case_id": session["case_id"],
        "harness": session["harness"],
        "run": session["run"],
        "turn": entry["turn"],
        "role": entry["role"],
        "text": entry["text"],
        "wall_ms": entry["wall_ms"],
        "internal_ms": entry.get("internal_ms"),
        "input_tokens": entry["input_tokens"],
        "output_tokens": entry["output_tokens"],
        "reasoning_tokens": entry.get("reasoning_tokens", 0),
        "cache_read_tokens": entry.get("cache_read_tokens", 0),
        "tools_offered": entry["tools_offered"],
        "tool_calls": entry["tool_calls"],
        "jev": entry.get("jev"),
        "model": entry.get("model", session.get("model")),
        "ts": entry["ts"],
    }


def _stored_record(entry, session):
    record = poph_reader.turn_record(
        entry,
        session["case_id"],
        session["run"],
        entry["turn"],
        entry["text"],
        entry["role"],
    )
    if not record["model"] and entry.get("model"):
        record["model"] = entry["model"]
    return record


def _conversation(session, records):
    return conversation_record(
        session["case_id"],
        session["harness"],
        session["run"],
        records,
        judge=session.get("judge"),
        reask_count=session.get("reask_count", 0),
    )


def _checked(validate, record, source):
    try:
        return validate(record)
    except schema.SchemaError as error:
        raise CollectError(f"{source}: {error}") from error


def _object(value, source, path):
    if not isinstance(value, dict):
        raise CollectError(f"{source}: {path} must be an object, got {type(value).__name__}")
    return value


def _fields(record, required, optional, source, path):
    missing = [name for name in required if name not in record]
    if missing:
        raise CollectError(f"{source}: {path} is missing required field(s): {', '.join(missing)}")
    unknown = sorted(name for name in record if name not in required and name not in optional)
    if unknown:
        raise CollectError(f"{source}: {path} has unknown field(s): {', '.join(unknown)}")


if __name__ == "__main__":
    sys.exit(main())
