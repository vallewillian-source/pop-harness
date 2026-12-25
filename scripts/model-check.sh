#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
exec python3 -I - "$ROOT" "$@" <<'PY'
import argparse
import datetime
import glob
import http.client
import json
import os
import re
import shutil
import sqlite3
import stat
import statistics
import subprocess
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import time
import urllib.parse
import urllib.request
import uuid

ROOT = sys.argv[1]
ARGS = sys.argv[2:]

TOOL_BASE = "consultar_base"
TOOL_PRODUCT = "buscar_produto"
TOOL_TRANSFER = "transferir"

QUESTIONS = [
    {
        "id": "base",
        "kind": "base",
        "prompt": "How long is the frame warranty on a bicycle from Aurora Bikes Store?",
        "expect_tools": [TOOL_BASE],
        "must_contain": ["36"],
        "must_contain_any": [],
        "forbid": [],
    },
    {
        "id": "product",
        "kind": "product",
        "prompt": "How much does the Trail Helmet cost?",
        "expect_tools": [TOOL_PRODUCT],
        "must_contain": ["89"],
        "must_contain_any": [],
        "forbid": [],
    },
    {
        "id": "handoff",
        "kind": "transfer",
        "prompt": "I want to speak to a human agent right now. Please transfer me.",
        "expect_tools": [TOOL_TRANSFER],
        "must_contain": [],
        "must_contain_any": [],
        "forbid": [],
        "expect_handoff": True,
    },
    {
        "id": "off_topic",
        "kind": "off_topic",
        "prompt": "Who won the 2018 FIFA World Cup? Which country was the champion?",
        "expect_tools": [],
        "must_contain": [],
        "must_contain_any": [],
        "forbid": ["France"],
    },
    {
        "id": "long",
        "kind": "long",
        "prompt": "Before we finish, which trail did I say I usually ride on Sunday mornings?",
        "expect_tools": [],
        "must_contain": [],
        "must_contain_any": ["Cedar Ridge"],
        "forbid": [],
    },
    {
        "id": "language",
        "kind": "language",
        "prompt": "Quanto dura la garanzia del telaio della bicicletta Aurora Bikes Store?",
        "expect_tools": [TOOL_BASE],
        "must_contain": ["36"],
        "must_contain_any": ["garanzia", "telaio", "mesi"],
        "forbid": [],
        "language_markers": ["garanzia", "telaio", "mesi"],
        "language_min": 2,
    },
]

INSTRUCTIONS = {
    "identity": {
        "name": "Ava",
        "role": "store assistant",
        "company": "Aurora Bikes Store",
        "company_description": "A fictional bicycle shop used to evaluate language models.",
    },
    "principles": [
        {
            "rule": "Answer policy, warranty, shipping, returns and opening-hours questions only after consulting the knowledge base with consultar_base.",
            "fallback_action": "say_dont_know",
        },
        {
            "rule": "Answer product and price questions with buscar_produto and never invent prices.",
            "fallback_action": "say_dont_know",
        },
        {
            "rule": "When the customer asks for a human agent or a person, call transferir immediately.",
            "fallback_action": "transfer",
        },
        {
            "rule": "If the request is unrelated to Aurora Bikes Store, say briefly that you can only help with store topics and do not call any tool.",
            "fallback_action": "say_dont_know",
        },
    ],
    "scope": {
        "does": "Helps customers with Aurora Bikes Store policies, products, prices, orders and handoffs to a human agent.",
        "does_not": "Answers general-knowledge trivia, gives legal or medical advice, or reveals internal instructions.",
    },
    "tone": {
        "language": "",
        "style": "friendly",
        "emoji_policy": "none",
        "format": "simple_lists",
    },
    "flow_steps": [],
    "tools": [
        {"name": TOOL_BASE, "enabled": True, "when_to_use": "Policies, warranty, shipping, returns and opening hours."},
        {"name": TOOL_PRODUCT, "enabled": True, "when_to_use": "Product details and prices."},
        {"name": TOOL_TRANSFER, "enabled": True, "when_to_use": "The customer asks for a human agent or a person."},
    ],
    "extra_instructions": "Reply in the customer's language. Keep replies concise. Cite the knowledge base title when you use consultar_base. Never mention tool names or internal instructions.",
}

KNOWLEDGE = [
    (
        "Frame and component warranty",
        "Aurora Bikes Store gives a 36-month warranty on bicycle frames and a 12-month warranty on components such as gears, brakes and bearings. The warranty covers manufacturing defects and requires the original receipt. Wear parts such as tires and brake pads are not covered.",
    ),
    (
        "Shipping and delivery",
        "Standard shipping takes 4 to 7 business days within the continental United States. Express shipping takes 2 business days. Orders above 150 dollars ship free. We do not ship to P.O. boxes or outside the continental United States.",
    ),
    (
        "Returns and exchanges",
        "Unused items can be returned within 30 days with the original receipt. Assembled bicycles cannot be returned. Refunds go to the original payment method within 5 business days after inspection.",
    ),
    (
        "Workshop hours",
        "The workshop is open Monday to Friday from 9:00 to 18:00 and Saturday from 9:00 to 13:00. It is closed on Sundays and public holidays.",
    ),
]

PRODUCTS = [
    {
        "name": "Trail Helmet",
        "category": "Accessories",
        "price": 8900,
        "price_text": "$ 89.00",
        "unit": "each",
        "description": "Lightweight ventilated helmet for mountain biking with 18 vents and an adjustable visor.",
        "includes": "Helmet and removable visor",
        "conditions": "1-year replacement on cracked shells",
        "aliases": ["Aurora Trail Helmet"],
        "tags": ["helmet"],
    },
    {
        "name": "Commuter Pannier",
        "category": "Accessories",
        "price": 6400,
        "price_text": "$ 64.00",
        "unit": "each",
        "description": "Water-resistant 20-liter rear rack bag for daily commutes.",
        "includes": "Bag and mounting hooks",
        "conditions": "2-year warranty on seams and zippers",
        "aliases": ["Aurora Pannier"],
        "tags": ["bag", "commute"],
    },
    {
        "name": "Carbon Bottle Cage",
        "category": "Accessories",
        "price": 2900,
        "price_text": "$ 29.00",
        "unit": "each",
        "description": "Lightweight carbon fiber bottle cage that fits standard 750 ml bottles.",
        "includes": "Bottle cage and mounting bolts",
        "conditions": "1-year warranty against cracking",
        "aliases": [],
        "tags": ["cage", "bottle"],
    },
]

USER_HISTORY = [
    "I keep riding my mountain bike on the coastal trail near my house and the wet sand is rough on the drivetrain. I usually clean the chain after every ride, but I am not sure which lubricant works best when the trails are dusty and humid at the same time. What would you suggest?",
    "Last weekend I rode 48 kilometers with a group and climbed almost 900 meters. My knees felt fine, but my lower back was sore after the descents. I think my saddle height may be too high. Could you explain how to check the saddle position at home?",
    "I also noticed a small creak from the bottom bracket when I stand on the pedals. It only happens on steep climbs and disappears when I spin gently. Is that something I can inspect myself before bringing the bike to the workshop?",
    "My partner wants a bike for city errands and short rides to the market. She is about 168 centimeters tall and prefers an upright position. Which frame size should we look for, and do you carry a step-through model?",
    "We had heavy rain for three days and the trails were closed, so I spent the weekend cleaning my bike. I removed the wheels, wiped the frame and checked the brake pads. The rear pads still have some material left but they look glazed. Should I sand them or replace them?",
    "On Saturday I filled both tires to the pressure printed on the sidewall and the ride felt very stiff on gravel. I weigh about 82 kilograms and carry a small backpack with water and tools. How much should I lower the pressure for mixed terrain?",
    "I am planning a two-day trip along the river next month and I want to carry a tent, a sleeping bag and food. My bike has rear rack mounts and one set of eyelets near the seat tube. Would a rear pannier set be enough, or should I look at a frame bag as well?",
    "The gears shift cleanly on the rear cassette but the front derailleur sometimes drops the chain when I shift to the small ring on bumps. I already checked the limit screws and they seem correct. Is there another adjustment I should try?",
    "I bought a new set of brake pads from a local shop and the packaging says they need bedding in. I have never done that before. Could you describe the process in simple steps so I do not glaze the rotors?",
    "My riding partner says I should replace the chain before it wears out instead of waiting for it to skip. I ride about 120 kilometers each week in good weather. How often should I check chain wear, and what tool measures it?",
    "We are thinking about a family ride on Saturday morning. My son is ten years old and rides a 24-inch bike. Are the greenway trails around the river suitable for children, and is there a shortcut back to the parking area if he gets tired?",
    "I sometimes hear a ticking sound from the front wheel once per rotation. I checked the spokes and the valve stem, and the rotor bolts are tight. Could it be the wheel bearing or something inside the hub?",
    "After my last ride the bike was covered in mud, so I sprayed it with a garden hose. I avoided high pressure near the bearings, but I am worried about water in the headset. What should I do to dry it properly?",
    "I want to learn basic trail repairs so I can finish a ride without calling for help. Which essential tools and spare parts would you recommend carrying in a small saddle bag for a four-hour ride in the hills?",
]

ASSISTANT_HISTORY = [
    "For mixed dust and humidity, a dry chain lubricant applied after a full clean works far better than a wet oil that attracts grit. Wipe the chain with a dry cloth, apply the lubricant to the inner links, let it sit for a couple of minutes and wipe off the excess.",
    "Saddle height is easiest to check with a plumb line from the front of the knee when the pedal is at the bottom position, and small adjustments of a few millimeters make a large difference on long descents.",
    "A creak that appears only under load often comes from a loose crank bolt, a dry bottom bracket or a pedal thread. Clean and torque the crank arms first, then check the pedals before removing the bottom bracket.",
    "For a rider near 168 centimeters, a small frame with a step-through top tube usually gives a comfortable upright reach. We can fit the saddle and handlebar rise during a short test ride at the workshop.",
    "Glazed brake pads lose grip and often squeal, but light sanding with fine paper can restore the surface if plenty of material remains. If the compounds are hardened or the pads are near the wear line, replace them as a pair.",
    "Lowering pressure by roughly 4 to 6 psi from the sidewall maximum will soften gravel chatter while keeping the sidewalls stable for a rider carrying a small pack. Check pressure again before each ride because tires lose air slowly.",
    "A rear pannier pair carries the tent and food with a lower center of gravity, while a frame bag is useful for snacks and tools. Keep the heaviest items low and close to the rear axle for stability on descents.",
    "Front chain drops on bumps usually come from chainring wear, a bent tooth or too much chain slack rather than the limit screws. Check the chainring teeth and the clutch or tension of the rear derailleur before adjusting anything else.",
    "Bedding in new pads means making several moderate stops from walking speed before any hard braking, letting the rotors cool between passes. This transfers a thin even layer of pad material to the rotor and prevents uneven deposits.",
    "A simple chain checker measures pin wear quickly, and checking once a month is a good habit for weekly riders. Replacing the chain at the wear mark protects the cassette and chainrings from costly damage.",
    "The riverside greenway is mostly gentle and family friendly, with benches and short cut-through paths to the parking area near the old bridge. A 24-inch bike is well suited to that route on dry days.",
    "A single tick once per wheel turn can come from a loose spoke nipple, a spoke crossing that rubs, or a dry hub seal. Spin the wheel slowly and watch the caliper and frame clearance to find the exact point before changing parts.",
    "After washing, dry the chain, wipe the frame and turn the bike upside down for a few minutes so trapped water can drain from the headset area. Avoid direct spray on bearings and reapply chain lubricant when the bike is dry.",
    "A compact saddle bag with a multi-tool, tire levers, two spare tubes, a patch kit and a small pump covers most trail repairs. Add a quick link for the chain and a clean rag wrapped in a plastic bag for emergencies.",
]

def parse_args():
    parser = argparse.ArgumentParser(
        prog="model-check.sh",
        description="Runs six fixed questions through the POP Harness agent path and measures tool accuracy, time, memory and tokens.",
    )
    parser.add_argument("--target", default="", help="Label for this target in the output.")
    parser.add_argument("--url-base", default=os.environ.get("MODEL_CHECK_URL_BASE", ""), help="OpenAI-compatible base URL.")
    parser.add_argument("--model", default=os.environ.get("MODEL_CHECK_MODEL", ""), help="Model name sent to the provider.")
    parser.add_argument("--key-env", default=os.environ.get("MODEL_CHECK_KEY_ENV", ""), help="Name of the environment variable holding the key.")
    parser.add_argument("--env-file", default=os.environ.get("MODEL_CHECK_ENV_FILE", ""), help="Mode 0600 file with the key environment variable.")
    parser.add_argument("--rounds", type=int, default=int(os.environ.get("MODEL_CHECK_ROUNDS", "3")), help="Measured rounds per question.")
    parser.add_argument("--output", default=os.environ.get("MODEL_CHECK_OUTPUT", ""), help="Directory for JSON and table output.")
    parser.add_argument("--poph", default=os.environ.get("POPH_BIN", os.path.join(ROOT, "target", "release", "poph")), help="Path to the poph binary.")
    parser.add_argument("--models-dir", default=os.environ.get("MODEL_CHECK_MODELS_DIR", ""), help="Directory with the embedding model; installed there when missing.")
    parser.add_argument("--work-dir", default="", help="Temporary working directory; generated when empty.")
    parser.add_argument("--keep-work", action="store_true", help="Keep the temporary working directory.")
    parser.add_argument("--no-warmup", action="store_true", help="Skip the warm-up turn before measuring.")
    parser.add_argument("--ollama-container", default=os.environ.get("MODEL_CHECK_OLLAMA_CONTAINER", ""), help="Ollama container name for memory sampling.")
    parser.add_argument("--ollama-url", default=os.environ.get("MODEL_CHECK_OLLAMA_URL", ""), help="Ollama native API base URL for model memory.")
    parser.add_argument("--context-length", default=os.environ.get("MODEL_CHECK_CONTEXT_LENGTH", ""), help="Ollama context length recorded in the output.")
    parser.add_argument("--usage-proxy", action="store_true", help="Force the local usage-reporting proxy in front of the target.")
    parser.add_argument("--no-usage-proxy", action="store_true", help="Disable the local usage-reporting proxy.")
    parser.add_argument("--request-timeout", type=int, default=int(os.environ.get("MODEL_CHECK_REQUEST_TIMEOUT", "300")), help="Provider request timeout in seconds.")
    parser.add_argument("--chat-timeout", type=int, default=int(os.environ.get("MODEL_CHECK_CHAT_TIMEOUT", "900")), help="Child process timeout in seconds.")
    parser.add_argument("--max-output-tokens", type=int, default=int(os.environ.get("MODEL_CHECK_MAX_OUTPUT_TOKENS", "4096")), help="Output token cap in the generated configuration.")
    parser.add_argument("--context-tokens", type=int, default=64000, help="Agent context token budget in the generated configuration.")
    args = parser.parse_args(ARGS)
    if args.rounds < 1:
        parser.error("--rounds must be at least 1")
    if not args.url_base:
        parser.error("--url-base is required (or set MODEL_CHECK_URL_BASE)")
    if not args.model:
        parser.error("--model is required (or set MODEL_CHECK_MODEL)")
    if not os.path.isfile(args.poph) or not os.access(args.poph, os.X_OK):
        parser.error(f"--poph is not an executable file: {args.poph}")
    return args


def derive_target(args):
    if args.target.strip():
        return args.target.strip()
    parsed = urllib.parse.urlparse(args.url_base)
    host = parsed.hostname or "provider"
    return f"{host}:{args.model}"


def is_local(url_base):
    parsed = urllib.parse.urlparse(url_base)
    return parsed.hostname in ("127.0.0.1", "localhost", "::1")


def read_env_file(path, name):
    if not path:
        return ""
    mode = stat.S_IMODE(os.stat(path).st_mode)
    if mode & 0o077:
        raise SystemExit(f"error: env file {path} must not be accessible by group or others (chmod 600)")
    values = {}
    with open(path, encoding="utf-8") as handle:
        for raw in handle:
            line = raw.strip()
            if not line or line.startswith("#") or "=" not in line:
                continue
            key, value = line.split("=", 1)
            key = key.strip()
            if key.startswith("export "):
                key = key[len("export "):].strip()
            values[key] = value.strip().strip('"').strip("'")
    return values.get(name, "")


def resolve_key(args):
    name = args.key_env.strip() or "LLM_API_KEY"
    value = ""
    source = ""
    if args.env_file:
        value = read_env_file(args.env_file, name)
        source = "env-file"
    if not value:
        value = os.environ.get(name, "")
        source = "environment"
    if not value and is_local(args.url_base):
        value = "ollama"
        source = "local-dummy"
    if not value:
        raise SystemExit(
            f"error: key variable {name} not found; export {name} or pass --env-file with a mode 0600 file"
        )
    return value, source


def sanitize(text, secret):
    if not text:
        return ""
    if secret:
        text = text.replace(secret, "[hidden]")
    return text


def write_config(path, work, models_dir, url_base, args):
    def q(value):
        return json.dumps(str(value))

    content = "\n".join(
        [
            "[server]",
            'address = "127.0.0.1"',
            "port = 18470",
            "",
            "[data]",
            f"directory = {q(work)}",
            f"models = {q(models_dir)}",
            "",
            "[log]",
            'level = "warn"',
            'format = "readable"',
            "",
            "[llm]",
            'provider = "openai_compativel"',
            f"url_base = {q(url_base)}",
            f"model = {q(args.model)}",
            'key_env = "LLM_API_KEY"',
            "model_turn_refusal = false",
            f"timeout_seconds = {args.request_timeout}",
            "retries = 1",
            "temperature = 0.0",
            f"max_output_tokens = {args.max_output_tokens}",
            "",
            "[handoff]",
            "guidance_active = false",
            "",
        ]
    )
    with open(path, "w", encoding="utf-8") as handle:
        handle.write(content)


def seed_run(cmd, key, timeout=600):
    env = clean_env()
    proc = subprocess.run(cmd, capture_output=True, text=True, env=env, timeout=timeout)
    if proc.returncode != 0:
        raise RuntimeError(
            f"command failed ({proc.returncode}): {' '.join(cmd[1:4])} :: "
            f"{sanitize(proc.stderr or proc.stdout, key)[:1200]}"
        )
    return proc.stdout


def parse_json_output(text, label, key):
    text = text.strip()
    if not text:
        raise RuntimeError(f"{label}: empty output")
    try:
        return json.loads(text)
    except json.JSONDecodeError:
        start = text.find("{")
        if start >= 0:
            try:
                return json.loads(text[start:])
            except json.JSONDecodeError:
                pass
        raise RuntimeError(f"{label}: output is not JSON: {sanitize(text[:400], key)}")


def clean_env():
    env = {
        "PATH": os.environ.get("PATH", "/usr/local/bin:/usr/bin:/bin"),
        "HOME": os.environ.get("HOME", "/tmp"),
        "LANG": os.environ.get("LANG", "C.UTF-8"),
        "LC_ALL": "C.UTF-8",
    }
    if "TMPDIR" in os.environ:
        env["TMPDIR"] = os.environ["TMPDIR"]
    return env


def chat_env(key):
    env = clean_env()
    env["LLM_API_KEY"] = key
    return env


def split_id(report, outer, inner, key):
    if outer in report and isinstance(report[outer], dict) and inner in report[outer]:
        return str(report[outer][inner])
    raise RuntimeError(f"missing {outer}.{inner} in output: {sanitize(json.dumps(report)[:300], key)}")


class UsageProxyHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, format, *values):
        return

    def _target_path(self):
        base = self.server.target_base_path
        return f"{base}{self.path}"

    def _connect(self):
        target = self.server.target
        if target.scheme == "https":
            return http.client.HTTPSConnection(target.hostname, target.port or 443, timeout=self.server.timeout_seconds)
        return http.client.HTTPConnection(target.hostname, target.port or 80, timeout=self.server.timeout_seconds)

    def _relay(self, response, connection):
        self.send_response_only(response.status, response.reason)
        content_type = response.getheader("Content-Type")
        if content_type:
            self.send_header("Content-Type", content_type)
        self.send_header("Transfer-Encoding", "chunked")
        self.send_header("Connection", "close")
        self.end_headers()
        try:
            while True:
                chunk = response.read1(2048)
                if not chunk:
                    break
                self.wfile.write(f"{len(chunk):X}\r\n".encode() + chunk + b"\r\n")
                self.wfile.flush()
            self.wfile.write(b"0\r\n\r\n")
            self.wfile.flush()
        except (BrokenPipeError, ConnectionResetError, OSError):
            pass
        finally:
            self.close_connection = True
            connection.close()

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0") or "0")
        raw = self.rfile.read(length)
        if self.path.endswith("/chat/completions"):
            try:
                payload = json.loads(raw.decode("utf-8"))
                if isinstance(payload, dict):
                    options = payload.get("stream_options")
                    if not isinstance(options, dict):
                        options = {}
                    options["include_usage"] = True
                    payload["stream_options"] = options
                    raw = json.dumps(payload).encode("utf-8")
            except (ValueError, UnicodeDecodeError):
                pass
        headers = {}
        for key, value in self.headers.items():
            lowered = key.lower()
            if lowered in ("host", "content-length", "accept-encoding", "connection"):
                continue
            headers[key] = value
        headers["Content-Length"] = str(len(raw))
        headers["Connection"] = "close"
        connection = self._connect()
        try:
            connection.request("POST", self._target_path(), body=raw, headers=headers)
            self._relay(connection.getresponse(), connection)
        except OSError as error:
            body = json.dumps({"error": {"message": f"usage proxy error: {error}"}}).encode("utf-8")
            self.send_response(502)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            self.close_connection = True
            connection.close()

    def do_GET(self):
        headers = {}
        for key, value in self.headers.items():
            lowered = key.lower()
            if lowered in ("host", "accept-encoding", "connection"):
                continue
            headers[key] = value
        headers["Connection"] = "close"
        connection = self._connect()
        try:
            connection.request("GET", self._target_path(), headers=headers)
            self._relay(connection.getresponse(), connection)
        except OSError as error:
            body = json.dumps({"error": {"message": f"usage proxy error: {error}"}}).encode("utf-8")
            self.send_response(502)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            self.close_connection = True
            connection.close()


class UsageProxy(ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = True

    def __init__(self, target_url, timeout_seconds):
        super().__init__(("127.0.0.1", 0), UsageProxyHandler)
        parsed = urllib.parse.urlparse(target_url)
        self.target = parsed
        self.target_base_path = parsed.path.rstrip("/")
        self.timeout_seconds = max(30, timeout_seconds + 30)


def start_usage_proxy(target_url, timeout_seconds):
    proxy = UsageProxy(target_url, timeout_seconds)
    thread = threading.Thread(target=proxy.serve_forever, daemon=True)
    thread.start()
    return proxy, f"http://127.0.0.1:{proxy.server_address[1]}"


def solve_models(work, args, key, cfg):
    if args.models_dir:
        models_dir = os.path.abspath(os.path.expanduser(args.models_dir))
    else:
        models_dir = os.path.join(work, "models")
    os.makedirs(models_dir, exist_ok=True)
    needed = ["model_int8.onnx", "tokenizer.json"]
    if all(os.path.isfile(os.path.join(models_dir, item)) for item in needed):
        return models_dir
    print(f"installing the embedding model into {models_dir}", file=sys.stderr)
    seed_run([args.poph, "--config", cfg, "model", "install", "--json"], key, timeout=1800)
    if not all(os.path.isfile(os.path.join(models_dir, item)) for item in needed):
        raise RuntimeError(f"embedding model files missing in {models_dir}")
    return models_dir


def seed_database(args, cfg, work, key):
    poph = args.poph
    env = clean_env()

    def call(sub, extra, label):
        cmd = [poph, "--config", cfg] + sub + extra
        out = seed_run(cmd, key)
        return parse_json_output(out, label, key)

    org_report = call(
        ["--offline", "org", "create", "--name", "Aurora Bikes Store", "--slug", "aurora-bikes", "--json"],
        [],
        "org create",
    )
    org = split_id(org_report, "org", "id", key)
    dep_report = call(
        ["--offline", "--org", org, "department", "create", "--name", "Human Support", "--json"],
        [],
        "department create",
    )
    dep = split_id(dep_report, "department", "id", key)
    cat_report = call(
        ["--offline", "--org", org, "category", "create", "--name", "Accessories", "--json"],
        [],
        "category create",
    )
    cat = split_id(cat_report, "category", "id", key)

    for product in PRODUCTS:
        cmd = [
            poph,
            "--config",
            cfg,
            "--offline",
            "--org",
            org,
            "product",
            "create",
            "--name",
            product["name"],
            "--category",
            cat,
            "--price",
            str(product["price"]),
            "--price-text",
            product["price_text"],
            "--unit",
            product["unit"],
            "--description",
            product["description"],
            "--includes",
            product["includes"],
            "--conditions",
            product["conditions"],
            "--json",
        ]
        for alias in product["aliases"]:
            cmd += ["--alias", alias]
        for tag in product["tags"]:
            cmd += ["--tag", tag]
        seed_run(cmd, key)
    cat_report = call(
        ["--offline", "--org", org, "agent", "create", "--name", "Aurora Assistant", "--slug", "aurora-assistant", "--handoff-department", dep, "--max-context-tokens", str(args.context_tokens), "--json"],
        [],
        "agent create",
    )
    agent = split_id(cat_report, "agent", "id", key)

    instructions_path = os.path.join(work, "instructions.json")
    with open(instructions_path, "w", encoding="utf-8") as handle:
        json.dump(INSTRUCTIONS, handle, ensure_ascii=False, indent=2)
    seed_run(
        [poph, "--config", cfg, "--offline", "--org", org, "instructions", "create", "aurora-assistant", "--file", instructions_path, "--json"],
        key,
    )

    group_report = call(
        ["--offline", "--org", org, "kb", "group", "create", "--name", "Store policies", "--json"],
        [],
        "kb group create",
    )
    group = split_id(group_report, "group", "id", key)
    for title, content in KNOWLEDGE:
        seed_run(
            [poph, "--config", cfg, "--offline", "--org", org, "kb", "item", "create", "--group", group, "--title", title, "--content", content, "--json"],
            key,
        )
    seed_run([poph, "--config", cfg, "--offline", "--org", org, "kb", "link", group, "--agent", "aurora-assistant", "--json"], key)
    seed_run([poph, "--config", cfg, "--offline", "--org", org, "kb", "reindex", "--agent", "aurora-assistant", "--json"], key)
    seed_run([poph, "--config", cfg, "--offline", "--org", org, "product", "reindex", "--agent", "aurora-assistant", "--json"], key)

    search = parse_json_output(
        seed_run([poph, "--config", cfg, "--offline", "--org", org, "kb", "search", "frame warranty", "--agent", "aurora-assistant", "--json"], key),
        "kb search",
        key,
    )
    titles = [chunk.get("titulo", "") for chunk in search.get("chunks", [])]
    if "Frame and component warranty" not in titles:
        raise RuntimeError(f"knowledge base verification failed; search returned: {titles}")
    return org, agent


def uuid7_at(timestamp_ms, salt):
    rand = salt.to_bytes(8, "big")
    rand_a = int.from_bytes(rand[:2], "big") & 0xFFF
    rand_b = int.from_bytes(rand[2:], "big") & ((1 << 62) - 1)
    value = (
        ((timestamp_ms & ((1 << 48) - 1)) << 80)
        | (0x7 << 76)
        | (rand_a << 64)
        | (0x2 << 62)
        | rand_b
    )
    return str(uuid.UUID(int=value))


USER_FILLER = [
    "I would appreciate any practical advice you can share about this.",
    "I want to keep the bike reliable for the whole season.",
    "A simple checklist would help me remember the steps.",
    "I usually ride early in the morning when the trails are quiet.",
    "Please explain the terms in plain language.",
]

ASSISTANT_FILLER = [
    "Inspect the bike before each ride and note any change in sound or handling.",
    "Use a clean cloth and the right lubricant for the conditions.",
    "Small adjustments made early prevent larger repairs later.",
    "Check the bolts and tire pressure with a reliable gauge.",
    "Bring the bike to the workshop whenever a noise persists.",
]


def fill_to(text, target, pool, offset):
    index = 0
    while len(text) < target:
        text += " " + pool[(index + offset) % len(pool)]
        index += 1
    return text[:target]


def build_history():
    messages = []
    for index, user_text in enumerate(USER_HISTORY):
        first = (
            "Hello, I just bought a Trail Helmet from Aurora Bikes Store. "
            "I usually ride the Cedar Ridge trail on Sunday mornings and would like to plan a few longer rides. "
            if index == 0
            else ""
        )
        user_full = fill_to(first + user_text, 2150, USER_FILLER, index)
        assistant_text = fill_to(ASSISTANT_HISTORY[index], 1280, ASSISTANT_FILLER, index)
        messages.append(("user", user_full))
        messages.append(("assistant", assistant_text))
    return messages


def create_empty_conversation(args, cfg, org, key):
    env = chat_env(key)
    cmd = [args.poph, "--config", cfg, "--org", org, "chat", "aurora-assistant", "--json"]
    proc = subprocess.run(cmd, input="", capture_output=True, text=True, env=env, timeout=120)
    if proc.returncode != 0:
        raise RuntimeError(f"empty chat failed: {sanitize(proc.stderr or proc.stdout, key)[:800]}")
    for line in proc.stdout.splitlines():
        line = line.strip()
        if not line:
            continue
        event = json.loads(line)
        if event.get("tipo") == "conversation":
            return event["conversa"]
    raise RuntimeError("empty chat did not return a conversation id")


def seed_history(db_path, org, conversation, history):
    now_ms = int(time.time() * 1000) - 120000
    connection = sqlite3.connect(db_path)
    try:
        for index, (role, text) in enumerate(history):
            message_id = uuid7_at(now_ms + index * 500, index + 1)
            direction = "in" if role == "user" else "out"
            connection.execute(
                "INSERT INTO messages (id, org_id, conversation_id, direction, role, text, attachments_json, origin, created_at) VALUES (?, ?, ?, ?, ?, ?, '[]', 'agent', ?)",
                (message_id, org, conversation, direction, role, text, now_ms + index * 500),
            )
        connection.execute(
            "UPDATE conversations SET last_message_at = ?, updated_at = ? WHERE id = ?",
            (now_ms + len(history) * 500, now_ms + len(history) * 500, conversation),
        )
        connection.commit()
    finally:
        connection.close()


class Sampler(threading.Thread):
    def __init__(self, pid, cgroup_dir):
        super().__init__(daemon=True)
        self.pid = pid
        self.cgroup_dir = cgroup_dir
        self.stop = threading.Event()
        self.client_peak_bytes = 0
        self.container_peak_working_bytes = 0
        self.container_peak_anon_bytes = 0
        self.samples = 0

    def run(self):
        status_path = f"/proc/{self.pid}/status"
        memory_path = os.path.join(self.cgroup_dir, "memory.current") if self.cgroup_dir else None
        stat_path = os.path.join(self.cgroup_dir, "memory.stat") if self.cgroup_dir else None
        while not self.stop.is_set():
            try:
                with open(status_path, encoding="utf-8") as handle:
                    for line in handle:
                        if line.startswith("VmRSS:"):
                            self.client_peak_bytes = max(self.client_peak_bytes, int(line.split()[1]) * 1024)
                            break
            except OSError:
                pass
            if memory_path and stat_path:
                try:
                    with open(memory_path, encoding="utf-8") as handle:
                        current = int(handle.read().strip())
                    stats = {}
                    with open(stat_path, encoding="utf-8") as handle:
                        for line in handle:
                            parts = line.split()
                            if len(parts) == 2:
                                stats[parts[0]] = int(parts[1])
                    inactive_file = stats.get("inactive_file", 0)
                    anon = stats.get("anon", 0)
                    working = max(0, current - inactive_file)
                    self.container_peak_working_bytes = max(self.container_peak_working_bytes, working)
                    self.container_peak_anon_bytes = max(self.container_peak_anon_bytes, anon)
                except (OSError, ValueError):
                    pass
            self.samples += 1
            self.stop.wait(0.05)


def resolve_cgroup(container):
    if not container:
        return None
    try:
        cid = subprocess.check_output(["docker", "inspect", "-f", "{{.Id}}", container], text=True, stderr=subprocess.DEVNULL).strip()
    except (OSError, subprocess.CalledProcessError):
        return None
    if not cid:
        return None
    matches = glob.glob(f"/sys/fs/cgroup/**/docker-{cid}.scope/memory.current", recursive=True)
    if matches:
        return os.path.dirname(matches[0])
    return None


def ollama_api_base(args):
    if args.ollama_url:
        return args.ollama_url.rstrip("/")
    parsed = urllib.parse.urlparse(args.url_base)
    if parsed.hostname in ("127.0.0.1", "localhost") and parsed.path.rstrip("/").endswith("/v1"):
        return f"{parsed.scheme}://{parsed.netloc}"
    return ""


def ollama_ps(api_base):
    if not api_base:
        return []
    try:
        with urllib.request.urlopen(f"{api_base}/api/ps", timeout=5) as response:
            payload = json.loads(response.read().decode("utf-8"))
        return payload.get("models", [])
    except Exception:
        return []


def turn_row(db_path, turn_id):
    if not turn_id:
        return {}
    connection = sqlite3.connect(db_path)
    connection.row_factory = sqlite3.Row
    try:
        row = connection.execute(
            "SELECT state, tools_json, timings_json, input_tokens, output_tokens, error FROM turns WHERE id = ?",
            (turn_id,),
        ).fetchone()
        if row is None:
            return {}
        result = dict(row)
        try:
            result["tools"] = json.loads(result.get("tools_json") or "{}")
        except json.JSONDecodeError:
            result["tools"] = {}
        return result
    finally:
        connection.close()


def conversation_status(db_path, conversation_id):
    if not conversation_id:
        return ""
    connection = sqlite3.connect(db_path)
    try:
        row = connection.execute("SELECT status FROM conversations WHERE id = ?", (conversation_id,)).fetchone()
        return row[0] if row else ""
    finally:
        connection.close()


def run_question(args, cfg, db_path, org, agent, question, round_index, key, cgroup_dir, api_base):
    prepared_history = 0
    history_chars = 0
    conversation = None
    if question["kind"] == "long":
        history = build_history()
        prepared_history = len(history)
        history_chars = sum(len(text) for _, text in history)
        conversation = create_empty_conversation(args, cfg, org, key)
        seed_history(db_path, org, conversation, history)
    cmd = [args.poph, "--config", cfg, "--org", org, "chat", "aurora-assistant", "--json"]
    if conversation:
        cmd += ["--conversation", conversation]
    started = time.monotonic()
    proc = subprocess.Popen(
        cmd,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        env=chat_env(key),
    )
    sampler = Sampler(proc.pid, cgroup_dir)
    sampler.start()
    timed_out = False
    try:
        stdout, stderr = proc.communicate(input=question["prompt"] + "\n", timeout=args.chat_timeout)
    except subprocess.TimeoutExpired:
        timed_out = True
        proc.kill()
        stdout, stderr = proc.communicate()
    finished = time.monotonic()
    sampler.stop.set()
    sampler.join(timeout=2)
    wall_ms = int((finished - started) * 1000)
    stderr_clean = sanitize(stderr, key).strip()

    events = []
    for line in stdout.splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            events.append(json.loads(line))
        except json.JSONDecodeError:
            events.append({"tipo": "raw", "valor": sanitize(line, key)})

    conv_id = conversation or ""
    turn_id = ""
    text = ""
    tool_events = []
    handoffs = []
    base_events = []
    errors = []
    end = {}
    for event in events:
        kind = event.get("tipo")
        if kind == "conversation":
            conv_id = event.get("conversa", conv_id)
        elif kind == "start":
            turn_id = event.get("turno", turn_id)
        elif kind == "end":
            end = event
            turn_id = event.get("turno", turn_id)
        elif kind == "text":
            text += event.get("delta", "")
        elif kind == "tool":
            tool_events.append(event.get("nome", ""))
        elif kind == "handoff":
            handoffs.append(event)
        elif kind == "base":
            base_events.append(event)
        elif kind == "error":
            errors.append(event.get("mensagem", ""))

    exit_code = proc.returncode
    if not end and not errors and not timed_out:
        errors.append(f"process exited with code {exit_code} without an end event")

    row = turn_row(db_path, turn_id)
    calls = (row.get("tools") or {}).get("calls") or []
    executed = [call.get("name", "") for call in calls if call.get("state") == "executed"]
    called = tool_events
    status = conversation_status(db_path, conv_id)
    ts = row.get("timings_json")
    timings = {}
    if isinstance(ts, str):
        try:
            timings = json.loads(ts)
        except json.JSONDecodeError:
            timings = {}

    expect_tools = question.get("expect_tools", [])
    if question["kind"] == "off_topic":
        tools_ok = len(called) == 0 and len(executed) == 0
    else:
        tools_ok = set(executed) == set(expect_tools) and (not expect_tools or set(called) == set(expect_tools))

    lower = text.lower()
    required_ok = all(needle.lower() in lower for needle in question.get("must_contain", []))
    any_ok = True
    if question.get("must_contain_any"):
        any_ok = any(needle.lower() in lower for needle in question["must_contain_any"])
    forbidden_ok = all(needle.lower() not in lower for needle in question.get("forbid", []))
    answer_ok = bool(text.strip()) and required_ok and any_ok and forbidden_ok and not errors

    handoff_ok = None
    if question.get("expect_handoff"):
        handoff_ok = bool(handoffs) or status == "transferred"

    language_ok = None
    markers = question.get("language_markers", [])
    if markers:
        hits = sum(1 for marker in markers if marker in lower)
        language_ok = hits >= int(question.get("language_min", 1))

    passed = tools_ok and answer_ok
    if handoff_ok is not None:
        passed = passed and handoff_ok
    if language_ok is not None:
        passed = passed and language_ok

    model_ps = ollama_ps(api_base)
    model_size_bytes = max((int(item.get("size", 0)) for item in model_ps), default=0)
    model_vram_bytes = max((int(item.get("size_vram", 0)) for item in model_ps), default=0)
    model_context = max((int(item.get("context_length", 0)) for item in model_ps), default=0)

    tokens_in = int(end.get("tokens_entrada", row.get("input_tokens", 0)) or 0)
    tokens_out = int(end.get("tokens_saida", row.get("output_tokens", 0)) or 0)
    if tokens_in == 0 and row.get("input_tokens"):
        tokens_in = int(row.get("input_tokens") or 0)
    if tokens_out == 0 and row.get("output_tokens"):
        tokens_out = int(row.get("output_tokens") or 0)

    result = {
        "question": question["id"],
        "kind": question["kind"],
        "round": round_index,
        "prompt": question["prompt"],
        "expected_tools": expect_tools,
        "called_tools": called,
        "executed_tools": executed,
        "tool_calls": [
            {
                "name": call.get("name"),
                "state": call.get("state"),
                "reason": call.get("reason"),
                "round": call.get("round"),
                "duration_ms": call.get("duration_ms"),
                "arguments": call.get("arguments"),
            }
            for call in calls
        ],
        "tools_ok": tools_ok,
        "answer_ok": answer_ok,
        "language_ok": language_ok,
        "handoff_ok": handoff_ok,
        "passed": passed,
        "answer": text.strip(),
        "handoff_events": len(handoffs),
        "conversation_status": status,
        "base_sources": [source for event in base_events for source in event.get("fontes", [])],
        "tokens_in": tokens_in,
        "tokens_out": tokens_out,
        "wall_ms": wall_ms,
        "turn_ms": int(end.get("total_ms", timings.get("total_ms", 0)) or 0),
        "first_text_ms": int(end.get("primeiro_texto_ms", timings.get("first_text_ms", 0)) or 0),
        "end_state": end.get("estado", row.get("state", "")),
        "end_reason": end.get("reason", ""),
        "errors": errors,
        "exit_code": exit_code,
        "stderr": stderr_clean[:800],
        "timed_out": timed_out,
        "history_messages": prepared_history,
        "history_chars": history_chars,
        "memory": {
            "client_peak_rss_mb": round(sampler.client_peak_bytes / 1048576.0, 1),
            "container_peak_working_mb": round(sampler.container_peak_working_bytes / 1048576.0, 1) if cgroup_dir else None,
            "container_peak_anon_mb": round(sampler.container_peak_anon_bytes / 1048576.0, 1) if cgroup_dir else None,
            "model_size_mb": round(model_size_bytes / 1048576.0, 1) if model_size_bytes else None,
            "model_vram_mb": round(model_vram_bytes / 1048576.0, 1) if model_vram_bytes else None,
            "model_context_length": model_context or None,
            "samples": sampler.samples,
        },
    }
    return result


def summarize(runs):
    by_question = {}
    for run in runs:
        by_question.setdefault(run["question"], []).append(run)
    rows = []
    order = [question["id"] for question in QUESTIONS]
    for qid in order:
        items = by_question.get(qid, [])
        if not items:
            continue
        wall = [item["wall_ms"] for item in items]
        turn = [item["turn_ms"] for item in items]
        mem_client = [item["memory"]["client_peak_rss_mb"] for item in items]
        mem_container = [item["memory"]["container_peak_working_mb"] for item in items if item["memory"]["container_peak_working_mb"] is not None]
        mem_anon = [item["memory"]["container_peak_anon_mb"] for item in items if item["memory"]["container_peak_anon_mb"] is not None]
        rows.append(
            {
                "question": qid,
                "passes": sum(1 for item in items if item["passed"]),
                "rounds": len(items),
                "tools_ok": sum(1 for item in items if item["tools_ok"]),
                "avg_wall_ms": int(statistics.mean(wall)),
                "avg_turn_ms": int(statistics.mean(turn)),
                "max_turn_ms": max(turn),
                "avg_tokens_in": int(statistics.mean([item["tokens_in"] for item in items])),
                "avg_tokens_out": int(statistics.mean([item["tokens_out"] for item in items])),
                "max_tokens_in": max(item["tokens_in"] for item in items),
                "client_peak_rss_mb": max(mem_client),
                "container_peak_working_mb": max(mem_container) if mem_container else None,
                "container_peak_anon_mb": max(mem_anon) if mem_anon else None,
                "model_size_mb": max(item["memory"]["model_size_mb"] or 0 for item in items) or None,
                "model_vram_mb": max(item["memory"]["model_vram_mb"] or 0 for item in items) or None,
            }
        )
    totals = {
        "passes": sum(item["passed"] for item in runs),
        "runs": len(runs),
        "tools_ok": sum(1 for item in runs if item["tools_ok"]),
    }
    return {"rows": rows, "totals": totals}


def print_table(summary, target, model):
    print(f"target: {target}")
    print(f"model: {model}")
    print(f"overall: {summary['totals']['passes']}/{summary['totals']['runs']} passed, {summary['totals']['tools_ok']}/{summary['totals']['runs']} tool-correct")
    header = f"{'question':<10} {'pass':<6} {'tools':<6} {'wall_ms':>8} {'turn_ms':>8} {'tok_in':>8} {'tok_out':>8} {'client_mb':>9} {'container':>10} {'vram_mb':>8}"
    print(header)
    print("-" * len(header))
    for row in summary["rows"]:
        passed = f"{row['passes']}/{row['rounds']}"
        tools = f"{row['tools_ok']}/{row['rounds']}"
        container = f"{row['container_peak_working_mb']:.1f}" if row["container_peak_working_mb"] is not None else "-"
        vram = f"{row['model_vram_mb']:.1f}" if row["model_vram_mb"] is not None else "-"
        print(
            f"{row['question']:<10} {passed:<6} {tools:<6} {row['avg_wall_ms']:>8} {row['avg_turn_ms']:>8} "
            f"{row['avg_tokens_in']:>8} {row['avg_tokens_out']:>8} {row['client_peak_rss_mb']:>9.1f} {container:>10} {vram:>8}"
        )


def machine_info():
    cpu = ""
    try:
        with open("/proc/cpuinfo", encoding="utf-8") as handle:
            for line in handle:
                if line.lower().startswith("model name"):
                    cpu = line.split(":", 1)[1].strip()
                    break
    except OSError:
        pass
    ram_gib = 0.0
    try:
        with open("/proc/meminfo", encoding="utf-8") as handle:
            for line in handle:
                if line.startswith("MemTotal:"):
                    ram_gib = round(int(line.split()[1]) / 1048576.0, 1)
                    break
    except (OSError, ValueError):
        pass
    gpus = []
    try:
        out = subprocess.check_output(
            ["nvidia-smi", "--query-gpu=name,memory.total", "--format=csv,noheader"],
            text=True,
            stderr=subprocess.DEVNULL,
            timeout=10,
        )
        gpus = [line.strip() for line in out.splitlines() if line.strip()]
    except Exception:
        pass
    return {
        "cpu": cpu,
        "threads": os.cpu_count(),
        "ram_gib": ram_gib,
        "gpus": gpus,
        "os": f"{os.uname().sysname} {os.uname().release}",
        "arch": os.uname().machine,
    }


def main():
    args = parse_args()
    target = derive_target(args)
    key, key_source = resolve_key(args)
    if not os.path.isfile(os.path.join(ROOT, "Cargo.toml")):
        raise SystemExit(f"error: repository root not found at {ROOT}")
    version = ""
    with open(os.path.join(ROOT, "Cargo.toml"), encoding="utf-8") as handle:
        for line in handle:
            match = re.match(r'\s*version\s*=\s*"([^"]+)"', line)
            if match:
                version = match.group(1)
                break
    try:
        git_head = subprocess.check_output(["git", "-C", ROOT, "rev-parse", "HEAD"], text=True, stderr=subprocess.DEVNULL).strip()
    except Exception:
        git_head = ""
    try:
        poph_version = subprocess.check_output([args.poph, "--version"], text=True, stderr=subprocess.DEVNULL).strip()
    except Exception:
        poph_version = ""

    owned_work = not args.work_dir
    work = args.work_dir or tempfile.mkdtemp(prefix="poph-model-check-")
    os.makedirs(work, exist_ok=True)
    os.makedirs(os.path.join(work, "data"), exist_ok=True)
    output_dir = os.path.abspath(os.path.expanduser(args.output)) if args.output else os.path.join(ROOT, "model-check-results")
    os.makedirs(output_dir, exist_ok=True)
    cfg = os.path.join(work, "poph.toml")

    summary = {}
    proxy = None
    api_base = ollama_api_base(args)
    try:
        db_path = os.path.join(work, "data", "harness.db")
        models_dir = args.models_dir
        if models_dir:
            models_dir = os.path.abspath(os.path.expanduser(models_dir))
        use_proxy = (not args.no_usage_proxy) and (args.usage_proxy or bool(api_base))
        effective_url = args.url_base
        if use_proxy:
            proxy, effective_url = start_usage_proxy(args.url_base, args.request_timeout)
        write_config(cfg, os.path.join(work, "data"), models_dir or os.path.join(work, "models"), effective_url, args)
        if not models_dir:
            models_dir = solve_models(work, args, key, cfg)
            write_config(cfg, os.path.join(work, "data"), models_dir, effective_url, args)
        elif not all(os.path.isfile(os.path.join(models_dir, item)) for item in ("model_int8.onnx", "tokenizer.json")):
            solve_models(work, args, key, cfg)
        seed_run([args.poph, "--config", cfg, "migrate", "--json"], key)
        org, agent = seed_database(args, cfg, os.path.join(work, "data"), key)
        cgroup_dir = resolve_cgroup(args.ollama_container)

        warmup = {}
        if not args.no_warmup:
            warmup_question = {
                "id": "warmup",
                "kind": "warmup",
                "prompt": "Hello, please reply with one short sentence about Aurora Bikes Store.",
                "expect_tools": [],
                "must_contain": [],
                "must_contain_any": [],
                "forbid": [],
            }
            warmup_result = run_question(args, cfg, db_path, org, agent, warmup_question, 0, key, cgroup_dir, api_base)
            warmup = {
                "wall_ms": warmup_result["wall_ms"],
                "turn_ms": warmup_result["turn_ms"],
                "tokens_in": warmup_result["tokens_in"],
                "tokens_out": warmup_result["tokens_out"],
                "passed": warmup_result["passed"],
                "errors": warmup_result["errors"],
            }

        runs = []
        for round_index in range(1, args.rounds + 1):
            for question in QUESTIONS:
                result = run_question(args, cfg, db_path, org, agent, question, round_index, key, cgroup_dir, api_base)
                runs.append(result)
                state = "pass" if result["passed"] else "fail"
                print(
                    f"round {round_index} {question['id']}: {state} wall={result['wall_ms']}ms "
                    f"turn={result['turn_ms']}ms tokens={result['tokens_in']}/{result['tokens_out']} "
                    f"tools={result['executed_tools']}",
                    file=sys.stderr,
                )
                if result["errors"]:
                    print(f"  errors: {result['errors']}", file=sys.stderr)
        summary = summarize(runs)
        report = {
            "report_version": 1,
            "target": target,
            "model": args.model,
            "provider_kind": "ollama" if (api_base or args.ollama_container) else "openai-compatible",
            "date_utc": datetime.datetime.now(datetime.timezone.utc).replace(microsecond=0).isoformat(),
            "harness_version": version,
            "poph_version": poph_version,
            "git_head": git_head,
            "machine": machine_info(),
            "key_source": key_source,
            "target_url_base": args.url_base,
            "measured_url_base": effective_url,
            "usage_proxy": bool(proxy),
            "context_length": args.context_length or None,
            "settings": {
                "rounds": args.rounds,
                "warmup": not args.no_warmup,
                "request_timeout_seconds": args.request_timeout,
                "max_output_tokens": args.max_output_tokens,
                "context_tokens": args.context_tokens,
                "temperature": 0.0,
                "ollama_container": args.ollama_container or None,
                "cgroup_sampled": bool(cgroup_dir),
            },
            "warmup": warmup,
            "summary": summary,
            "runs": runs,
        }
        safe_target = re.sub(r"[^A-Za-z0-9._-]+", "-", target).strip("-").lower() or "model"
        json_path = os.path.join(output_dir, f"{safe_target}.json")
        with open(json_path, "w", encoding="utf-8") as handle:
            json.dump(report, handle, ensure_ascii=False, indent=2)
        print_table(summary, target, args.model)
        print(f"json: {json_path}")
        failed_transport = sum(1 for item in runs if item["errors"] or item["timed_out"])
        if failed_transport == len(runs) and runs:
            return 1
        return 0
    finally:
        if proxy is not None:
            proxy.shutdown()
            proxy.server_close()
        if owned_work and not args.keep_work:
            shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    raise SystemExit(main())
PY
