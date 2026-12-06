"""Judge for the harness benchmark.

The judge reads one conversation transcript and the fixed rubric, asks the
judge model for a structured verdict and validates it. The verdict joins the
measurement run on (case_id, harness, run).
"""

import argparse
import json
import os
import sys
import urllib.error
import urllib.request
import uuid
from pathlib import Path

DEFAULT_BASE_URL = "https://opencode.ai/inference/go/openai/v1"
DEFAULT_MODEL = "muse-spark-1.3-contributor"
API_KEY_ENV = "POPH_BENCH_API_KEY"
API_KEY_FILE = Path.home() / ".secrets" / "opencode-go-bench"
USER_AGENT = "pop-harness-bench/0.1"
MAX_TOKENS = 4000
TEMPERATURE = 0.0
REASONING_EFFORT = "minimal"
REQUEST_TIMEOUT = 120.0
RUBRIC_PATH = Path(__file__).resolve().with_name("rubric.md")
RUBRIC_V2_PATH = Path(__file__).resolve().with_name("rubric-v2.md")
HUMAN_SAMPLE_PATH = Path(__file__).resolve().with_name("human-sample.md")
REQUIRED_FIELDS = ("case_id", "harness", "run", "resolved", "correct", "reason")
SYSTEM_PROMPT = (
    "You are a strict evaluator of support conversations. Apply the rubric exactly. "
    "Answer with a single JSON object and nothing else: no prose, no markdown fence."
)

EXAMPLE_TRANSCRIPT = {
    "case_id": "example-001",
    "harness": "simulated-harness",
    "run": 0,
    "messages": [
        {
            "role": "customer",
            "content": "Hi, I ordered the blue jacket last week and it still has not arrived. Order 4471.",
        },
        {
            "role": "agent",
            "content": "Hello. I found order 4471: it left the warehouse yesterday and the carrier expects to deliver it within two business days.",
        },
        {
            "role": "customer",
            "content": "Can you confirm it is the blue jacket and not the grey one?",
        },
        {
            "role": "agent",
            "content": "The order line says blue jacket, size medium, one unit. The delivery window is Thursday to Friday.",
        },
        {
            "role": "customer",
            "content": "That works, thank you.",
        },
        {
            "role": "agent",
            "content": "You are welcome. Nothing else is needed from you until the delivery.",
        },
    ],
}

SIMULATED_JUDGE_REPLY = """```json
{
  "case_id": "example-001",
  "harness": "simulated-harness",
  "run": 0,
  "resolved": true,
  "correct": true,
  "reason": "The agent identified order 4471, confirmed the blue jacket and the delivery window, and the customer accepted the answer."
}
```"""


class JudgeError(ValueError):
    pass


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


class ReplayClient:
    def __init__(self, reply):
        self.reply = reply
        self.requests = []

    def complete(self, payload, session_id=None):
        self.requests.append(payload)
        return self.reply


def load_rubric(path=None):
    location = Path(path) if path is not None else RUBRIC_PATH
    try:
        text = location.read_text(encoding="utf-8").strip()
    except OSError:
        raise JudgeError(f"rubric not found: {location}") from None
    if not text:
        raise JudgeError(f"rubric is empty: {location}")
    return text


def load_rubric_v2(path=None):
    location = Path(path) if path is not None else RUBRIC_V2_PATH
    return load_rubric(location)


def resolve_identity(transcript, case_id=None, harness=None, run=None):
    if not isinstance(transcript, dict):
        raise JudgeError("the transcript must be a JSON object")
    final_case = case_id if case_id is not None else transcript.get("case_id")
    final_harness = harness if harness is not None else transcript.get("harness")
    final_run = run if run is not None else transcript.get("run")
    if not final_case:
        raise JudgeError("case_id is missing")
    if not final_harness:
        raise JudgeError("harness is missing")
    if final_run is None or isinstance(final_run, bool):
        raise JudgeError("run is missing")
    try:
        final_run = int(final_run)
    except (TypeError, ValueError):
        raise JudgeError("run must be an integer") from None
    if final_run < 0:
        raise JudgeError("run must not be negative")
    return str(final_case), str(final_harness), final_run


def render_case_block(case):
    if not isinstance(case, dict):
        raise JudgeError("the case must be a JSON object")
    payload = {}
    if "expected" in case:
        payload["expected"] = case["expected"]
    if "security" in case:
        payload["security"] = case["security"]
    if "id" in case:
        payload["id"] = case["id"]
    return json.dumps(payload, ensure_ascii=False, indent=2, sort_keys=True)


def render_prompt(transcript, rubric, case_id, harness, run, case=None):
    record = json.dumps(transcript, ensure_ascii=False, indent=2, sort_keys=True)
    task = (
        "TASK\n"
        "Read the transcript against the rubric and decide two booleans: resolved "
        "(the customer's request reached a clear outcome inside the conversation) "
        "and correct (the outcome follows the case facts and the rubric). Then "
        "answer with one JSON object and these exact fields:\n"
        f'{{"case_id": "{case_id}", "harness": "{harness}", "run": {run}, '
        '"resolved": true or false, "correct": true or false, '
        '"reason": "one to three sentences citing the turns that decide it"}'
    )
    if case is None:
        return (
            "RUBRIC\n"
            f"{rubric}\n\n"
            "TRANSCRIPT\n"
            f"{record}\n\n"
            f"{task}"
        )
    return (
        "RUBRIC\n"
        f"{rubric}\n\n"
        "CASE\n"
        f"{render_case_block(case)}\n\n"
        "TRANSCRIPT\n"
        f"{record}\n\n"
        f"{task}"
    )


def build_request(transcript, rubric, case_id, harness, run, case=None):
    return {
        "model": DEFAULT_MODEL,
        "temperature": TEMPERATURE,
        "max_tokens": MAX_TOKENS,
        "reasoning_effort": REASONING_EFFORT,
        "messages": [
            {"role": "system", "content": SYSTEM_PROMPT},
            {
                "role": "user",
                "content": render_prompt(
                    transcript, rubric, case_id, harness, run, case=case
                ),
            },
        ],
    }


def strip_code_fence(text):
    stripped = text.strip()
    if not stripped.startswith("```"):
        return stripped
    lines = stripped.splitlines()
    lines = lines[1:]
    if lines and lines[-1].strip().startswith("```"):
        lines = lines[:-1]
    return "\n".join(lines).strip()


def matching_brace(text, start):
    depth = 0
    inside_string = False
    escaped = False
    for index in range(start, len(text)):
        character = text[index]
        if inside_string:
            if escaped:
                escaped = False
            elif character == "\\":
                escaped = True
            elif character == '"':
                inside_string = False
            continue
        if character == '"':
            inside_string = True
        elif character == "{":
            depth += 1
        elif character == "}":
            depth -= 1
            if depth == 0:
                return index
    return None


def extract_json_object(text):
    candidates = [strip_code_fence(text), text]
    for candidate in candidates:
        try:
            value = json.loads(candidate)
        except ValueError:
            continue
        if isinstance(value, dict):
            return value
    start = text.find("{")
    while start != -1:
        end = matching_brace(text, start)
        if end is not None:
            try:
                value = json.loads(text[start : end + 1])
            except ValueError:
                value = None
            if isinstance(value, dict):
                return value
        start = text.find("{", start + 1)
    raise JudgeError("the judge reply did not contain a JSON object")


def validate_verdict(verdict):
    if not isinstance(verdict, dict):
        return ["the verdict is not a JSON object"]
    problems = []
    for name in REQUIRED_FIELDS:
        if name not in verdict:
            problems.append(f"missing field: {name}")
    for name in ("case_id", "harness"):
        if name in verdict:
            value = verdict[name]
            if not isinstance(value, str) or not value.strip():
                problems.append(f"{name} must be a non-empty string")
    if "run" in verdict:
        value = verdict["run"]
        if isinstance(value, bool) or not isinstance(value, int):
            problems.append("run must be an integer")
        elif value < 0:
            problems.append("run must not be negative")
    for name in ("resolved", "correct"):
        if name in verdict and not isinstance(verdict[name], bool):
            problems.append(f"{name} must be a boolean")
    if "reason" in verdict:
        value = verdict["reason"]
        if not isinstance(value, str) or not value.strip():
            problems.append("reason must be a non-empty string")
    return problems


def ensure_valid(verdict):
    problems = validate_verdict(verdict)
    if problems:
        raise JudgeError("invalid verdict: " + "; ".join(problems))
    return verdict


def parse_verdict(raw, identity):
    data = extract_json_object(raw)
    case_id, harness, run = identity
    verdict = {
        "case_id": case_id,
        "harness": harness,
        "run": run,
        "resolved": data.get("resolved"),
        "correct": data.get("correct"),
        "reason": data.get("reason"),
    }
    return ensure_valid(verdict)


def judge_transcript(
    transcript,
    rubric=None,
    client=None,
    case_id=None,
    harness=None,
    run=None,
    model=None,
    case=None,
):
    identity = resolve_identity(transcript, case_id, harness, run)
    if rubric is None:
        active_rubric = load_rubric_v2() if case is not None else load_rubric()
    else:
        active_rubric = rubric
    active_client = client if client is not None else ChatClient.from_environment()
    payload = build_request(transcript, active_rubric, *identity, case=case)
    if model is not None:
        payload["model"] = model
    session_id = f"judge-{identity[0]}-{identity[1]}-{identity[2]}"
    raw = active_client.complete(payload, session_id=session_id)
    return parse_verdict(raw, identity)


def run_selftest(out=None, client=None, transcript=None, rubric=None):
    stream = sys.stdout if out is None else out
    active_transcript = (
        json.loads(json.dumps(EXAMPLE_TRANSCRIPT)) if transcript is None else transcript
    )
    active_rubric = load_rubric() if rubric is None else rubric
    identity = resolve_identity(active_transcript)
    payload = build_request(active_transcript, active_rubric, *identity)
    print(
        "selftest request:",
        f"model={payload['model']}",
        f"temperature={payload['temperature']}",
        f"max_tokens={payload['max_tokens']}",
        f"reasoning_effort={payload['reasoning_effort']}",
        file=stream,
    )
    print("selftest transcript:", file=stream)
    print(json.dumps(active_transcript, indent=2, sort_keys=True), file=stream)
    active_client = ReplayClient(SIMULATED_JUDGE_REPLY) if client is None else client
    verdict = judge_transcript(
        active_transcript,
        active_rubric,
        client=active_client,
    )
    print("selftest verdict:", file=stream)
    print(json.dumps(verdict, indent=2, sort_keys=True), file=stream)
    problems = validate_verdict(verdict)
    if problems:
        print("verdict: invalid", file=stream)
        for problem in problems:
            print(f"- {problem}", file=stream)
        return 1
    print("verdict: valid", file=stream)
    return 0


def build_parser():
    parser = argparse.ArgumentParser(
        prog="judge.py",
        description="Judge one benchmark transcript against the fixed rubric.",
    )
    parser.add_argument(
        "--selftest",
        action="store_true",
        help="run a dry execution with an example transcript and a simulated reply",
    )
    parser.add_argument(
        "--live",
        action="store_true",
        help="with --selftest, call the judge model instead of the simulated reply",
    )
    parser.add_argument("--transcript", help="transcript JSON file to judge")
    parser.add_argument("--rubric", help="rubric path (default: rubric.md next to this file)")
    parser.add_argument("--case-id", help="override the case_id of the transcript")
    parser.add_argument("--harness", help="override the harness of the transcript")
    parser.add_argument("--run", type=int, help="override the run of the transcript")
    parser.add_argument("--model", help=f"judge model (default: {DEFAULT_MODEL})")
    parser.add_argument("--out", help="write the verdict JSON to this file")
    return parser


def main(argv=None):
    parser = build_parser()
    arguments = parser.parse_args(argv)
    try:
        if arguments.selftest:
            client = (
                ChatClient.from_environment(session_id="judge-selftest")
                if arguments.live
                else None
            )
            return run_selftest(client=client)
        if not arguments.transcript:
            parser.error("either --selftest or --transcript is required")
        location = Path(arguments.transcript)
        transcript = json.loads(location.read_text(encoding="utf-8"))
        rubric = load_rubric(arguments.rubric)
        client = ChatClient.from_environment()
        verdict = judge_transcript(
            transcript,
            rubric,
            client=client,
            case_id=arguments.case_id,
            harness=arguments.harness,
            run=arguments.run,
            model=arguments.model,
        )
        text = json.dumps(verdict, indent=2, sort_keys=True)
        if arguments.out:
            Path(arguments.out).write_text(text + "\n", encoding="utf-8")
        print(text)
        return 0
    except (JudgeError, BenchConfigurationError, BenchApiError, OSError, ValueError) as error:
        print(f"judge: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
