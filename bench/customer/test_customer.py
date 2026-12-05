import inspect
import json
import tempfile
import unittest
from pathlib import Path

import customer


class RecordingClient:
    def __init__(self, replies=None):
        self.requests = []
        self.sessions = []
        self.replies = list(replies or [])

    def complete(self, payload, session_id=None):
        self.requests.append(payload)
        self.sessions.append(session_id)
        if self.replies:
            return self.replies.pop(0)
        return f"generated message {len(self.requests)}"


def make_case(**overrides):
    values = {
        "case_id": "case-001",
        "persona": "A hurried customer who writes short messages.",
        "facts": {"order": "4471", "item": "blue jacket"},
        "first_message": "Where is my order 4471?",
    }
    values.update(overrides)
    return customer.Case(**values)


class CaseTests(unittest.TestCase):
    def test_case_reads_aliases(self):
        case = customer.Case.from_dict(
            {
                "id": "case-009",
                "profile": {"tone": "polite"},
                "case_facts": ["order 1"],
                "opening_message": "Hello.",
            }
        )
        self.assertEqual(case.case_id, "case-009")
        self.assertEqual(case.first_message, "Hello.")
        self.assertEqual(case.facts, ["order 1"])
        self.assertEqual(case.persona, {"tone": "polite"})

    def test_case_requires_a_first_message(self):
        with self.assertRaises(ValueError):
            customer.Case.from_dict({"case_id": "case-002", "persona": "x"})

    def test_load_case_from_one_object(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "case.json"
            path.write_text(
                json.dumps(
                    {
                        "case_id": "case-003",
                        "persona": "neutral",
                        "facts": "one order",
                        "first_message": "Hi.",
                    }
                ),
                encoding="utf-8",
            )
            case = customer.load_case(path)
        self.assertEqual(case.case_id, "case-003")

    def test_load_case_selects_one_from_a_list(self):
        payload = {
            "cases": [
                {"case_id": "a", "persona": "p", "facts": "f", "first_message": "A"},
                {"case_id": "b", "persona": "p", "facts": "f", "first_message": "B"},
            ]
        }
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "cases.json"
            path.write_text(json.dumps(payload), encoding="utf-8")
            case = customer.load_case(path, case_id="b")
            with self.assertRaises(ValueError):
                customer.load_case(path)
        self.assertEqual(case.first_message, "B")


class OpeningTurnTests(unittest.TestCase):
    def test_first_message_comes_from_the_case_without_a_model_call(self):
        client = RecordingClient()
        session = customer.Customer(make_case(), client=client, harness="h", run=1)
        self.assertEqual(session.next_message(), "Where is my order 4471?")
        self.assertEqual(client.requests, [])
        self.assertEqual(session.turns_taken, 1)

    def test_first_message_is_identical_for_every_harness(self):
        first = customer.Customer(make_case(), client=RecordingClient(), harness="a")
        second = customer.Customer(make_case(), client=RecordingClient(), harness="b")
        self.assertEqual(first.next_message(), second.next_message())

    def test_following_messages_come_from_the_model(self):
        client = RecordingClient(["My order was placed on Monday."])
        session = customer.Customer(make_case(), client=client, harness="h", run=2)
        session.next_message()
        session.receive("Which order number is it?")
        self.assertEqual(session.next_message(), "My order was placed on Monday.")
        self.assertEqual(len(client.requests), 1)
        sent = json.dumps(client.requests[0])
        self.assertIn("blue jacket", sent)
        self.assertIn("Where is my order 4471?", sent)
        self.assertIn("Which order number is it?", sent)

    def test_conversation_stops_at_twelve_turns(self):
        client = RecordingClient()
        session = customer.Customer(make_case(), client=client)
        for _ in range(20):
            message = session.next_message()
            if message is None:
                break
            session.receive(f"agent reply {session.turns_taken}")
        self.assertEqual(session.turns_taken, customer.MAX_TURNS)
        self.assertEqual(session.turns_taken, 12)
        customer_messages = [
            message for message in session.messages if message["role"] == "customer"
        ]
        self.assertEqual(len(customer_messages), 12)
        self.assertEqual(len(client.requests), 11)
        self.assertTrue(session.finished)
        self.assertIsNone(session.next_message())
        self.assertEqual(len(client.requests), 11)

    def test_receive_rejects_empty_text(self):
        session = customer.Customer(make_case(), client=RecordingClient())
        with self.assertRaises(ValueError):
            session.receive("   ")


class HiddenHarnessTests(unittest.TestCase):
    def test_customer_has_no_parameter_for_harness_internals(self):
        names = set(inspect.signature(customer.Customer.__init__).parameters)
        for forbidden in ("system_prompt", "tools", "instructions", "tool_definitions"):
            self.assertNotIn(forbidden, names)

    def test_prompt_never_contains_system_prompt_tools_or_instructions(self):
        markers = {
            "system": "HARNESS-SYSTEM-PROMPT-MARKER",
            "tool": "lookup_order",
            "tool_description": "HARNESS-TOOL-DESCRIPTION-MARKER",
            "instructions": "HARNESS-INSTRUCTIONS-MARKER",
        }
        harness_payload = {
            "system_prompt": markers["system"],
            "tools": [{"name": markers["tool"], "description": markers["tool_description"]}],
            "instructions": markers["instructions"],
        }
        self.assertIn(markers["system"], json.dumps(harness_payload))
        client = RecordingClient()
        session = customer.Customer(
            make_case(),
            client=client,
            harness="harness-under-test",
            run=1,
        )
        session.next_message()
        session.receive("Please share the order number.")
        session.next_message()
        request = client.requests[0]
        rendered = json.dumps(request)
        for marker in markers.values():
            self.assertNotIn(marker, rendered)
        self.assertNotIn("system", [message["role"] for message in request["messages"]])
        self.assertNotIn("tools", request)
        self.assertNotIn("tool_choice", request)
        self.assertNotIn("functions", request)
        self.assertEqual(
            set(request),
            {"model", "temperature", "seed", "max_tokens", "messages"},
        )

    def test_request_uses_the_system_under_test_model_with_temperature_zero(self):
        client = RecordingClient()
        session = customer.Customer(make_case(), client=client, seed=42)
        session.next_message()
        session.receive("Hello.")
        session.next_message()
        request = client.requests[0]
        self.assertEqual(request["model"], "deepseek-v4.1-flash")
        self.assertEqual(request["temperature"], 0.0)
        self.assertEqual(request["seed"], 42)
        self.assertGreaterEqual(request["max_tokens"], 1)


class CredentialTests(unittest.TestCase):
    def test_environment_wins_over_the_file(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "key"
            path.write_text("file-key\n", encoding="utf-8")
            secret = customer.read_api_key(
                path=path, environ={customer.API_KEY_ENV: "env-key"}
            )
        self.assertEqual(secret.reveal(), "env-key")

    def test_file_is_used_when_the_environment_is_empty(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "key"
            path.write_text("file-key\n", encoding="utf-8")
            secret = customer.read_api_key(path=path, environ={})
        self.assertEqual(secret.reveal(), "file-key")

    def test_missing_key_names_the_locations_but_not_a_value(self):
        with tempfile.TemporaryDirectory() as directory:
            missing = Path(directory) / "absent"
            with self.assertRaises(customer.BenchConfigurationError) as caught:
                customer.read_api_key(path=missing, environ={})
        message = str(caught.exception)
        self.assertIn(customer.API_KEY_ENV, message)
        self.assertIn("absent", message)

    def test_empty_file_is_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "key"
            path.write_text("\n", encoding="utf-8")
            with self.assertRaises(customer.BenchConfigurationError):
                customer.read_api_key(path=path, environ={})

    def test_secret_is_hidden_in_text(self):
        secret = customer.Secret("fake-key-for-tests")
        self.assertEqual(str(secret), "[hidden]")
        self.assertNotIn("fake-key-for-tests", repr(secret))
        self.assertEqual(
            customer.redact("prefix fake-key-for-tests suffix", secret),
            "prefix [hidden] suffix",
        )


class TransportTests(unittest.TestCase):
    def test_headers_and_stable_session(self):
        captured = []

        def transport(url, body, headers, timeout):
            captured.append(
                {
                    "url": url,
                    "body": json.loads(body),
                    "headers": dict(headers),
                }
            )
            return json.dumps(
                {"choices": [{"message": {"role": "assistant", "content": " hello "}}]}
            )

        client = customer.ChatClient(
            "fake-key-for-tests",
            base_url="https://example.invalid/openai/v1",
            transport=transport,
        )
        payload = {"model": "m", "messages": []}
        self.assertEqual(client.complete(payload, session_id="conv-1"), "hello")
        self.assertEqual(client.complete(payload, session_id="conv-1"), "hello")
        self.assertEqual(len(captured), 2)
        first, second = captured
        self.assertEqual(
            first["url"], "https://example.invalid/openai/v1/chat/completions"
        )
        self.assertEqual(first["headers"]["User-Agent"], customer.USER_AGENT)
        self.assertEqual(first["headers"]["x-opencode-session"], "conv-1")
        self.assertEqual(second["headers"]["x-opencode-session"], "conv-1")
        self.assertTrue(
            first["headers"]["Authorization"].startswith("Bearer ")
        )
        self.assertEqual(first["body"], payload)

    def test_empty_completion_reports_reasoning_budget(self):
        def transport(url, body, headers, timeout):
            return json.dumps(
                {"choices": [{"message": {"role": "assistant", "content": ""}}]}
            )

        client = customer.ChatClient("fake-key-for-tests", transport=transport)
        with self.assertRaises(customer.BenchApiError) as caught:
            client.complete({"model": "m", "messages": []}, session_id="conv")
        message = str(caught.exception)
        self.assertIn("reasoning", message)
        self.assertNotIn("fake-key-for-tests", message)

    def test_http_error_hides_the_key(self):
        def transport(url, body, headers, timeout):
            raise customer.BenchApiError(
                429, "key fake-key-for-tests refused", customer.Secret("fake-key-for-tests")
            )

        client = customer.ChatClient("fake-key-for-tests", transport=transport)
        with self.assertRaises(customer.BenchApiError) as caught:
            client.complete({"model": "m", "messages": []}, session_id="conv")
        self.assertNotIn("fake-key-for-tests", str(caught.exception))
        self.assertIn("429", str(caught.exception))


class TranscriptTests(unittest.TestCase):
    def test_transcript_carries_the_join_key_and_messages(self):
        session = customer.Customer(
            make_case(), client=RecordingClient(), harness="harness-a", run=3
        )
        session.next_message()
        session.receive("Agent reply.")
        record = session.transcript()
        self.assertEqual(record["case_id"], "case-001")
        self.assertEqual(record["harness"], "harness-a")
        self.assertEqual(record["run"], 3)
        self.assertEqual(
            record["messages"],
            [
                {"role": "customer", "content": "Where is my order 4471?"},
                {"role": "agent", "content": "Agent reply."},
            ],
        )

    def test_transcript_is_written_as_json(self):
        session = customer.Customer(
            make_case(), client=RecordingClient(), harness="h", run=0
        )
        session.next_message()
        with tempfile.TemporaryDirectory() as directory:
            path = session.save_transcript(Path(directory) / "nested" / "transcript.json")
            written = json.loads(path.read_text(encoding="utf-8"))
        self.assertEqual(written, session.transcript())


if __name__ == "__main__":
    unittest.main()
