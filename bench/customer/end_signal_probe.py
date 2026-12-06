"""Live proof of the simulated customer's end-of-conversation signal.

Runs one case twice against the real model: once with END_INSTRUCTION in the
prompt and once without it. A scripted agent answers both runs, its first reply
only asks a question and its second reply delivers the information the case asks
for. The script prints the customer messages of each run, whether the marker
appeared and on which turn, and verifies that the marker never reaches the agent
or the transcript. The API key comes from POPH_BENCH_API_KEY or from
~/.secrets/opencode-go-bench and is never printed.
"""

import argparse
import json
import sys

import customer

CASE = customer.Case(
    case_id="probe-001",
    persona="A customer who ordered a blue jacket and writes short messages.",
    facts={
        "order": "4471",
        "item": "blue jacket",
        "status": "left the warehouse yesterday",
        "delivery": "within two business days",
    },
    first_message="Hi, where is my order 4471? The blue jacket has not arrived.",
)

AGENT_REPLIES = [
    "Can you confirm the order number for me?",
    (
        "Order 4471 is the blue jacket. It left the warehouse yesterday and the "
        "carrier expects to deliver it within two business days."
    ),
    "You are welcome. Is there anything else?",
]

FALLBACK_REPLY = "I have no further details to share about this order."

ORIGINAL_BUILD_MESSAGES = customer.build_model_messages


def scripted_reply(index):
    if index < len(AGENT_REPLIES):
        return AGENT_REPLIES[index]
    return FALLBACK_REPLY


def build_messages_without_instruction(case, messages):
    built = ORIGINAL_BUILD_MESSAGES(case, messages)
    content = built[0]["content"].replace(customer.END_INSTRUCTION + "\n\n", "")
    return [{"role": "user", "content": content}]


class RecordingClient:
    def __init__(self, client):
        self._client = client
        self.replies = []

    def complete(self, payload, session_id=None):
        reply = self._client.complete(payload, session_id=session_id)
        self.replies.append(reply)
        return reply


def run_conversation(label, include_instruction):
    customer.build_model_messages = ORIGINAL_BUILD_MESSAGES
    if not include_instruction:
        customer.build_model_messages = build_messages_without_instruction
    try:
        recorder = RecordingClient(customer.ChatClient.from_environment())
        session = customer.Customer(CASE, client=recorder)
        customer_messages = []
        agent_index = 0
        marker_turn = None
        while not session.finished:
            before = len(recorder.replies)
            message = session.next_message()
            if len(recorder.replies) > before:
                raw = recorder.replies[-1]
                if customer.has_end_marker(raw) and marker_turn is None:
                    marker_turn = session.turns_taken
            if message is None:
                break
            customer_messages.append((session.turns_taken, message))
            session.receive(scripted_reply(agent_index))
            agent_index += 1
        transcript = session.transcript()
        rendered = json.dumps(transcript).lower()
        delivered = " ".join(text for _, text in customer_messages).lower()
        leaked = customer.END_MARKER.lower() in rendered or (
            customer.END_MARKER.lower() in delivered
        )
        return {
            "label": label,
            "include_instruction": include_instruction,
            "customer_messages": customer_messages,
            "raw_replies": list(recorder.replies),
            "marker_turn": marker_turn,
            "turns_taken": session.turns_taken,
            "finished": session.finished,
            "end_reason": session.end_reason,
            "leaked": leaked,
            "transcript": transcript,
        }
    finally:
        customer.build_model_messages = ORIGINAL_BUILD_MESSAGES


def print_run(result):
    print(f"=== {result['label']} ===")
    print(f"instruction in prompt: {result['include_instruction']}")
    for turn, message in result["customer_messages"]:
        print(f"turn {turn} customer: {message}")
    if result["marker_turn"] is None:
        print("marker: no")
    else:
        print(f"marker: yes at turn {result['marker_turn']}")
    print(
        f"end: finished={result['finished']} "
        f"end_reason={result['end_reason']} turns={result['turns_taken']}"
    )
    print(f"marker leaked to the agent or the transcript: {result['leaked']}")
    print("raw model replies:")
    for index, reply in enumerate(result["raw_replies"], start=1):
        print(f"  reply {index}: {json.dumps(reply)}")
    print()


def main(argv=None):
    parser = argparse.ArgumentParser(
        prog="end_signal_probe.py",
        description="Prove the end-of-conversation signal with the real model.",
    )
    parser.add_argument(
        "--live",
        action="store_true",
        help="run against the real endpoint; without it nothing is sent",
    )
    arguments = parser.parse_args(argv)
    if not arguments.live:
        parser.error("--live is required for the proof")

    try:
        with_instruction = run_conversation("with the end instruction", True)
        without_instruction = run_conversation("without the end instruction", False)
    except customer.BenchConfigurationError as error:
        print(f"configuration error: {error}", file=sys.stderr)
        return 2

    print_run(with_instruction)
    print_run(without_instruction)
    print("=== comparison ===")
    with_marker = with_instruction["marker_turn"]
    without_marker = without_instruction["marker_turn"]
    print(
        "with the instruction: "
        + (
            f"marker at turn {with_marker}, end_reason={with_instruction['end_reason']}"
            if with_marker is not None
            else f"no marker, end_reason={with_instruction['end_reason']}"
        )
    )
    print(
        "without the instruction: "
        + (
            f"marker at turn {without_marker}, end_reason={without_instruction['end_reason']}"
            if without_marker is not None
            else f"no marker, end_reason={without_instruction['end_reason']}"
        )
    )

    signalled = with_marker is not None and with_instruction["end_reason"] == "signal"
    capped = without_marker is None and without_instruction["end_reason"] == "turn_cap"
    clean = not with_instruction["leaked"] and not without_instruction["leaked"]
    print(f"signal in the instructed run: {signalled}")
    print(f"no signal and the turn cap in the control run: {capped}")
    print(f"marker never leaked: {clean}")
    if signalled and capped and clean:
        print("PROBE: OK")
        return 0
    print("PROBE: FAILED")
    return 1


if __name__ == "__main__":
    sys.exit(main())
