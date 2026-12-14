#!/usr/bin/env python3
import argparse
import hashlib
import json
import os
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import threading
import time
import traceback
import urllib.error
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

SECRET_HEADER = "X-Evolution-Webhook-Secret"
ISSUER = "https://auth.rx07.test"
AUDIENCE = "rx07-harness"
TENANT_A = "rx07-org-a"
TENANT_B = "rx07-org-b"
INSTANCE_A = "rx07-a"
INSTANCE_B = "rx07-b"
CONTACT_PEER = "5511000000001"
CONTACT_JID = CONTACT_PEER + "@s.whatsapp.net"
LATE_PEER = "5511000000003"
LATE_JID = LATE_PEER + "@s.whatsapp.net"
ORG_B_PEER = "5511000000009"
ORG_B_JID = ORG_B_PEER + "@s.whatsapp.net"
GROUP_JID = "120363000000000001@g.us"
PARTICIPANT_A = "5511000000101@s.whatsapp.net"
PARTICIPANT_A_ALT = "100000000000101@lid"
PARTICIPANT_B = "5511000000102@s.whatsapp.net"
PARTICIPANT_B_ALT = "100000000000102@lid"
PARTICIPANT_C = "5511000000103@s.whatsapp.net"
PARTICIPANT_C_ALT = "100000000000103@lid"
ACCOUNT_PHONE = "5511000000099"
WEBHOOK_SECRET_A = "rx07-webhook-secret-a"
WEBHOOK_SECRET_B = "rx07-webhook-secret-b"
EVOLUTION_KEY = "rx07-evolution-key"
LLM_KEY = "rx07-llm-key"
CIPHER_KEY = "rx07-throwaway-cipher-key"
REPO_ROOT = Path(__file__).resolve().parent.parent
JWT_TOOL_SOURCE = r"""
import { generateKeyPairSync, sign, createPrivateKey } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
const mode = process.argv[2];
if (mode === "gen") {
  const pair = generateKeyPairSync("ed25519");
  const pub = pair.publicKey.export({ format: "jwk" });
  const pem = pair.privateKey.export({ type: "pkcs8", format: "pem" });
  writeFileSync(process.argv[4], pem, { mode: 0o600 });
  const jwks = { keys: [{ kty: "OKP", crv: "Ed25519", x: pub.x, kid: "rx07-key-1", use: "sig", alg: "EdDSA" }] };
  writeFileSync(process.argv[3], JSON.stringify(jwks));
} else if (mode === "sign") {
  const pem = readFileSync(process.argv[3], "utf8");
  const claims = JSON.parse(process.argv[4]);
  const key = createPrivateKey(pem);
  const enc = (value) => Buffer.from(JSON.stringify(value)).toString("base64url");
  const head = enc({ alg: "EdDSA", typ: "JWT", kid: "rx07-key-1" });
  const body = enc(claims);
  const input = head + "." + body;
  const sig = sign(null, Buffer.from(input), key).toString("base64url");
  process.stdout.write(input + "." + sig);
}
"""


class Counter:
    def __init__(self):
        self.lock = threading.Lock()
        self.llm_requests = 0
        self.send_reaction = 0
        self.send_text = 0
        self.find_messages = 0
        self.send_reaction_calls = []
        self.records = []
        self.log_lines = []

    def note(self, line):
        with self.lock:
            self.log_lines.append(line)

    def snapshot(self):
        with self.lock:
            return {
                "llm_requests": self.llm_requests,
                "send_reaction": self.send_reaction,
                "send_text": self.send_text,
                "find_messages": self.find_messages,
                "send_reaction_calls": list(self.send_reaction_calls),
            }


def json_response(handler, status, payload):
    raw = json.dumps(payload).encode()
    handler.send_response(status)
    handler.send_header("Content-Type", "application/json")
    handler.send_header("Content-Length", str(len(raw)))
    handler.end_headers()
    handler.wfile.write(raw)


def read_json(handler):
    size = int(handler.headers.get("Content-Length") or 0)
    raw = handler.rfile.read(size) if size > 0 else b"{}"
    try:
        return json.loads(raw or b"{}")
    except ValueError:
        return {}


def make_evolution_handler(counter):
    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, fmt, *args):
            pass

        def do_GET(self):
            path = self.path.split("?")[0]
            if path == "/__rx07/counters":
                json_response(self, 200, counter.snapshot())
                return
            if path == "/instance/fetchInstances":
                json_response(self, 200, [
                    {"name": INSTANCE_A, "connectionState": "open", "ownerJid": ACCOUNT_PHONE + "@s.whatsapp.net"},
                    {"name": INSTANCE_B, "connectionState": "open", "ownerJid": ACCOUNT_PHONE + "@s.whatsapp.net"},
                ])
                return
            if path.startswith("/instance/connectionState/"):
                json_response(self, 200, {"instance": {"state": "open"}})
                return
            json_response(self, 404, {"error": "not found"})

        def do_POST(self):
            path = self.path.split("?")[0]
            body = read_json(self)
            parts = [p for p in path.split("/") if p]
            if path == "/__rx07/records":
                with counter.lock:
                    counter.records.extend(body.get("records") or [])
                json_response(self, 200, {"stored": True})
                return
            if len(parts) >= 3 and parts[0] == "message" and parts[1] == "sendReaction":
                with counter.lock:
                    counter.send_reaction += 1
                    counter.send_reaction_calls.append(copy_call(parts[2], body))
                    n = counter.send_reaction
                key = body.get("key") or {}
                json_response(self, 200, {
                    "key": {"id": "env-%d" % n, "remoteJid": key.get("remoteJid"), "fromMe": True},
                    "messageTimestamp": int(time.time()),
                })
                return
            if len(parts) >= 3 and parts[0] == "message" and parts[1] == "sendText":
                with counter.lock:
                    counter.send_text += 1
                    n = counter.send_text
                json_response(self, 200, {
                    "key": {"id": "sent-%d" % n, "remoteJid": body.get("number"), "fromMe": True},
                    "messageTimestamp": int(time.time()),
                })
                return
            if len(parts) >= 3 and parts[0] == "chat" and parts[1] == "findMessages":
                with counter.lock:
                    counter.find_messages += 1
                    found = find_records(counter, body)
                json_response(self, 200, {"messages": found})
                return
            if len(parts) >= 2 and parts[0] in ("webhook", "instance", "settings"):
                json_response(self, 200, {})
                return
            json_response(self, 404, {"error": "not found"})

        def do_DELETE(self):
            json_response(self, 200, {})

    return Handler


def copy_call(instance, body):
    return {"instance": instance, "key": body.get("key") or {}, "reaction": body.get("reaction")}


def record_time_ms(record):
    message = record.get("message") or {}
    reaction = message.get("reactionMessage") or {}
    stamp = reaction.get("senderTimestampMs")
    if isinstance(stamp, (int, float)):
        return int(stamp)
    stamp = record.get("messageTimestamp")
    if isinstance(stamp, (int, float)):
        return int(stamp) * 1000
    return 0


def find_records(counter, body):
    where = body.get("where") or {}
    key = where.get("key") or {}
    wanted = {key.get("remoteJid"), key.get("remoteJidAlt")}
    wanted.discard(None)
    window = where.get("messageTimestamp") or {}
    since = window.get("gte") or 0
    until = window.get("lte") or 0
    matched = []
    for record in counter.records:
        rkey = record.get("key") or {}
        if rkey.get("remoteJid") not in wanted and rkey.get("remoteJidAlt") not in wanted:
            continue
        stamp = record_time_ms(record)
        if stamp and since and stamp < since:
            continue
        if stamp and until and stamp > until:
            continue
        matched.append(record)
    matched.sort(key=record_time_ms)
    page = int(body.get("page") or 1)
    offset = int(body.get("offset") or 50)
    start = (page - 1) * offset
    records = matched[start:start + offset]
    pages = max(1, (len(matched) + offset - 1) // offset)
    return {"total": len(matched), "pages": pages, "currentPage": page, "records": records}


def make_llm_handler(counter):
    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, fmt, *args):
            pass

        def do_GET(self):
            if self.path.split("?")[0] == "/__rx07/counter":
                snap = counter.snapshot()
                json_response(self, 200, {"requests": snap["llm_requests"]})
                return
            json_response(self, 404, {"error": "not found"})

        def do_POST(self):
            read_json(self)
            with counter.lock:
                counter.llm_requests += 1
            payload = (
                'data: {"choices":[{"delta":{"content":"RX-07 simulated reply."}}]}\n\n'
                'data: {"choices":[{"delta":{},"finish_reason":"stop"}],'
                '"usage":{"prompt_tokens":10,"completion_tokens":4,"total_tokens":14}}\n\n'
                "data: [DONE]\n\n"
            ).encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)

    return Handler


def pick_port(preferred, taken=()):
    port = preferred
    for _ in range(60):
        if port in taken:
            port += 1
            continue
        sock = socket.socket()
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        try:
            sock.bind(("127.0.0.1", port))
            sock.close()
            return port
        except OSError:
            port += 1
    raise RuntimeError("no free port near %d" % preferred)


def start_fake(handler, port):
    server = ThreadingHTTPServer(("127.0.0.1", port), handler)
    server.daemon_threads = True
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    return server


def http_call(method, url, token=None, body=None, headers=None, timeout=30):
    data = None
    hdrs = {"Accept": "application/json"}
    if body is not None:
        data = json.dumps(body).encode()
        hdrs["Content-Type"] = "application/json"
    if token:
        hdrs["Authorization"] = "Bearer " + token
    if headers:
        hdrs.update(headers)
    request = urllib.request.Request(url, data=data, headers=hdrs, method=method)
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            raw = response.read()
            return response.status, parse_body(raw)
    except urllib.error.HTTPError as error:
        return error.code, parse_body(error.read())


def parse_body(raw):
    if not raw:
        return {}
    try:
        value = json.loads(raw)
        return value if isinstance(value, dict) else {"value": value}
    except ValueError:
        return {"raw": raw.decode("utf-8", "replace")[:500]}


class Harness:
    def __init__(self, binary, config_path, workdir, base_url, env):
        self.binary = binary
        self.config_path = config_path
        self.workdir = workdir
        self.base_url = base_url
        self.env = env
        self.process = None
        self.log_path = Path(workdir) / "harness.log"
        self.starts = 0

    def start(self):
        self.starts += 1
        log = open(self.log_path, "ab")
        self.process = subprocess.Popen(
            [str(self.binary), "--config", str(self.config_path), "serve"],
            stdout=log, stderr=subprocess.STDOUT, cwd=str(self.workdir), env=self.env,
        )
        deadline = time.time() + 90
        while time.time() < deadline:
            if self.process.poll() is not None:
                raise RuntimeError("harness exited early with code %s; log tail: %s" % (self.process.returncode, self.log_tail()))
            try:
                status, _ = http_call("GET", self.base_url + "/healthz", timeout=5)
                if status == 200:
                    return
            except Exception:
                pass
            time.sleep(0.25)
        raise RuntimeError("harness did not become healthy; log tail: %s" % self.log_tail())

    def log_tail(self):
        try:
            lines = self.log_path.read_text("utf-8", "replace").splitlines()
            return " | ".join(lines[-12:])
        except OSError:
            return "(no log)"

    def stop(self):
        if self.process is None:
            return
        proc = self.process
        self.process = None
        if proc.poll() is None:
            proc.send_signal(signal.SIGTERM)
            try:
                proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait(timeout=10)

    def restart(self):
        self.stop()
        self.start()


def toml_str(value):
    return json.dumps(str(value), ensure_ascii=False)


def write_config(path, data_dir, harness_port, llm_port, evolution_port, global_hash, jwks_path, with_evolution, org_a, integration_a, org_b, integration_b):
    lines = []
    lines.append("[server]")
    lines.append('address = "127.0.0.1"')
    lines.append("port = %d" % harness_port)
    lines.append("")
    lines.append("[data]")
    lines.append("directory = " + toml_str(data_dir))
    lines.append("")
    lines.append("[log]")
    lines.append('level = "info"')
    lines.append('format = "readable"')
    lines.append("")
    lines.append("[llm]")
    lines.append('provider = "openai_compativel"')
    lines.append("url_base = " + toml_str("http://127.0.0.1:%d/v1" % llm_port))
    lines.append('key_env = "RX07_LLM_KEY"')
    lines.append("model_turn_refusal = false")
    lines.append('model = "rx07-fake-model"')
    lines.append("timeout_seconds = 30")
    lines.append("retries = 0")
    lines.append("simultaneous = 4")
    lines.append("temperature = 0.0")
    lines.append("max_output_tokens = 512")
    lines.append("")
    lines.append("[jev]")
    lines.append("active = false")
    lines.append("")
    lines.append("[turn]")
    lines.append("dispatch_interval_ms = 200")
    lines.append("")
    lines.append("[flows]")
    lines.append("active = false")
    lines.append("")
    lines.append("[auth]")
    lines.append('mode = "token+external"')
    lines.append("pop_auth = false")
    lines.append("")
    lines.append("[auth.external]")
    lines.append("issuer = " + toml_str(ISSUER))
    lines.append("audience = " + toml_str(AUDIENCE))
    lines.append("jwks_file = " + toml_str(jwks_path))
    lines.append('org_claim = "org_id"')
    lines.append('roles_claim = "roles"')
    lines.append('scope_claim = "scope"')
    lines.append('name_claim = "name"')
    lines.append("clock_skew_seconds = 60")
    lines.append("")
    lines.append("[auth.external.levels]")
    lines.append('viewer = "read"')
    lines.append('operator = "write"')
    lines.append('manager = "write"')
    lines.append('admin = "admin"')
    lines.append("")
    lines.append("[ui]")
    lines.append('default_locale = "en-US"')
    lines.append("")
    lines.append("[admin]")
    lines.append("global_tokens = [")
    lines.append("  { label = \"rx07-sim\", hash = " + toml_str(global_hash) + " },")
    lines.append("]")
    if with_evolution:
        lines.append("")
        lines.append("[evolution]")
        lines.append("url_base = " + toml_str("http://127.0.0.1:%d" % evolution_port))
        lines.append("webhook_base_url = " + toml_str("http://127.0.0.1:%d" % harness_port))
        lines.append("")
        lines.append("[[evolution.instances]]")
        lines.append("org_id = " + toml_str(org_a))
        lines.append("instance = " + toml_str(INSTANCE_A))
        lines.append("integration_id = " + toml_str(integration_a))
        lines.append('secret_env = "RX07_WEBHOOK_SECRET_A"')
        lines.append("")
        lines.append("[[evolution.instances]]")
        lines.append("org_id = " + toml_str(org_b))
        lines.append("instance = " + toml_str(INSTANCE_B))
        lines.append("integration_id = " + toml_str(integration_b))
        lines.append('secret_env = "RX07_WEBHOOK_SECRET_B"')
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")


def mint_token(tool_path, key_path, subject, tenant, roles, name):
    now = int(time.time())
    claims = {
        "iss": ISSUER,
        "aud": [AUDIENCE],
        "sub": subject,
        "org_id": tenant,
        "roles": roles,
        "scope": [],
        "name": name,
        "sid": "sid-rx07-" + subject,
        "jti": "jti-rx07-" + subject + "-" + str(now),
        "iat": now,
        "nbf": now - 30,
        "exp": now + 3600,
    }
    proc = subprocess.run(
        ["node", str(tool_path), "sign", str(key_path), json.dumps(claims)],
        capture_output=True, text=True, timeout=30, check=False,
    )
    if proc.returncode != 0 or not proc.stdout.strip():
        raise RuntimeError("jwt mint failed for %s: %s" % (subject, proc.stderr[:300]))
    return proc.stdout.strip()


def text_event(jid, external_id, text, from_me=False, participant=None, participant_alt=None, push_name=None):
    key = {"id": external_id, "remoteJid": jid, "fromMe": from_me}
    if participant:
        key["participant"] = participant
    if participant_alt:
        key["participantAlt"] = participant_alt
    data = {
        "key": key,
        "messageType": "conversation",
        "message": {"conversation": text},
        "messageTimestamp": int(time.time()),
    }
    if push_name:
        data["pushName"] = push_name
    return {"event": "messages.upsert", "instance": INSTANCE_A, "data": data}


def reaction_event(jid, envelope_id, target_id, from_me, emoji_text, ts_ms, target_from_me=False, participant=None, participant_alt=None, push_name=None):
    key = {"id": envelope_id, "remoteJid": jid, "fromMe": from_me}
    if participant:
        key["participant"] = participant
    if participant_alt:
        key["participantAlt"] = participant_alt
    data = {
        "key": key,
        "messageType": "reactionMessage",
        "message": {"reactionMessage": {
            "key": {"id": target_id, "remoteJid": jid, "fromMe": target_from_me},
            "text": emoji_text,
            "senderTimestampMs": ts_ms,
        }},
        "messageTimestamp": ts_ms // 1000,
    }
    if push_name:
        data["pushName"] = push_name
    return {"event": "messages.upsert", "instance": INSTANCE_A, "data": data}


class Sim:
    def __init__(self, binary, out_dir):
        self.binary = Path(binary).resolve()
        self.out_dir = Path(out_dir).resolve()
        self.scenarios = []
        self.counter = Counter()
        self.harness = None
        self.evo_server = None
        self.llm_server = None
        self.workdir = Path(tempfile.mkdtemp(prefix="rx07-"))
        self.base_url = ""
        self.evo_url = ""
        self.llm_url = ""
        self.tokens = {}
        self.global_token = ""
        self.org_a = ""
        self.org_b = ""
        self.ids = {}
        self.browser_report = {}

    def scenario(self, sid, name, passed, detail):
        self.scenarios.append({"id": sid, "name": name, "pass": bool(passed), "detail": str(detail)[:600]})

    def api(self, method, path, token, body=None):
        return http_call(method, self.base_url + path, token=token, body=body)

    def require(self, method, path, token, body, expect, label):
        status, payload = self.api(method, path, token, body)
        if status != expect:
            raise RuntimeError("%s answered %s (expected %s): %s" % (label, status, expect, json.dumps(payload)[:300]))
        return payload

    def webhook(self, org, instance, body, secret):
        url = "%s/webhook/evolution/%s/%s" % (self.base_url, org, instance)
        return http_call("POST", url, body=body, headers={SECRET_HEADER: secret})

    def messages_of(self, org, conversation, token):
        payload = self.require("GET", "/admin/v1/orgs/%s/conversations/%s/messages?limit=100" % (org, conversation), token, None, 200, "list messages")
        return payload.get("items") or []

    def find_conversation(self, org, peer, token):
        payload = self.require("GET", "/admin/v1/orgs/%s/conversations?external_peer=%s&limit=100" % (org, peer), token, None, 200, "find conversation")
        for item in payload.get("items") or []:
            if item.get("external_peer") == peer:
                return item["id"]
        raise RuntimeError("conversation for peer not found: %s" % peer)

    def message_id_by_text(self, org, conversation, token, text):
        for item in self.messages_of(org, conversation, token):
            if item.get("text") == text:
                return item["id"]
        raise RuntimeError("message not found with text: %s" % text)

    def wait_agent_reply(self, org, conversation, token, seconds=60):
        deadline = time.time() + seconds
        while time.time() < deadline:
            for item in self.messages_of(org, conversation, token):
                if item.get("origin") == "agent":
                    return item["id"]
            time.sleep(0.5)
        raise RuntimeError("agent reply did not appear in time")

    def reaction_view(self, org, conversation, message, token):
        path = "/admin/v1/orgs/%s/conversations/%s/reactions?message_ids=%s" % (org, conversation, message)
        status, payload = self.api("GET", path, token)
        if status != 200:
            return {"status": status}
        items = payload.get("items") or []
        if not items:
            return {"status": 200, "reactions": [], "reactions_revision": 0, "can_react": False}
        items[0]["status"] = 200
        return items[0]

    def sse_collect(self, org, token, seconds):
        url = "%s/admin/v1/orgs/%s/events" % (self.base_url, org)
        request = urllib.request.Request(url, headers={"Accept": "text/event-stream", "Authorization": "Bearer " + token})
        frames = []
        stop = threading.Event()

        def reader():
            try:
                with urllib.request.urlopen(request, timeout=seconds + 5) as response:
                    buffer = b""
                    while not stop.is_set():
                        chunk = response.read1(4096) if hasattr(response, "read1") else response.readline()
                        if not chunk:
                            break
                        buffer += chunk
                        while b"\n\n" in buffer:
                            raw, buffer = buffer.split(b"\n\n", 1)
                            frames.append(raw.decode("utf-8", "replace"))
            except Exception:
                pass

        thread = threading.Thread(target=reader, daemon=True)
        thread.start()
        return frames, stop, thread

    def setup_identity(self):
        node_tool = self.workdir / "jwt-tool.mjs"
        node_tool.write_text(JWT_TOOL_SOURCE, encoding="utf-8")
        jwks_path = self.workdir / "jwks.json"
        key_path = self.workdir / "signing-key.pem"
        proc = subprocess.run(["node", str(node_tool), "gen", str(jwks_path), str(key_path)], capture_output=True, text=True, timeout=60, check=False)
        if proc.returncode != 0:
            raise RuntimeError("signing key generation failed: %s" % proc.stderr[:300])
        proc = subprocess.run([str(self.binary), "token", "global", "--label", "rx07-sim", "--json"], capture_output=True, text=True, timeout=60, check=False)
        if proc.returncode != 0:
            raise RuntimeError("global token generation failed: %s" % proc.stderr[:300])
        issued = json.loads(proc.stdout)
        self.global_token = next(value for key, value in issued.items() if key.endswith("do_token"))
        return issued["hash"], jwks_path, key_path

    def make_tokens(self, key_path):
        actors = {
            "operator1": ("op1", TENANT_A, ["operator"], "Operator One"),
            "operator2": ("op2", TENANT_A, ["operator"], "Operator Two"),
            "viewer": ("viewer1", TENANT_A, ["viewer"], "Viewer One"),
            "foreign_operator": ("foreign-op", TENANT_A, ["operator"], "Foreign Operator"),
            "orgb_operator": ("op-b", TENANT_B, ["operator"], "Org B Operator"),
        }
        for handle, (subject, tenant, roles, name) in actors.items():
            token = mint_token(self.workdir / "jwt-tool.mjs", key_path, subject, tenant, roles, name)
            self.tokens[handle] = {"jwt": token, "subject": subject, "actor_id": "user:" + subject, "name": name}

    def phase1_seed(self, harness):
        glob = self.global_token
        org_a = self.require("POST", "/admin/v1/orgs", glob, {"name": "RX-07 Org A", "slug": "rx07-org-a", "external_tenant_id": TENANT_A}, 201, "create org A")["id"]
        org_b = self.require("POST", "/admin/v1/orgs", glob, {"name": "RX-07 Org B", "slug": "rx07-org-b", "external_tenant_id": TENANT_B}, 201, "create org B")["id"]
        self.org_a = org_a
        self.org_b = org_b
        support = self.require("POST", "/admin/v1/orgs/%s/departments" % org_a, glob, {"name": "Support"}, 201, "create support department")["id"]
        sales = self.require("POST", "/admin/v1/orgs/%s/departments" % org_a, glob, {"name": "Sales"}, 201, "create sales department")["id"]
        self.require("POST", "/admin/v1/orgs/%s/departments" % org_b, glob, {"name": "Support"}, 201, "create org B department")
        agent_a = self.require("POST", "/admin/v1/orgs/%s/agents" % org_a, glob, {"name": "RX-07 Agent", "slug": "rx07-agent", "department": support}, 201, "create agent A")["id"]
        agent_b = self.require("POST", "/admin/v1/orgs/%s/agents" % org_b, glob, {"name": "RX-07 Agent B", "slug": "rx07-agent-b"}, 201, "create agent B")["id"]
        integration_a = self.require("POST", "/admin/v1/orgs/%s/agents/%s/integrations" % (org_a, agent_a), glob, {"kind": "whatsapp", "config_json": {"evolution_instance_name": INSTANCE_A}}, 201, "create integration A")["id"]
        integration_b = self.require("POST", "/admin/v1/orgs/%s/agents/%s/integrations" % (org_b, agent_b), glob, {"kind": "whatsapp", "config_json": {"evolution_instance_name": INSTANCE_B}}, 201, "create integration B")["id"]
        self.require("PUT", "/admin/v1/orgs/%s/departments/%s/members" % (org_a, support), glob, {"actor_ids": ["user:op1", "user:op2"]}, 200, "support members")
        self.require("PUT", "/admin/v1/orgs/%s/departments/%s/members" % (org_a, sales), glob, {"actor_ids": ["user:foreign-op"]}, 200, "sales members")
        self.ids = {
            "support_department": support,
            "sales_department": sales,
            "agent_a": agent_a,
            "agent_b": agent_b,
            "integration_a": integration_a,
            "integration_b": integration_b,
        }

    def phase2_seed(self):
        op1 = self.tokens["operator1"]["jwt"]
        posts = [
            text_event(CONTACT_JID, "MSG-C1", "RX-07 contact seed one", push_name="Carol Contact"),
            text_event(CONTACT_JID, "MSG-C2", "RX-07 contact seed two", push_name="Carol Contact"),
            text_event(GROUP_JID, "MSG-SHARED-1", "RX-07 group seed shared", participant=PARTICIPANT_A, participant_alt=PARTICIPANT_A_ALT, push_name="Participant A"),
            text_event(GROUP_JID, "MSG-G2", "RX-07 group seed two", participant=PARTICIPANT_B, participant_alt=PARTICIPANT_B_ALT, push_name="Participant B"),
            text_event(LATE_JID, "MSG-L1", "RX-07 late seed", push_name="Lara Late"),
        ]
        for body in posts:
            status, payload = self.webhook(self.org_a, INSTANCE_A, body, WEBHOOK_SECRET_A)
            if status != 200:
                raise RuntimeError("seed text webhook answered %s: %s" % (status, json.dumps(payload)[:300]))
        body_b = text_event(ORG_B_JID, "MSG-B1", "RX-07 org B seed", push_name="Bruno Org B")
        body_b["instance"] = INSTANCE_B
        status, payload = self.webhook(self.org_b, INSTANCE_B, body_b, WEBHOOK_SECRET_B)
        if status != 200:
            raise RuntimeError("org B seed webhook answered %s: %s" % (status, json.dumps(payload)[:300]))
        contact_conv = self.find_conversation(self.org_a, CONTACT_PEER, op1)
        group_conv = self.find_conversation(self.org_a, GROUP_JID, op1)
        late_conv = self.find_conversation(self.org_a, LATE_PEER, op1)
        orgb_conv = self.find_conversation(self.org_b, ORG_B_PEER, self.tokens["orgb_operator"]["jwt"])
        self.ids.update({
            "contact_conversation": contact_conv,
            "group_conversation": group_conv,
            "late_conversation": late_conv,
            "orgb_conversation": orgb_conv,
            "contact_target": self.message_id_by_text(self.org_a, contact_conv, op1, "RX-07 contact seed one"),
            "contact_second": self.message_id_by_text(self.org_a, contact_conv, op1, "RX-07 contact seed two"),
            "group_shared": self.message_id_by_text(self.org_a, group_conv, op1, "RX-07 group seed shared"),
            "group_target": self.message_id_by_text(self.org_a, group_conv, op1, "RX-07 group seed two"),
            "late_seed": self.message_id_by_text(self.org_a, late_conv, op1, "RX-07 late seed"),
        })
        for conv in (contact_conv, group_conv, late_conv):
            self.wait_agent_reply(self.org_a, conv, op1)
        self.wait_agent_reply(self.org_b, orgb_conv, self.tokens["orgb_operator"]["jwt"])
        self.scenario("seed", "Fictitious seeding through the real webhook route", True, "orgs, agents, integrations, departments, memberships and seed messages created; agent replies settled")

    def api_phase(self):
        op1 = self.tokens["operator1"]["jwt"]
        viewer = self.tokens["viewer"]["jwt"]
        foreign = self.tokens["foreign_operator"]["jwt"]
        orgb = self.tokens["orgb_operator"]["jwt"]
        contact = self.ids["contact_conversation"]
        target = self.ids["contact_target"]
        before = len(self.messages_of(self.org_a, contact, op1))
        status, _ = self.webhook(self.org_a, INSTANCE_A, reaction_event(CONTACT_JID, "EV-BADSECRET", "MSG-C1", False, "👍", int(time.time() * 1000), push_name="Carol Contact"), "wrong-secret")
        after = len(self.messages_of(self.org_a, contact, op1))
        self.scenario("webhook-secret", "Webhook without the secret is refused and writes nothing", status == 401 and after == before, "status=%s messages %s->%s" % (status, before, after))
        fstatus, _ = self.api("GET", "/admin/v1/orgs/%s/conversations/%s/messages" % (self.org_a, contact), foreign)
        vstatus, vpayload = self.api("GET", "/admin/v1/orgs/%s/conversations/%s/reactions?message_ids=%s" % (self.org_a, contact, target), foreign)
        self.scenario("foreign-reads", "Foreign department operator gets neither messages nor reactions", fstatus == 404 and vstatus == 404, "messages status=%s reactions status=%s" % (fstatus, vstatus))
        ostatus, _ = self.api("GET", "/admin/v1/orgs/%s/conversations/%s/messages" % (self.org_a, contact), orgb)
        self.scenario("second-org-read", "Second organization identity cannot read the first organization", ostatus in (403, 404), "status=%s" % ostatus)
        items = self.messages_of(self.org_a, contact, op1)
        fields_ok = all(("reactions" in item and "reactions_revision" in item and "can_react" in item) for item in items)
        vitem = self.reaction_view(self.org_a, contact, target, op1)
        vviewer = self.reaction_view(self.org_a, contact, target, viewer)
        self.scenario("read-fields", "Message list and batch reads carry reactions, revision and can_react by level", fields_ok and vitem.get("can_react") is True and vviewer.get("can_react") is False, "list fields=%s operator can_react=%s viewer can_react=%s" % (fields_ok, vitem.get("can_react"), vviewer.get("can_react")))
        put_status, _ = self.api("PUT", "/admin/v1/orgs/%s/conversations/%s/messages/%s/reaction" % (self.org_a, contact, target), viewer, {"emoji": "👍"})
        self.scenario("viewer-put", "Read-level viewer PUT reaction is refused", put_status == 403, "status=%s" % put_status)
        self.sse_phase()

    def sse_phase(self):
        op1 = self.tokens["operator1"]["jwt"]
        foreign = self.tokens["foreign_operator"]["jwt"]
        contact = self.ids["contact_conversation"]
        second = self.ids["contact_second"]
        base_view = self.reaction_view(self.org_a, contact, second, op1)
        base_revision = int(base_view.get("reactions_revision") or 0)
        frames_foreign, stop_foreign, _ = self.sse_collect(self.org_a, foreign, 10)
        time.sleep(1.5)
        frames_op, stop_op, _ = self.sse_collect(self.org_a, op1, 10)
        time.sleep(1.5)
        now = int(time.time() * 1000)
        status, _ = self.webhook(self.org_a, INSTANCE_A, reaction_event(CONTACT_JID, "EV-SSE-1", "MSG-C2", False, "😮", now + 1000, push_name="Carol Contact"), WEBHOOK_SECRET_A)
        time.sleep(4)
        stop_op.set()
        stop_foreign.set()
        time.sleep(0.5)
        saw_op = any("message.reactions" in frame and second in frame for frame in frames_op)
        saw_foreign = any("message.reactions" in frame and second in frame for frame in frames_foreign)
        self.scenario("sse-operator", "Operator receives the ids-only message.reactions event", status == 200 and saw_op and not saw_foreign, "webhook=%s operator saw=%s foreign saw=%s base_revision=%s" % (status, saw_op, saw_foreign, base_revision))
        self.webhook(self.org_a, INSTANCE_A, reaction_event(CONTACT_JID, "EV-SSE-2", "MSG-C2", False, "", now + 2000, push_name="Carol Contact"), WEBHOOK_SECRET_A)
        time.sleep(1)

    def wait_llm_stable(self, seconds=60):
        deadline = time.time() + seconds
        last = -1
        stable = 0
        while time.time() < deadline:
            current = self.counter.snapshot()["llm_requests"]
            if current == last:
                stable += 1
                if stable >= 3:
                    return current
            else:
                stable = 0
                last = current
            time.sleep(1)
        return self.counter.snapshot()["llm_requests"]

    def list_snapshot(self, org, token):
        payload = self.require("GET", "/admin/v1/orgs/%s/conversations?limit=100" % org, token, None, 200, "list conversations")
        items = payload.get("items") or []
        return {"order": [item["id"] for item in items], "unread": {item["id"]: item.get("unread") for item in items}}

    def run_browser(self):
        config = {
            "base_url": self.base_url,
            "out_dir": str(self.out_dir),
            "work_dir": str(self.workdir),
            "org_a": self.org_a,
            "org_b": self.org_b,
            "actors": self.tokens,
            "ids": self.ids,
            "webhook": {
                "org_a": self.org_a,
                "instance_a": INSTANCE_A,
                "secret_a": WEBHOOK_SECRET_A,
                "org_b": self.org_b,
                "instance_b": INSTANCE_B,
                "secret_b": WEBHOOK_SECRET_B,
                "evolution_url": self.evo_url,
                "llm_url": self.llm_url,
            },
            "peers": {
                "contact_jid": CONTACT_JID,
                "late_jid": LATE_JID,
                "group_jid": GROUP_JID,
                "participant_a": PARTICIPANT_A,
                "participant_a_alt": PARTICIPANT_A_ALT,
                "participant_b": PARTICIPANT_B,
                "participant_b_alt": PARTICIPANT_B_ALT,
                "participant_c": PARTICIPANT_C,
                "participant_c_alt": PARTICIPANT_C_ALT,
            },
        }
        config_path = self.workdir / "rx07-browser-config.json"
        config_path.write_text(json.dumps(config), encoding="utf-8")
        os.chmod(config_path, 0o600)
        proof = REPO_ROOT / "console" / "scripts" / "reactions-proof.mjs"
        log_path = self.out_dir / "browser.log"
        request_path = self.workdir / "restart-request.json"
        done_path = self.workdir / "restart-done.json"
        with open(log_path, "wb") as log:
            proc = subprocess.Popen(["node", str(proof), "--config", str(config_path)], stdout=log, stderr=subprocess.STDOUT, cwd=str(REPO_ROOT))
            restarted = False
            deadline = time.time() + 1500
            while proc.poll() is None:
                if time.time() > deadline:
                    proc.kill()
                    raise RuntimeError("browser proof timed out; tail in browser.log")
                if not restarted and request_path.exists():
                    self.harness.restart()
                    done_path.write_text(json.dumps({"restarted_at": int(time.time() * 1000)}), encoding="utf-8")
                    restarted = True
                    self.scenario("harness-restart", "Harness restarted on coordinator request during the browser run", True, "restart count=%s" % self.harness.starts)
                time.sleep(0.2)
            code = proc.returncode
        report_path = self.out_dir / "browser-report.json"
        if report_path.exists():
            self.browser_report = json.loads(report_path.read_text(encoding="utf-8"))
        for entry in self.browser_report.get("scenarios") or []:
            self.scenarios.append(entry)
        if code != 0 and not self.browser_report:
            self.scenario("browser", "Browser proof exited nonzero without a report", False, "exit=%s; see browser.log" % code)
        return code

    def run(self):
        started = time.time()
        self.out_dir.mkdir(parents=True, exist_ok=True)
        (self.out_dir / "screenshots").mkdir(parents=True, exist_ok=True)
        binary_sha = hashlib.sha256(self.binary.read_bytes()).hexdigest()
        try:
            commit = subprocess.run(["git", "-C", str(REPO_ROOT), "rev-parse", "HEAD"], capture_output=True, text=True, timeout=30).stdout.strip() or "unknown"
        except Exception:
            commit = "unknown"
        harness_port = pick_port(18795)
        evolution_port = pick_port(18796, taken={harness_port})
        llm_port = pick_port(18797, taken={harness_port, evolution_port})
        self.base_url = "http://127.0.0.1:%d" % harness_port
        self.evo_url = "http://127.0.0.1:%d" % evolution_port
        self.llm_url = "http://127.0.0.1:%d" % llm_port
        fatal = ""
        llm_baseline = 0
        snapshot_before = None
        try:
            self.evo_server = start_fake(make_evolution_handler(self.counter), evolution_port)
            self.llm_server = start_fake(make_llm_handler(self.counter), llm_port)
            global_hash, jwks_path, key_path = self.setup_identity()
            self.make_tokens(key_path)
            env = dict(os.environ)
            env["POPH_CIPHER_KEY"] = CIPHER_KEY
            env["EVOLUTION_API_KEY"] = EVOLUTION_KEY
            env["RX07_WEBHOOK_SECRET_A"] = WEBHOOK_SECRET_A
            env["RX07_WEBHOOK_SECRET_B"] = WEBHOOK_SECRET_B
            env["RX07_LLM_KEY"] = LLM_KEY
            data_dir = self.workdir / "data"
            data_dir.mkdir(parents=True, exist_ok=True)
            config_path = self.workdir / "poph.toml"
            write_config(config_path, str(data_dir), harness_port, llm_port, evolution_port, global_hash, str(jwks_path), False, "", "", "", "")
            self.harness = Harness(self.binary, config_path, self.workdir, self.base_url, env)
            self.harness.start()
            self.phase1_seed(self.harness)
            self.harness.stop()
            write_config(config_path, str(data_dir), harness_port, llm_port, evolution_port, global_hash, str(jwks_path), True, self.org_a, self.ids["integration_a"], self.org_b, self.ids["integration_b"])
            self.harness.start()
            self.phase2_seed()
            llm_baseline = self.wait_llm_stable()
            self.scenario("llm-baseline", "Fake LLM settled after seeding", True, "requests after seeding=%s" % llm_baseline)
            op1 = self.tokens["operator1"]["jwt"]
            snapshot_before = self.list_snapshot(self.org_a, op1)
            self.api_phase()
            self.run_browser()
        except Exception as error:
            fatal = traceback.format_exc()
            tail = fatal.splitlines()[-1] if fatal.splitlines() else str(error)
            self.scenario("fatal", "Simulation aborted", False, tail[:600])
        finally:
            if self.harness is not None:
                self.harness.stop()
            for server in (self.evo_server, self.llm_server):
                if server is not None:
                    server.shutdown()
        snap = self.counter.snapshot()
        browser_latency = self.browser_report.get("latency") or {}
        browser_llm = self.browser_report.get("llm") or {}
        during = browser_llm.get("during_reactions")
        if during is None:
            during = snap["llm_requests"] - llm_baseline
            self.scenario("llm-zero", "Zero LLM requests caused by reactions", False, "browser segments unavailable; total delta=%s" % during)
        else:
            self.scenario("llm-zero", "Zero LLM requests caused by reactions", during == 0, "browser-measured during reactions=%s total=%s baseline=%s" % (during, snap["llm_requests"], llm_baseline))
        if snapshot_before is not None and self.harness is not None:
            try:
                op1 = self.tokens["operator1"]["jwt"]
                self.harness.start()
                try:
                    after = self.list_snapshot(self.org_a, op1)
                finally:
                    self.harness.stop()
                contact = self.ids.get("contact_conversation")
                group = self.ids.get("group_conversation")
                relative_before = [x for x in snapshot_before["order"] if x in (contact, group)]
                relative_after = [x for x in after["order"] if x in (contact, group)]
                unread_ok = after["unread"].get(contact) in (0, None)
                self.scenario("list-order", "Conversation relative order preserved across reactions", relative_before == relative_after and unread_ok, "before=%s after=%s contact unread=%s" % (relative_before, relative_after, after["unread"].get(contact)))
            except Exception as error:
                self.scenario("list-order", "Conversation relative order preserved across reactions", False, str(error)[:400])
        screenshots = sorted(str(p) for p in (self.out_dir / "screenshots").glob("*.png"))
        all_pass = all(entry["pass"] for entry in self.scenarios) and not fatal
        report = {
            "binary": str(self.binary),
            "binary_sha256": binary_sha,
            "commit": commit,
            "base_url": self.base_url,
            "evolution_url": self.evo_url,
            "llm_url": self.llm_url,
            "duration_seconds": round(time.time() - started, 1),
            "fatal": fatal[-2000:] if fatal else "",
            "scenarios": self.scenarios,
            "latency": browser_latency,
            "llm": {
                "requests_total": snap["llm_requests"],
                "requests_after_seeding": llm_baseline,
                "requests_during_reactions": during,
                "browser_segments": browser_llm,
            },
            "evolution": {
                "send_reaction_calls": snap["send_reaction"],
                "send_text_calls": snap["send_text"],
                "find_messages_calls": snap["find_messages"],
                "send_reaction_bodies": snap["send_reaction_calls"][-40:],
            },
            "screenshots": screenshots,
            "ids": {k: v for k, v in self.ids.items()},
            "orgs": {"org_a": self.org_a, "org_b": self.org_b},
            "pass": all_pass,
        }
        report_path = self.out_dir / "report.json"
        report_path.write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
        harness_log = self.workdir / "harness.log"
        if harness_log.exists():
            shutil.copyfile(harness_log, self.out_dir / "harness.log")
        print(json.dumps({
            "pass": all_pass,
            "scenarios_passed": sum(1 for entry in self.scenarios if entry["pass"]),
            "scenarios_total": len(self.scenarios),
            "latency_p95_ms": browser_latency.get("p95_ms"),
            "llm_during_reactions": during,
            "report": str(report_path),
        }, ensure_ascii=False))
        shutil.rmtree(self.workdir, ignore_errors=True)
        return 0 if all_pass else 1


def main():
    parser = argparse.ArgumentParser(description="RX-07 isolated multi-user reaction proof")
    parser.add_argument("--binary", required=True, help="path to the poph binary built from this worktree")
    parser.add_argument("--out", required=True, help="output directory for report.json, logs and screenshots")
    args = parser.parse_args()
    sim = Sim(args.binary, args.out)
    return sim.run()


if __name__ == "__main__":
    sys.exit(main())

