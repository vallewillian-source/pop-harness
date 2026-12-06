"""Run one benchmark case against the Dify application and export the records.

The CLI is the entry point of the batch path of the adapter: it reads the case from
``bench/cases/cases.jsonl``, opens the session of ``bench_dify.py`` and sends its client
messages in order against the Dify Service API, then writes ``turns.jsonl`` and
``conversations.jsonl`` in the BENCH-02 schema. Without ``--messages`` the conversation has
only the case ``first_message``. The interactive driver uses the same session one message at
a time.
"""

import argparse
import sys
from pathlib import Path

import bench_dify


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="run_case.py",
        description="Run one benchmark case against Dify and export the measurement records.",
    )
    parser.add_argument("--case", required=True, help="case identifier from bench/cases/cases.jsonl")
    parser.add_argument("--harness", default=bench_dify.HARNESS, help="harness name in the records")
    parser.add_argument("--out", required=True, help="directory that receives turns.jsonl and conversations.jsonl")
    parser.add_argument("--run", type=int, default=1, help="run number of the case")
    parser.add_argument("--case-file", help="path of the cases file")
    parser.add_argument("--state-dir", default=str(bench_dify.DEFAULT_STATE_DIR), help="directory with the adapter state")
    parser.add_argument("--app-key", help="Service API key of the Dify application")
    parser.add_argument("--mock-api", default=bench_dify.MOCK_API_LOCAL, help="base URL of the mock business API")
    parser.add_argument(
        "--messages",
        help="JSON file with the client messages of the conversation; defaults to the case first_message",
    )
    arguments = parser.parse_args(argv)

    if arguments.harness != bench_dify.HARNESS:
        print(f"run_case: this adapter writes {bench_dify.HARNESS!r} records", file=sys.stderr)
        return 2
    try:
        if arguments.case_file:
            bench_dify.CASES_FILE = Path(arguments.case_file)
        messages = bench_dify.load_messages(arguments.messages) if arguments.messages else None
        records, conversation, conversation_id = bench_dify.run_case(
            arguments.case,
            arguments.out,
            run=arguments.run,
            state_dir=Path(arguments.state_dir),
            app_key=arguments.app_key,
            mock_api=arguments.mock_api,
            messages=messages,
        )
    except (bench_dify.DifyError, bench_dify.CaseError) as error:
        print(f"run_case: {error}", file=sys.stderr)
        return 1
    print(
        f"run_case: {conversation['case_id']} wrote {len(records)} turn(s) and one conversation "
        f"to {Path(arguments.out)} (conversation {conversation_id})"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
