"""Export the turns of one POP Harness conversation in the BENCH-02 schema.

The adapter stores one row per turn in ``turns`` and the assistant reply in
``messages`` with the same ``turn_id``. This module reads those rows and maps
them through ``bench/measure/poph_reader.py``, so the exported values are the
ones the harness measured and never a value recomputed here. It writes
``turns.jsonl`` and ``conversations.jsonl`` to the output directory, joined on
``(case_id, harness, run)``.

The conversation is selected by ``--conversation-id`` or by the pair
``--case-id``/``--run``, which matches the ``<case_id>:<run>:<nonce>`` external
reference that ``run_case.py`` creates.
"""

import argparse
import json
import sqlite3
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[3]
MEASURE = ROOT / "bench" / "measure"
for location in (ROOT, MEASURE):
    if str(location) not in sys.path:
        sys.path.insert(0, str(location))

import collect
import poph_reader
import schema

HARNESS = "pop-harness"
JEV_UNAVAILABLE = {"gate": "unavailable", "decision": "missing_typesafe_key"}


class ExportError(Exception):
    """The conversation cannot be exported in the measurement schema."""


def export_conversation(
    db_path,
    out_dir,
    conversation_id=None,
    case_id=None,
    run=None,
    jev_available=True,
    call_log=None,
):
    """Read one conversation and write both JSONL files to ``out_dir``."""
    connection = connect(db_path)
    try:
        conversation = find_conversation(connection, conversation_id, case_id, run)
        case, run_number = conversation_key(conversation, case_id, run)
        records = turn_records(
            connection,
            conversation["id"],
            case,
            run_number,
            conversation.get("agent_id"),
            jev_available=jev_available,
            call_log=call_log,
        )
        conversation_record = collect.conversation_record(
            case, HARNESS, run_number, records
        )
        checked_turns = [check(schema.validate_turn, record) for record in records]
        checked_conversation = check(
            schema.validate_conversation, conversation_record
        )
        jev_calls = jev_call_records(connection, conversation["id"], case, run_number)
    finally:
        connection.close()
    target = Path(out_dir)
    target.mkdir(parents=True, exist_ok=True)
    collect.write_jsonl(target / "turns.jsonl", checked_turns)
    collect.write_jsonl(target / "conversations.jsonl", [checked_conversation])
    collect.write_jsonl(target / "jev_calls.jsonl", jev_calls)
    return checked_turns, checked_conversation


def connect(db_path):
    """Open the harness database read-only."""
    path = Path(db_path).resolve()
    if not path.is_file():
        raise ExportError(f"database not found: {path}")
    return sqlite3.connect(f"file:{path}?mode=ro", uri=True)


def find_conversation(connection, conversation_id=None, case_id=None, run=None):
    """Return the conversation row selected by id or by case and run."""
    connection.row_factory = sqlite3.Row
    if conversation_id:
        row = connection.execute(
            "SELECT id, agent_id, external_peer AS external_ref, created_at "
            "FROM conversations WHERE id = ?",
            (conversation_id,),
        ).fetchone()
        if row is None:
            raise ExportError(f"conversation not found: {conversation_id}")
        return dict(row)
    if case_id is None or run is None:
        raise ExportError("pass --conversation-id or both --case-id and --run")
    prefix = f"{case_id}:{run}:"
    row = connection.execute(
        "SELECT id, agent_id, external_peer AS external_ref, created_at "
        "FROM conversations WHERE external_peer LIKE ? "
        "ORDER BY created_at DESC, id DESC LIMIT 1",
        (prefix + "%",),
    ).fetchone()
    if row is None:
        raise ExportError(f"no conversation for {case_id} run {run}")
    return dict(row)


def conversation_key(conversation, case_id=None, run=None):
    """Return the case id and the run number of a conversation."""
    if case_id is not None and run is not None:
        return case_id, run
    parts = (conversation.get("external_ref") or "").split(":")
    if len(parts) < 2:
        raise ExportError(
            f"conversation {conversation['id']} has no <case>:<run> reference"
        )
    try:
        number = int(parts[1])
    except ValueError:
        raise ExportError(
            f"conversation {conversation['id']} has a non-numeric run"
        )
    return parts[0], number


def turn_records(
    connection,
    conversation_id,
    case_id,
    run,
    agent_id=None,
    jev_available=True,
    call_log=None,
):
    """Return one assistant record per completed stored turn, in order."""
    connection.row_factory = sqlite3.Row
    rows = connection.execute(
        "SELECT id, input_tokens, output_tokens, tools_json, timings_json, "
        "jev_json, started_at, finished_at FROM turns "
        "WHERE conversation_id = ? AND state = 'done' "
        "ORDER BY started_at, id",
        (conversation_id,),
    ).fetchall()
    if not rows:
        raise ExportError(f"conversation {conversation_id} has no completed turn")
    offered = offered_tools(connection, agent_id)
    logged = load_call_log(call_log)
    records = []
    for index, row in enumerate(rows, start=1):
        text = assistant_text(connection, row["id"])
        try:
            record = poph_reader.turn_record(
                dict(row), case_id, run, index, text, role="assistant"
            )
        except ValueError as error:
            raise ExportError(f"turn {row['id']}: {error}")
        if offered:
            record["tools_offered"] = offered
        if not jev_available:
            record["jev"] = dict(JEV_UNAVAILABLE)
        apply_logged_arguments(connection, row["id"], record, logged)
        records.append(record)
    return records


def load_call_log(path):
    """Read the optional JSONL call log of the mock API."""
    if not path:
        return []
    source = Path(path)
    if not source.is_file():
        return []
    records = []
    with source.open(encoding="utf-8") as handle:
        for line in handle:
            line = line.strip()
            if not line:
                continue
            try:
                entry = json.loads(line)
            except json.JSONDecodeError:
                continue
            if isinstance(entry, dict):
                records.append(entry)
    return records


def apply_logged_arguments(connection, turn_id, record, logged):
    """Replace the placeholder arguments with the ones the mock API received."""
    if not logged:
        return
    try:
        row = connection.execute(
            "SELECT id FROM adapter_turns WHERE engine_turn_id = ?", (turn_id,)
        ).fetchone()
    except sqlite3.OperationalError:
        return
    if row is None:
        return
    prefix = f"{row['id']}:"
    pools = {}
    for entry in logged:
        key = entry.get("idempotency_key")
        if not isinstance(key, str) or not key.startswith(prefix):
            continue
        name = entry.get("tool")
        arguments = entry.get("arguments")
        if isinstance(name, str) and isinstance(arguments, dict):
            pools.setdefault(name, []).append(arguments)
    for call in record["tool_calls"]:
        pool = pools.get(call["name"])
        if pool:
            call["args"] = pool.pop(0)


def jev_call_records(connection, conversation_id, case_id, run):
    """Return one Jev call record per completed turn."""
    connection.row_factory = sqlite3.Row
    rows = connection.execute(
        "SELECT id, jev_json FROM turns "
        "WHERE conversation_id = ? AND state = 'done' "
        "ORDER BY started_at, id",
        (conversation_id,),
    ).fetchall()
    records = []
    for index, row in enumerate(rows, start=1):
        records.append(jev_call_record(dict(row), case_id, run, index))
    return records


def jev_call_record(row, case_id, run, turn):
    record = {
        "case_id": case_id,
        "harness": HARNESS,
        "run": run,
        "turn": turn,
        "calls": 0,
        "questions": 0,
        "cached": 0,
        "ms": None,
        "tokens": None,
        "input_tokens": None,
        "output_tokens": None,
        "decisions": [],
        "failure": None,
    }
    parsed = poph_reader.decoded(row.get("jev_json"))
    if not isinstance(parsed, dict):
        return record
    call = parsed.get("chamada")
    if isinstance(call, dict):
        record["calls"] = 1
        record["questions"] = counter(call.get("perguntas"))
        record["cached"] = counter(call.get("decididas_por_cache"))
        record["ms"] = optional_counter(call.get("ms"))
        record["tokens"] = optional_counter(call.get("tokens"))
        usage = call.get("usage")
        if isinstance(usage, dict):
            record["input_tokens"] = optional_counter(usage.get("entrada"))
            record["output_tokens"] = optional_counter(usage.get("saida"))
        record["failure"] = call.get("failure")
    decisions = parsed.get("decisoes")
    if isinstance(decisions, list):
        for decision in decisions:
            if not isinstance(decision, dict):
                continue
            gate = decision.get("gate")
            choice = decision.get("escolha")
            if isinstance(gate, str) and gate.strip() and isinstance(choice, str):
                record["decisions"].append(
                    {"gate": gate, "decision": choice}
                )
    return record


def counter(value):
    if isinstance(value, bool) or not isinstance(value, int):
        return 0
    return value


def optional_counter(value):
    if isinstance(value, bool) or not isinstance(value, int):
        return None
    return value


def offered_tools(connection, agent_id):
    """Return the enabled tool names of the agent, in instruction order.

    The stored ``tools_json.names`` is the set of tools the model called in the
    turn, not the set the harness sent in the request. The agent instructions
    are the authoritative offered set, and the turn request carries exactly
    the enabled tools.
    """
    if not agent_id:
        return []
    row = connection.execute(
        "SELECT structured_json FROM agent_instructions WHERE agent_id = ?",
        (agent_id,),
    ).fetchone()
    if row is None:
        return []
    try:
        structured = json.loads(row["structured_json"])
        if isinstance(structured, str):
            structured = json.loads(structured)
    except (TypeError, json.JSONDecodeError):
        return []
    tools = structured.get("tools") if isinstance(structured, dict) else None
    if not isinstance(tools, list):
        return []
    names = []
    for tool in tools:
        if not isinstance(tool, dict) or not tool.get("enabled", True):
            continue
        name = tool.get("name")
        if isinstance(name, str) and name.strip():
            names.append(name)
    return names


def assistant_text(connection, turn_id):
    """Return the assistant reply stored for one turn."""
    row = connection.execute(
        "SELECT text FROM messages WHERE turn_id = ? AND role = 'assistant' "
        "ORDER BY created_at DESC, id DESC LIMIT 1",
        (turn_id,),
    ).fetchone()
    if row is None:
        raise ExportError(f"turn {turn_id} has no assistant reply")
    return row["text"]


def check(validate, record):
    """Validate one record and raise ``ExportError`` on a schema mismatch."""
    try:
        return validate(record)
    except schema.SchemaError as error:
        raise ExportError(str(error))


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="export_turns.py",
        description="Export one POP Harness conversation as BENCH-02 JSONL.",
    )
    parser.add_argument("--db", required=True, help="path to harness.db")
    parser.add_argument("--out", required=True, help="directory for the JSONL files")
    parser.add_argument("--conversation-id", help="conversation to export")
    parser.add_argument("--case-id", help="case id of the conversation")
    parser.add_argument("--run", type=int, help="run number of the conversation")
    parser.add_argument(
        "--call-log",
        help="optional JSONL call log of the mock API, used to fill the tool arguments",
    )
    parser.add_argument(
        "--jev-unavailable",
        action="store_true",
        help="record that the turn ran without Jev because the key was absent",
    )
    arguments = parser.parse_args(argv)
    try:
        turns, conversation = export_conversation(
            arguments.db,
            arguments.out,
            conversation_id=arguments.conversation_id,
            case_id=arguments.case_id,
            run=arguments.run,
            jev_available=not arguments.jev_unavailable,
            call_log=arguments.call_log,
        )
    except (ExportError, OSError) as error:
        print(f"export_turns: {error}", file=sys.stderr)
        return 1
    print(
        f"export_turns: wrote {len(turns)} turn(s) and 1 conversation "
        f"to {Path(arguments.out)}"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
