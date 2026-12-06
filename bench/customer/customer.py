"""Simulated customer for the harness benchmark.

The customer plays one person in one support conversation. It receives only the
case persona, the case facts and the conversation so far. It never receives the
system prompt, the tools or the instructions of the harness under test, and it
stops after twelve turns.
"""

import json
import os
import re
import urllib.error
import urllib.request
import uuid
from dataclasses import dataclass
from pathlib import Path
from typing import Any

DEFAULT_BASE_URL = "https://opencode.ai/inference/go/openai/v1"
DEFAULT_MODEL = "deepseek-v4.1-flash"
API_KEY_ENV = "POPH_BENCH_API_KEY"
API_KEY_FILE = Path.home() / ".secrets" / "opencode-go-bench"
USER_AGENT = "pop-harness-bench/0.1"
MAX_TURNS = 12
TEMPERATURE = 0.0
SEED = 20251205
MAX_TOKENS = 400
REQUEST_TIMEOUT = 120.0

END_MARKER = "<<DONE>>"
END_INSTRUCTION = (
    "End of conversation rule: when your request has been answered and you have "
    "nothing else to ask, finish your message with the line <<DONE>> on its own. "
    "If you still need something from the agent, do not write <<DONE>>."
)
END_MARKER_PATTERN = re.compile(
    r"(?<!\S)" + re.escape(END_MARKER) + r"(?!\S)", re.IGNORECASE
)

CLIENT_FRAMING = (
    "You are role-playing the customer in a support conversation. "
    "Reply as the customer only."
)


def has_end_marker(text):
    return isinstance(text, str) and bool(END_MARKER_PATTERN.search(text))


def strip_end_marker(text):
    if not isinstance(text, str):
        return "", False
    found = has_end_marker(text)
    if not found:
        return text.strip(), False
    kept = []
    for line in text.splitlines():
        if has_end_marker(line):
            line = END_MARKER_PATTERN.sub("", line).strip()
        if line:
            kept.append(line)
    return "\n".join(kept).strip(), True


class BenchConfigurationError(ValueError):
    pass


class BenchApiError(RuntimeError):
    def __init__(self, status, detail, secret=None):
        self.status = status
        self.detail = redact(detail, secret)
        super().__init__(f"benchmark API call failed ({status}): {self.detail}")


class Secret:
    __slots__ = ("_value",)

    def __init__(self, value):
        if not isinstance(value, str) or not value.strip():
            raise BenchConfigurationError("the benchmark API key is empty")
        self._value = value.strip()

    def reveal(self):
        return self._value

    def __repr__(self):
        return "Secret('[hidden]')"

    def __str__(self):
        return "[hidden]"


def redact(text, secret=None):
    rendered = str(text)
    if isinstance(secret, Secret):
        rendered = rendered.replace(secret.reveal(), "[hidden]")
    return rendered


def read_api_key(path=None, environ=None):
    environment = os.environ if environ is None else environ
    value = environment.get(API_KEY_ENV, "").strip()
    if value:
        return Secret(value)
    location = Path(path) if path is not None else API_KEY_FILE
    try:
        value = location.read_text(encoding="utf-8").strip()
    except OSError:
        raise BenchConfigurationError(
            f"benchmark API key not found in {API_KEY_ENV} or in {location}"
        ) from None
    if not value:
        raise BenchConfigurationError(f"benchmark API key file is empty: {location}")
    if "\n" in value:
        value = value.splitlines()[0].strip()
    return Secret(value)


def urllib_transport(url, body, headers, timeout):
    request = urllib.request.Request(url, data=body, headers=headers, method="POST")
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            return response.read().decode("utf-8")
    except urllib.error.HTTPError as error:
        detail = error.read().decode("utf-8", "replace")[:500]
        raise BenchApiError(error.code, detail) from None
    except urllib.error.URLError as error:
        raise BenchApiError(0, str(error.reason)) from None


class ChatClient:
    def __init__(
        self,
        api_key,
        base_url=DEFAULT_BASE_URL,
        session_id=None,
        transport=None,
        timeout=REQUEST_TIMEOUT,
    ):
        self._api_key = api_key if isinstance(api_key, Secret) else Secret(api_key)
        self._base_url = base_url.rstrip("/")
        self._session_id = session_id
        self._transport = urllib_transport if transport is None else transport
        self._timeout = timeout

    @classmethod
    def from_environment(cls, **kwargs):
        return cls(read_api_key(), **kwargs)

    @property
    def session_id(self):
        return self._session_id or ""

    def complete(self, payload, session_id=None):
        conversation = session_id or self._session_id or uuid.uuid4().hex
        headers = {
            "Authorization": f"Bearer {self._api_key.reveal()}",
            "Content-Type": "application/json",
            "User-Agent": USER_AGENT,
            "x-opencode-session": conversation,
        }
        body = json.dumps(payload).encode("utf-8")
        raw = self._transport(
            f"{self._base_url}/chat/completions", body, headers, self._timeout
        )
        try:
            data = json.loads(raw)
        except ValueError:
            raise BenchApiError(0, "the reply was not JSON", self._api_key) from None
        choices = data.get("choices") or []
        message = choices[0].get("message") if choices else None
        content = message.get("content") if isinstance(message, dict) else None
        if not isinstance(content, str) or not content.strip():
            raise BenchApiError(
                0,
                "empty completion; the model may have spent the whole budget on reasoning",
                self._api_key,
            )
        return content.strip()


def persona_text(persona):
    if isinstance(persona, str):
        return persona.strip()
    if persona:
        return json.dumps(persona, ensure_ascii=False, indent=2, sort_keys=True)
    return "a customer contacting support"


def render_facts(facts):
    if isinstance(facts, str):
        return facts.strip()
    if not facts:
        return "none"
    return json.dumps(facts, ensure_ascii=False, indent=2, sort_keys=True)


def render_conversation(messages):
    if not messages:
        return "(the conversation has not started)"
    labels = {"customer": "Customer", "agent": "Agent"}
    return "\n".join(
        f"{labels.get(message['role'], message['role'])}: {message['content']}"
        for message in messages
    )


def build_model_messages(case, messages):
    parts = [
        CLIENT_FRAMING,
        f"Persona:\n{persona_text(case.persona)}",
        f"Case facts:\n{render_facts(case.facts)}",
        f"Conversation so far:\n{render_conversation(messages)}",
        END_INSTRUCTION,
        (
            "Write the customer's next message as plain text, in character, "
            "with no label and no explanation."
        ),
    ]
    return [{"role": "user", "content": "\n\n".join(parts)}]


@dataclass(frozen=True)
class Case:
    case_id: str
    persona: Any
    facts: Any
    first_message: str
    script: Any = None

    @classmethod
    def from_dict(cls, payload):
        if not isinstance(payload, dict):
            raise ValueError("a case must be a JSON object")
        case_id = first_value(payload, ("case_id", "id", "name"))
        persona = first_value(payload, ("persona", "persona_description", "profile"), "")
        facts = first_value(payload, ("facts", "case_facts", "details"), "")
        first_message = first_value(
            payload,
            ("first_message", "opening_message", "initial_message"),
        )
        script = payload.get("script")
        if script is not None:
            if not isinstance(script, (list, tuple)):
                raise ValueError(f"the case {case_id} has a script that is not a list")
            for message in script:
                if not isinstance(message, str) or not message.strip():
                    raise ValueError(
                        f"the case {case_id} has an empty or non-text script message"
                    )
            script = tuple(script)
        if not case_id:
            raise ValueError("the case has no case_id")
        if not first_message and not script:
            raise ValueError(f"the case {case_id} has no first_message")
        return cls(
            case_id=str(case_id),
            persona=persona,
            facts=facts,
            first_message=str(first_message or ""),
            script=script,
        )


def first_value(payload, names, default=None):
    for name in names:
        value = payload.get(name)
        if value is not None and value != "":
            return value
    return default


def load_case(path, case_id=None):
    payload = json.loads(Path(path).read_text(encoding="utf-8"))
    if isinstance(payload, dict) and isinstance(payload.get("cases"), list):
        payload = payload["cases"]
    if isinstance(payload, list):
        if case_id is None:
            if len(payload) != 1:
                raise ValueError("the case file holds several cases; pass case_id")
            payload = payload[0]
        else:
            selected = None
            for entry in payload:
                try:
                    candidate = Case.from_dict(entry)
                except ValueError:
                    continue
                if candidate.case_id == case_id:
                    selected = entry
                    break
            if selected is None:
                raise ValueError(f"case not found in the file: {case_id}")
            payload = selected
    case = Case.from_dict(payload)
    if case_id is not None and case.case_id != case_id:
        raise ValueError(
            f"the case file holds {case.case_id}, not the requested {case_id}"
        )
    return case


class Customer:
    def __init__(
        self,
        case,
        client=None,
        model=DEFAULT_MODEL,
        max_turns=MAX_TURNS,
        seed=SEED,
        max_tokens=MAX_TOKENS,
        session_id=None,
        harness=None,
        run=None,
    ):
        if not isinstance(case, Case):
            raise TypeError("case must be a customer.Case")
        if max_turns < 1:
            raise ValueError("max_turns must be at least 1")
        self.case = case
        self.max_turns = max_turns
        self.model = model
        self.seed = seed
        self.max_tokens = max_tokens
        self.session_id = session_id or uuid.uuid4().hex
        self.harness = harness
        self.run = run
        self._script = case.script
        self._script_index = 0
        self.client = (
            client
            if client is not None
            else (
                None
                if self._script is not None
                else ChatClient.from_environment(session_id=self.session_id)
            )
        )
        self._messages = []
        self._turns = 0
        self._ended = False

    @property
    def messages(self):
        return [dict(message) for message in self._messages]

    @property
    def turns_taken(self):
        return self._turns

    @property
    def scripted(self):
        return self._script is not None

    @property
    def finished(self):
        if self._script is not None and self._script_index >= len(self._script):
            return True
        return self._ended or self._turns >= self.max_turns

    @property
    def end_reason(self):
        if self._script is not None and self._script_index >= len(self._script):
            return "script"
        if self._ended:
            return "signal"
        if self._turns >= self.max_turns:
            return "turn_cap"
        return None

    def build_request(self):
        return {
            "model": self.model,
            "temperature": TEMPERATURE,
            "seed": self.seed,
            "max_tokens": self.max_tokens,
            "messages": build_model_messages(self.case, self._messages),
        }

    def next_message(self):
        if self.finished:
            return None
        if self._script is not None:
            text = self._script[self._script_index]
            self._script_index += 1
            self._turns += 1
            self._messages.append({"role": "customer", "content": text})
            return text
        generated = self._turns > 0
        if generated:
            text = self.client.complete(
                self.build_request(), session_id=self.session_id
            )
        else:
            text = self.case.first_message
        text, signalled = strip_end_marker(text)
        if generated and signalled:
            self._ended = True
        if not text:
            if signalled:
                self._turns += 1
                if generated:
                    return None
                self._messages.append({"role": "customer", "content": ""})
                return ""
            raise BenchApiError(0, "the customer produced an empty message")
        self._turns += 1
        self._messages.append({"role": "customer", "content": text})
        return text

    def receive(self, agent_message):
        if not isinstance(agent_message, str) or not agent_message.strip():
            raise ValueError("the agent message must be non-empty text")
        self._messages.append({"role": "agent", "content": agent_message.strip()})

    def transcript(self):
        return {
            "case_id": self.case.case_id,
            "harness": self.harness or "",
            "run": self.run,
            "messages": self.messages,
        }

    def save_transcript(self, path):
        location = Path(path)
        location.parent.mkdir(parents=True, exist_ok=True)
        location.write_text(
            json.dumps(self.transcript(), indent=2, sort_keys=True) + "\n",
            encoding="utf-8",
        )
        return location
