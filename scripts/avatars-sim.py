#!/usr/bin/env python3
import argparse
import hashlib
import io
import json
import os
import select
import shutil
import signal
import socket
import socketserver
import sqlite3
import stat
import subprocess
import sys
import tempfile
import threading
import time
import traceback
import urllib.error
import urllib.parse
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

SECRET_HEADER = "X-Evolution-Webhook-Secret"
ISSUER = "https://auth.ava07.test"
AUDIENCE = "ava07-harness"
TENANT_A = "ava07-org-a"
TENANT_B = "ava07-org-b"
INSTANCE_A = "ava07-a"
INSTANCE_A2 = "ava07-a2"
INSTANCE_B = "ava07-b"
PHONE_A = "5511000000099"
PHONE_A2 = "5511000000098"
PHONE_B = "5511000000097"
WEBHOOK_SECRET_A = "ava07-webhook-secret-a"
WEBHOOK_SECRET_A2 = "ava07-webhook-secret-a2"
WEBHOOK_SECRET_B = "ava07-webhook-secret-b"
EVOLUTION_KEY = "ava07-evolution-key"
LLM_KEY = "ava07-llm-key"
CIPHER_KEY = "ava07-throwaway-cipher-key"
HARNESS_PORT = 18895
EVOLUTION_PORT = 18896
CDN_PORT = 18897
LLM_PORT = 18898
CDN_HOSTNAME = "localhost4"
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
  const jwks = { keys: [{ kty: "OKP", crv: "Ed25519", x: pub.x, kid: "ava07-key-1", use: "sig", alg: "EdDSA" }] };
  writeFileSync(process.argv[3], JSON.stringify(jwks));
} else if (mode === "sign") {
  const pem = readFileSync(process.argv[3], "utf8");
  const claims = JSON.parse(process.argv[4]);
  const key = createPrivateKey(pem);
  const enc = (value) => Buffer.from(JSON.stringify(value)).toString("base64url");
  const head = enc({ alg: "EdDSA", typ: "JWT", kid: "ava07-key-1" });
  const body = enc(claims);
  const input = head + "." + body;
  const sig = sign(null, Buffer.from(input), key).toString("base64url");
  process.stdout.write(input + "." + sig);
}
"""
JWT_TOOL_SOURCE = JWT_TOOL_SOURCE.replace(
    'import { readFileSync, writeFileSync } from "node:fs";',
    'import { readFileSync, writeFileSync } from "node:fs";',
)

FIXTURES = {
    "main": {
        "peer": "5511000000001",
        "jid": "5511000000001@s.whatsapp.net",
        "name": "Fixture Main",
        "asset": "main",
        "text": "Fixture main message",
    },
    "no_pic": {
        "peer": "5511000000002",
        "jid": "5511000000002@s.whatsapp.net",
        "name": "Fixture No Picture",
        "asset": None,
        "text": "Fixture no picture message",
    },
    "lid": {
        "peer": "100000000000001@lid",
        "jid": "100000000000001@lid",
        "name": "Fixture LID",
        "asset": "lid",
        "text": "Fixture LID message",
    },
    "alias": {
        "peer": "5511000000003",
        "jid": "5511000000003@s.whatsapp.net",
        "alias_jid": "100000000000003@lid",
        "name": "Fixture Alias",
        "asset": "alias",
        "text": "Fixture alias message",
    },
    "group": {
        "peer": "120363000000000001@g.us",
        "jid": "120363000000000001@g.us",
        "participant": "5511000000101@s.whatsapp.net",
        "participant_name": "Participant One",
        "name": "Fixture Group",
        "asset": "group",
        "text": "Fixture group message",
    },
    "device": {
        "peer": "5511000000004",
        "jid": "5511000000004@s.whatsapp.net",
        "name": "Fixture Device",
        "asset": "device-contact",
        "text": "Fixture device inbound",
        "device_text": "Fixture device typed on phone",
    },
    "efficiency": {
        "peer": "5511000000005",
        "jid": "5511000000005@s.whatsapp.net",
        "name": "Fixture Efficiency",
        "asset": "efficiency",
        "text": "Fixture efficiency message",
    },
    "parallel": {
        "peer": "5511000000006",
        "jid": "5511000000006@s.whatsapp.net",
        "name": "Fixture Parallel",
        "asset": "parallel",
        "text": "Fixture parallel message",
    },
    "evolution_down": {
        "peer": "5511000000007",
        "jid": "5511000000007@s.whatsapp.net",
        "name": "Fixture Evolution Down",
        "asset": "evolution-down",
        "text": "Fixture evolution down message",
    },
    "html": {
        "peer": "5511000000008",
        "jid": "5511000000008@s.whatsapp.net",
        "name": "Fixture HTML",
        "asset": "html",
        "text": "Fixture html message",
    },
    "svg": {
        "peer": "5511000000009",
        "jid": "5511000000009@s.whatsapp.net",
        "name": "Fixture SVG",
        "asset": "svg",
        "text": "Fixture svg message",
    },
    "oversize": {
        "peer": "5511000000010",
        "jid": "5511000000010@s.whatsapp.net",
        "name": "Fixture Oversize",
        "asset": "oversize",
        "text": "Fixture oversize message",
    },
    "redirect": {
        "peer": "5511000000011",
        "jid": "5511000000011@s.whatsapp.net",
        "name": "Fixture Redirect",
        "asset": "redirect",
        "text": "Fixture redirect message",
    },
    "cdn403": {
        "peer": "5511000000012",
        "jid": "5511000000012@s.whatsapp.net",
        "name": "Fixture CDN 403",
        "asset": "cdn403-live",
        "text": "Fixture cdn 403 message",
    },
    "cdn404": {
        "peer": "5511000000013",
        "jid": "5511000000013@s.whatsapp.net",
        "name": "Fixture CDN 404",
        "asset": None,
        "text": "Fixture cdn 404 message",
    },
    "cdn410": {
        "peer": "5511000000014",
        "jid": "5511000000014@s.whatsapp.net",
        "name": "Fixture CDN 410",
        "asset": None,
        "text": "Fixture cdn 410 message",
    },
    "delay": {
        "peer": "5511000000015",
        "jid": "5511000000015@s.whatsapp.net",
        "name": "Fixture Delay",
        "asset": "delay",
        "text": "Fixture delay message",
    },
    "swap": {
        "peer": "5511000000016",
        "jid": "5511000000016@s.whatsapp.net",
        "name": "Fixture Swap",
        "asset": "swap-old",
        "text": "Fixture swap message",
    },
    "expiry": {
        "peer": "5511000000017",
        "jid": "5511000000017@s.whatsapp.net",
        "name": "Fixture Expiry",
        "asset": "expiry-old",
        "text": "Fixture expiry message",
    },
    "stale": {
        "peer": "5511000000018",
        "jid": "5511000000018@s.whatsapp.net",
        "name": "Fixture Stale",
        "asset": "stale",
        "text": "Fixture stale message",
    },
    "new_live": {
        "peer": "5511000000019",
        "jid": "5511000000019@s.whatsapp.net",
        "name": "Fixture New Live",
        "asset": "new-live",
        "text": "Fixture new live message",
    },
    "missing_row": {
        "peer": "5511000000020",
        "jid": "5511000000020@s.whatsapp.net",
        "name": "Fixture Missing Row",
        "asset": "missing-row",
        "text": "Fixture missing row message",
    },
    "assignee": {
        "peer": "5511000000022",
        "jid": "5511000000022@s.whatsapp.net",
        "name": "Fixture Assigned",
        "asset": "assignee",
        "text": "Fixture assigned message",
    },
    "sse": {
        "peer": "5511000000023",
        "jid": "5511000000023@s.whatsapp.net",
        "name": "Fixture SSE",
        "asset": "sse-old",
        "text": "Fixture sse message",
    },
    "orgb": {
        "peer": "5511000000001",
        "jid": "5511000000001@s.whatsapp.net",
        "name": "Fixture Org B",
        "asset": None,
        "text": "Fixture org b message",
    },
    "integration_two": {
        "peer": "5511000000001",
        "jid": "5511000000001@s.whatsapp.net",
        "name": "Fixture Integration Two",
        "asset": "integration-two",
        "text": "Fixture integration two message",
    },
}
ASSET_FORMATS = {
    "main": "jpeg",
    "lid": "png",
    "alias": "webp",
    "group": "webp",
    "device-contact": "jpeg",
    "account": "png",
    "efficiency": "jpeg",
    "parallel": "png",
    "evolution-down": "jpeg",
    "cdn403-live": "jpeg",
    "delay": "png",
    "swap-old": "jpeg",
    "swap-new": "png",
    "swap-newer": "webp",
    "expiry-old": "jpeg",
    "expiry-new": "png",
    "stale": "jpeg",
    "new-live": "webp",
    "missing-row": "png",
    "assignee": "jpeg",
    "sse-old": "jpeg",
    "sse-new": "png",
    "integration-two": "webp",
    "account-main": "jpeg",
}


def now_ms():
    return int(time.time() * 1000)


def sha256_hex(data):
    return hashlib.sha256(data).hexdigest()


def toml_str(value):
    return json.dumps(str(value), ensure_ascii=False)


def json_response(handler, status, payload, headers=None):
    raw = json.dumps(payload).encode()
    handler.send_response(status)
    handler.send_header("Content-Type", "application/json")
    handler.send_header("Content-Length", str(len(raw)))
    if headers:
        for key, value in headers.items():
            handler.send_header(key, value)
    handler.end_headers()
    handler.wfile.write(raw)


def read_raw(handler):
    size = int(handler.headers.get("Content-Length") or 0)
    return handler.rfile.read(size) if size > 0 else b""


def read_json(handler):
    raw = read_raw(handler)
    if not raw:
        return {}
    try:
        value = json.loads(raw)
        return value if isinstance(value, dict) else {}
    except ValueError:
        return {}


def parse_body(raw):
    if not raw:
        return {}
    try:
        value = json.loads(raw)
        return value if isinstance(value, dict) else {"value": value}
    except ValueError:
        return {"raw": raw.decode("utf-8", "replace")[:500]}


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
            return response.status, parse_body(raw), dict(response.headers)
    except urllib.error.HTTPError as error:
        return error.code, parse_body(error.read()), dict(error.headers)


def http_raw(method, url, token=None, headers=None, timeout=30):
    hdrs = {}
    if token:
        hdrs["Authorization"] = "Bearer " + token
    if headers:
        hdrs.update(headers)
    request = urllib.request.Request(url, headers=hdrs, method=method)
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            return response.status, response.read(), dict(response.headers)
    except urllib.error.HTTPError as error:
        return error.code, error.read(), dict(error.headers)


def pick_port(preferred, taken=()):
    port = preferred
    for _ in range(80):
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


class QuietThreadingHTTPServer(ThreadingHTTPServer):
    def handle_error(self, request, client_address):
        pass


def start_fake(handler, port):
    server = QuietThreadingHTTPServer(("127.0.0.1", port), handler)
    server.daemon_threads = True
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    return server


class ForwardHandler(socketserver.BaseRequestHandler):
    def handle(self):
        target = self.server.target
        try:
            backend = socket.create_connection(target, timeout=10)
        except OSError:
            return
        sockets = [self.request, backend]
        try:
            while True:
                readable, _, _ = select.select(sockets, [], [], 30)
                if not readable:
                    break
                for source in readable:
                    other = backend if source is self.request else self.request
                    chunk = source.recv(65536)
                    if not chunk:
                        return
                    other.sendall(chunk)
        except OSError:
            return
        finally:
            try:
                backend.close()
            except OSError:
                pass


class ForwardServer(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True


def start_forwarder(target_port):
    server = ForwardServer(("127.0.0.1", 80), ForwardHandler)
    server.target = ("127.0.0.1", target_port)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    return server


class FakeEvolutionHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, fmt, *args):
        pass

    def runner(self):
        return self.server.runner

    def do_GET(self):
        runner = self.runner()
        parsed = urllib.parse.urlsplit(self.path)
        path = parsed.path
        if path == "/__ava07/counters":
            json_response(self, 200, runner.counter_snapshot())
            return
        if path == "/__ava07/db/avatar":
            query = urllib.parse.parse_qs(parsed.query)
            handle = (query.get("handle") or [""])[0]
            org = (query.get("org") or [""])[0]
            integration = (query.get("integration") or [""])[0]
            kind = (query.get("kind") or ["contact"])[0]
            identity = (query.get("identity") or [""])[0]
            if handle:
                info = runner.handle_info(handle)
                org = info["org"]
                integration = info["integration"]
                kind = info["kind"]
                identity = info["identity"]
            row = runner.db_avatar(org, integration, kind, identity)
            json_response(self, 200, {"row": row})
            return
        if path == "/__ava07/db/files":
            query = urllib.parse.parse_qs(parsed.query)
            org = (query.get("org") or [""])[0]
            json_response(self, 200, {"files": runner.db_files(org)})
            return
        if path == "/__ava07/db/last_event":
            query = urllib.parse.parse_qs(parsed.query)
            org = (query.get("org") or [""])[0]
            kind = (query.get("kind") or ["conversation.avatar"])[0]
            conversation = (query.get("conversation") or [None])[0]
            json_response(self, 200, {"event": runner.db_last_event(org, kind, conversation)})
            return
        if path == "/__ava07/db/summary":
            query = urllib.parse.parse_qs(parsed.query)
            org = (query.get("org") or [""])[0]
            json_response(self, 200, runner.db_summary(org))
            return
        if path == "/instance/fetchInstances":
            with runner.lock:
                runner.evolution_routes["fetchInstances"] += 1
                payload = [
                    {
                        "name": name,
                        "connectionState": "open",
                        "ownerJid": phone + "@s.whatsapp.net",
                    }
                    for name, phone in (
                        (INSTANCE_A, PHONE_A),
                        (INSTANCE_A2, PHONE_A2),
                        (INSTANCE_B, PHONE_B),
                    )
                ]
            json_response(self, 200, payload)
            return
        if path.startswith("/instance/connectionState/"):
            with runner.lock:
                runner.evolution_routes["connectionState"] += 1
            json_response(self, 200, {"instance": {"state": "open"}})
            return
        json_response(self, 404, {"error": "not_found"})

    def do_POST(self):
        runner = self.runner()
        parsed = urllib.parse.urlsplit(self.path)
        path = parsed.path
        body = read_json(self)
        if path == "/__ava07/age":
            handle = body.get("handle")
            if handle:
                info = runner.handle_info(handle)
                org = info["org"]
                integration = info["integration"]
                kind = info["kind"]
                identity = info["identity"]
            else:
                org = body.get("org", "")
                integration = body.get("integration", "")
                kind = body.get("kind", "contact")
                identity = body.get("identity", "")
            mode = body.get("mode", "soft")
            row = runner.age_avatar(org, integration, kind, identity, mode)
            json_response(self, 200, {"row": row})
            return
        if path == "/__ava07/contact_state":
            handle = body.get("handle", "")
            instance = body.get("instance")
            jid = body.get("jid")
            if handle:
                info = runner.handle_info(handle)
                instance = info["instance"]
                jid = info["jid"]
            if not instance or not jid:
                json_response(self, 400, {"error": "instance and jid required"})
                return
            with runner.lock:
                entry = runner.contacts.setdefault((instance, jid), {})
                for field in (
                    "find_asset",
                    "find_expired",
                    "live_asset",
                    "live_expired",
                    "find_delay_ms",
                    "live_delay_ms",
                    "find_status",
                    "live_status",
                ):
                    if field in body:
                        entry[field] = body[field]
            json_response(self, 200, {"ok": True, "contact": runner.contact_public(instance, jid)})
            return
        if path == "/__ava07/evolution_mode":
            with runner.lock:
                runner.evolution_down = bool(body.get("down", False))
            json_response(self, 200, {"down": runner.evolution_down})
            return
        if path == "/__ava07/clear_avatar":
            handle = body.get("handle")
            if handle:
                info = runner.handle_info(handle)
                org = info["org"]
                integration = info["integration"]
                kind = info["kind"]
                identity = info["identity"]
            else:
                org = body.get("org", "")
                integration = body.get("integration", "")
                kind = body.get("kind", "contact")
                identity = body.get("identity", "")
            deleted = runner.delete_avatar(org, integration, kind, identity)
            json_response(self, 200, {"deleted": deleted})
            return
        if path == "/__ava07/harness_restart":
            try:
                with runner.lock:
                    runner.restart_harness()
                json_response(self, 200, {"ok": True, "starts": runner.harness.starts})
            except Exception as error:
                json_response(self, 500, {"ok": False, "error": str(error)[:300]})
            return
        if path.startswith("/chat/findContacts/"):
            instance = path.split("/chat/findContacts/", 1)[1]
            runner.record_find_contact(instance, body)
            with runner.lock:
                entry = dict(runner.contacts.get((instance, body.get("where", {}).get("remoteJid")), {}))
                down = runner.evolution_down
            if not isinstance(body.get("where"), dict) or not body.get("where", {}).get("remoteJid"):
                with runner.lock:
                    runner.find_contacts_without_where += 1
                json_response(self, 400, {"error": "where.remoteJid required"})
                return
            if down:
                json_response(self, 503, {"error": "simulated_down"})
                return
            status = entry.get("find_status")
            if status:
                json_response(self, int(status), {"error": "simulated_status"})
                return
            delay = entry.get("find_delay_ms") or 0
            if delay:
                time.sleep(delay / 1000.0)
            jid = body["where"]["remoteJid"]
            if not entry:
                json_response(self, 200, [])
                return
            url = None
            if entry.get("find_asset"):
                url = runner.make_url(entry["find_asset"], bool(entry.get("find_expired", False)))
            row = {
                "id": "fixture-contact",
                "remoteJid": jid,
                "pushName": "Fixture",
                "profilePicUrl": url,
                "createdAt": "2026-12-14T00:00:00.000Z",
                "updatedAt": "2026-12-14T00:00:00.000Z",
                "instanceId": instance,
                "isGroup": jid.endswith("@g.us"),
                "isSaved": False,
                "type": "contact",
            }
            json_response(self, 200, [row])
            return
        if path.startswith("/chat/fetchProfilePictureUrl/"):
            instance = path.split("/chat/fetchProfilePictureUrl/", 1)[1]
            runner.record_profile_picture(instance, body)
            with runner.lock:
                entry = dict(runner.contacts.get((instance, body.get("number")), {}))
                down = runner.evolution_down
            if not body.get("number"):
                json_response(self, 400, {"error": "number required"})
                return
            if down:
                json_response(self, 503, {"error": "simulated_down"})
                return
            status = entry.get("live_status")
            if status:
                json_response(self, int(status), {"error": "simulated_status"})
                return
            delay = entry.get("live_delay_ms") or 0
            if delay:
                time.sleep(delay / 1000.0)
            jid = body["number"]
            url = None
            if entry.get("live_asset"):
                url = runner.make_url(entry["live_asset"], bool(entry.get("live_expired", False)))
            json_response(self, 200, {"wuid": jid, "profilePictureUrl": url})
            return
        if path.startswith("/message/sendText/"):
            route = "sendText"
            with runner.lock:
                runner.evolution_routes[route] += 1
                n = runner.evolution_routes[route]
            json_response(
                self,
                200,
                {
                    "key": {"id": "runner-text-%d" % n, "remoteJid": body.get("number"), "fromMe": True},
                    "messageTimestamp": int(time.time()),
                },
            )
            return
        if path.startswith("/message/sendMedia/"):
            with runner.lock:
                runner.evolution_routes["sendMedia"] += 1
                n = runner.evolution_routes["sendMedia"]
            json_response(
                self,
                200,
                {
                    "key": {"id": "runner-media-%d" % n, "remoteJid": body.get("number"), "fromMe": True},
                    "messageTimestamp": int(time.time()),
                },
            )
            return
        if path.startswith("/message/sendReaction/"):
            with runner.lock:
                runner.evolution_routes["sendReaction"] += 1
            json_response(self, 200, {"ok": True})
            return
        if path.startswith("/chat/sendPresence/"):
            with runner.lock:
                runner.evolution_routes["sendPresence"] += 1
            json_response(self, 200, {"ok": True})
            return
        if path.startswith("/chat/findMessages/"):
            with runner.lock:
                runner.evolution_routes["findMessages"] += 1
            json_response(self, 200, {"messages": {"records": []}})
            return
        if path.startswith("/instance/create") or path.startswith("/webhook/set/") or path.startswith("/settings/set/"):
            json_response(self, 200, {"ok": True})
            return
        json_response(self, 200, {})

    def do_DELETE(self):
        json_response(self, 200, {"ok": True})


class FakeCdnHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, fmt, *args):
        pass

    def do_GET(self):
        runner = self.server.runner
        parsed = urllib.parse.urlsplit(self.path)
        path = parsed.path
        target = runner.cdn_lookup(path)
        with runner.lock:
            runner.cdn_calls[path] = runner.cdn_calls.get(path, 0) + 1
            runner.cdn_total += 1
        if target is None:
            body = b"not found"
            self.send_response(404)
            self.send_header("Content-Type", "text/plain")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        delay = target.get("delay", 0)
        if delay:
            time.sleep(delay)
        kind = target.get("kind")
        if kind == "redirect":
            self.send_response(target.get("status", 302))
            self.send_header("Location", target.get("location", "http://localhost4/cdn/redirect-target"))
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        if kind == "status":
            body = target.get("body", b"")
            self.send_response(int(target.get("status", 404)))
            self.send_header("Content-Type", target.get("content_type", "text/plain"))
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            if body:
                self.wfile.write(body)
            return
        body = target.get("body", b"")
        self.send_response(int(target.get("status", 200)))
        self.send_header("Content-Type", target.get("content_type", "application/octet-stream"))
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


class FakeLlmHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, fmt, *args):
        pass

    def do_GET(self):
        runner = self.server.runner
        if self.path.split("?")[0] == "/__ava07/counter":
            with runner.lock:
                json_response(self, 200, {"requests": runner.llm_requests})
            return
        json_response(self, 404, {"error": "not_found"})

    def do_POST(self):
        runner = self.server.runner
        read_raw(self)
        with runner.lock:
            runner.llm_requests += 1
        payload = (
            'data: {"choices":[{"delta":{"content":"AVA-07 simulated reply."}}]}\n\n'
            'data: {"choices":[{"delta":{},"finish_reason":"stop"}],'
            '"usage":{"prompt_tokens":10,"completion_tokens":4,"total_tokens":14}}\n\n'
            "data: [DONE]\n\n"
        ).encode()
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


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
            stdout=log,
            stderr=subprocess.STDOUT,
            cwd=str(self.workdir),
            env=self.env,
        )
        deadline = time.time() + 90
        while time.time() < deadline:
            if self.process.poll() is not None:
                raise RuntimeError(
                    "harness exited early with code %s; log tail: %s"
                    % (self.process.returncode, self.log_tail())
                )
            try:
                status, _, _ = http_call("GET", self.base_url + "/healthz", timeout=5)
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


class Simulation:
    def __init__(self, binary, out_dir):
        self.binary = Path(binary).resolve()
        self.out_dir = Path(out_dir).resolve()
        self.scenarios = []
        self.workdir = Path(tempfile.mkdtemp(prefix="ava07-"))
        self.lock = threading.RLock()
        self.harness = None
        self.evo_server = None
        self.cdn_server = None
        self.llm_server = None
        self.forwarder = None
        self.base_url = ""
        self.evo_url = ""
        self.cdn_url = ""
        self.llm_url = ""
        self.evolution_routes = {
            "findContacts": 0,
            "fetchProfilePictureUrl": 0,
            "sendText": 0,
            "sendMedia": 0,
            "sendReaction": 0,
            "sendPresence": 0,
            "findMessages": 0,
            "connectionState": 0,
            "fetchInstances": 0,
        }
        self.find_contacts_bodies = []
        self.profile_picture_bodies = []
        self.find_contacts_without_where = 0
        self.evolution_down = False
        self.contacts = {}
        self.cdn_calls = {}
        self.cdn_total = 0
        self.llm_requests = 0
        self.assets = {}
        self.asset_mime = {}
        self.cdn_routes = {}
        self.tokens = {}
        self.global_token = ""
        self.org_a = ""
        self.org_b = ""
        self.ids = {}
        self.handles = {}
        self.fixture_ids = {}
        self.asset_versions = {}
        self.browser_report = {}
        self.fatal = ""
        self.started_at = None
        self.browser_proc = None
        self.evo_server = None

    def scenario(self, sid, name, passed, detail):
        entry = {
            "id": sid,
            "name": name,
            "pass": bool(passed),
            "detail": str(detail)[:900],
        }
        self.scenarios.append(entry)
        print(("PASS " if passed else "FAIL ") + sid + " " + str(detail)[:240])
        return entry

    def api(self, method, path, token, body=None, headers=None, timeout=30):
        return http_call(method, self.base_url + path, token=token, body=body, headers=headers, timeout=timeout)

    def require(self, method, path, token, body, expect, label, headers=None):
        status, payload, _ = self.api(method, path, token, body, headers=headers)
        if status != expect:
            raise RuntimeError(
                "%s answered %s (expected %s): %s"
                % (label, status, expect, json.dumps(payload)[:300])
            )
        return payload

    def webhook(self, org, instance, body, secret):
        url = "%s/webhook/evolution/%s/%s" % (self.base_url, org, instance)
        return http_call("POST", url, body=body, headers={SECRET_HEADER: secret})

    def base_env(self):
        env = {
            "PATH": os.environ.get("PATH", "/usr/local/bin:/usr/bin:/bin"),
            "HOME": os.environ.get("HOME", "/tmp"),
            "LANG": "C.UTF-8",
            "LC_ALL": "C.UTF-8",
            "TMPDIR": os.environ.get("TMPDIR", "/tmp"),
        }
        return env

    def child_env(self):
        env = self.base_env()
        env["POPH_CIPHER_KEY"] = CIPHER_KEY
        env["EVOLUTION_API_KEY"] = EVOLUTION_KEY
        env["AVA07_LLM_KEY"] = LLM_KEY
        env["AVA07_WEBHOOK_SECRET_A"] = WEBHOOK_SECRET_A
        env["AVA07_WEBHOOK_SECRET_A2"] = WEBHOOK_SECRET_A2
        env["AVA07_WEBHOOK_SECRET_B"] = WEBHOOK_SECRET_B
        return env

    def make_image(self, seed, fmt):
        from PIL import Image, ImageDraw

        digest = hashlib.sha256(seed.encode()).digest()
        width = 192
        height = 192
        background = (digest[0] % 160 + 40, digest[1] % 160 + 40, digest[2] % 160 + 40)
        foreground = (digest[3] % 200 + 30, digest[4] % 200 + 30, digest[5] % 200 + 30)
        accent = (digest[6] % 220 + 20, digest[7] % 220 + 20, digest[8] % 220 + 20)
        image = Image.new("RGB", (width, height), background)
        draw = ImageDraw.Draw(image)
        for index in range(6):
            value = digest[9 + index]
            x0 = (value * 3 + index * 17) % width
            y0 = (digest[15 + index] * 2 + index * 23) % height
            x1 = min(width - 1, x0 + 30 + digest[21 + index] % 90)
            y1 = min(height - 1, y0 + 24 + digest[(27 + index) % 32] % 80)
            color = foreground if index % 2 == 0 else accent
            if index % 3 == 0:
                draw.ellipse((x0, y0, x1, y1), fill=color)
            else:
                draw.rectangle((x0, y0, x1, y1), fill=color)
        draw.line((0, height - 1, width - 1, 0), fill=accent, width=5)
        buffer = io.BytesIO()
        if fmt == "jpeg":
            image.save(buffer, "JPEG", quality=85)
        elif fmt == "png":
            image.save(buffer, "PNG")
        elif fmt == "webp":
            image.save(buffer, "WEBP", quality=85)
        else:
            raise RuntimeError("unsupported image format " + fmt)
        return buffer.getvalue()

    def prepare_assets(self):
        mimes = {"jpeg": "image/jpeg", "png": "image/png", "webp": "image/webp"}
        for name, fmt in ASSET_FORMATS.items():
            data = self.make_image("ava07:" + name, fmt)
            self.assets[name] = data
            self.asset_mime[name] = mimes[fmt]
            digest = sha256_hex(data)
            self.asset_versions[name] = digest[:16]
            self.cdn_routes["/cdn/" + name] = {
                "kind": "asset",
                "body": data,
                "content_type": mimes[fmt],
                "status": 200,
            }
        self.cdn_routes["/cdn/html"] = {
            "kind": "asset",
            "body": b"<!doctype html><html><body>not an image</body></html>",
            "content_type": "text/html",
            "status": 200,
        }
        self.cdn_routes["/cdn/svg"] = {
            "kind": "asset",
            "body": b'<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32"><rect width="32" height="32" fill="red"/></svg>',
            "content_type": "image/svg+xml",
            "status": 200,
        }
        self.cdn_routes["/cdn/oversize"] = {
            "kind": "asset",
            "body": b"\xff\xd8" + (b"\x00" * (300 * 1024)) + b"\xff\xd9",
            "content_type": "image/jpeg",
            "status": 200,
        }
        self.cdn_routes["/cdn/redirect"] = {
            "kind": "redirect",
            "status": 302,
            "location": "http://%s/cdn/redirect-target" % CDN_HOSTNAME,
        }
        self.cdn_routes["/cdn/redirect-target"] = {
            "kind": "asset",
            "body": self.assets["main"],
            "content_type": "image/jpeg",
            "status": 200,
        }
        for code in (403, 404, 410):
            self.cdn_routes["/cdn/status-%d" % code] = {
                "kind": "status",
                "status": code,
                "body": b"",
                "content_type": "text/plain",
            }
            self.cdn_routes["/cdn/status-%d-live" % code] = {
                "kind": "status",
                "status": code,
                "body": b"",
                "content_type": "text/plain",
            }
        self.cdn_routes["/cdn/delay"] = {
            "kind": "asset",
            "body": self.assets["delay"],
            "content_type": "image/png",
            "status": 200,
            "delay": 1.5,
        }

    def cdn_lookup(self, path):
        return self.cdn_routes.get(path)

    def make_url(self, asset, expired):
        if expired:
            expiry = int(time.time()) - 3600
        else:
            expiry = int(time.time()) + 9 * 24 * 3600
        return "http://%s/cdn/%s?oe=%x&sig=ava07fixturesig" % (CDN_HOSTNAME, asset, expiry)

    def configure_contact(
        self,
        instance,
        jid,
        find_asset=None,
        live_asset=None,
        find_expired=False,
        live_expired=False,
        find_delay_ms=0,
        live_delay_ms=0,
        find_status=None,
        live_status=None,
    ):
        with self.lock:
            self.contacts[(instance, jid)] = {
                "find_asset": find_asset,
                "live_asset": live_asset,
                "find_expired": find_expired,
                "live_expired": live_expired,
                "find_delay_ms": find_delay_ms,
                "live_delay_ms": live_delay_ms,
                "find_status": find_status,
                "live_status": live_status,
            }

    def contact_public(self, instance, jid):
        entry = dict(self.contacts.get((instance, jid), {}))
        return entry

    def record_find_contact(self, instance, body):
        with self.lock:
            self.evolution_routes["findContacts"] += 1
            where = body.get("where") if isinstance(body.get("where"), dict) else {}
            self.find_contacts_bodies.append(
                {
                    "instance": instance,
                    "jid": where.get("remoteJid"),
                    "has_where": bool(where.get("remoteJid")),
                }
            )
            if not where.get("remoteJid"):
                self.find_contacts_without_where += 1

    def record_profile_picture(self, instance, body):
        with self.lock:
            self.evolution_routes["fetchProfilePictureUrl"] += 1
            self.profile_picture_bodies.append(
                {"instance": instance, "jid": body.get("number")}
            )

    def counter_snapshot(self):
        with self.lock:
            cdn_paths = dict(self.cdn_calls)
            return {
                "evolution": dict(self.evolution_routes),
                "evolution_avatar_calls": self.evolution_routes["findContacts"]
                + self.evolution_routes["fetchProfilePictureUrl"],
                "find_contacts_without_where": self.find_contacts_without_where,
                "find_contacts_bodies": [
                    {"instance": item["instance"], "has_where": item["has_where"]}
                    for item in self.find_contacts_bodies[-80:]
                ],
                "profile_picture_bodies": [
                    {"instance": item["instance"]} for item in self.profile_picture_bodies[-80:]
                ],
                "cdn": {
                    "total": self.cdn_total,
                    "by_path": cdn_paths,
                },
                "llm_requests": self.llm_requests,
            }

    def handle_info(self, handle):
        entry = self.handles.get(handle)
        if entry is None:
            raise RuntimeError("unknown fixture handle: %s" % handle)
        return entry

    def db_connect(self):
        path = self.workdir / "data" / "harness.db"
        connection = sqlite3.connect(str(path), timeout=10)
        connection.row_factory = sqlite3.Row
        return connection

    def db_avatar(self, org, integration, kind, identity):
        if not org or not integration:
            return None
        with self.db_connect() as connection:
            row = connection.execute(
                "SELECT state, sha256, mime, size_bytes, width, height, version, source, "
                "fetched_at, valid_until, refresh_after, next_attempt_at, failures, last_error, "
                "lease_until, requested_at, updated_at FROM contact_avatars "
                "WHERE org_id = ? AND integration_id = ? AND kind = ? AND identity_key = ?",
                (org, integration, kind, identity),
            ).fetchone()
            return dict(row) if row is not None else None

    def delete_avatar(self, org, integration, kind, identity):
        with self.db_connect() as connection:
            cursor = connection.execute(
                "DELETE FROM contact_avatars WHERE org_id = ? AND integration_id = ? "
                "AND kind = ? AND identity_key = ?",
                (org, integration, kind, identity),
            )
            connection.commit()
            return cursor.rowcount

    def age_avatar(self, org, integration, kind, identity, mode):
        now = now_ms()
        day = 24 * 60 * 60 * 1000
        if mode == "soft":
            fetched_at = now - 14 * day - 60_000
            refresh_after = fetched_at + 14 * day
            valid_until = fetched_at + 20 * day
        elif mode == "hard":
            fetched_at = now - 20 * day - 3_600_000
            refresh_after = fetched_at + 14 * day
            valid_until = fetched_at + 20 * day
        else:
            raise RuntimeError("unknown age mode: %s" % mode)
        with self.db_connect() as connection:
            connection.execute(
                "UPDATE contact_avatars SET fetched_at = ?, refresh_after = ?, valid_until = ?, "
                "lease_until = NULL, next_attempt_at = NULL, updated_at = ? "
                "WHERE org_id = ? AND integration_id = ? AND kind = ? AND identity_key = ?",
                (fetched_at, refresh_after, valid_until, now, org, integration, kind, identity),
            )
            connection.commit()
        return self.db_avatar(org, integration, kind, identity)

    def db_files(self, org):
        folder = self.workdir / "data" / "avatars" / org
        if not folder.is_dir():
            return []
        result = []
        for path in sorted(folder.iterdir()):
            if path.is_file():
                try:
                    mode = oct(stat.S_IMODE(path.stat().st_mode))
                except OSError:
                    mode = "unknown"
                result.append({"name": path.name, "mode": mode})
        return result

    def db_last_event(self, org, kind, conversation=None):
        with self.db_connect() as connection:
            if conversation:
                row = connection.execute(
                    "SELECT seq, kind, conversation_id, payload, created_at FROM org_events "
                    "WHERE org_id = ? AND kind = ? AND conversation_id = ? "
                    "ORDER BY seq DESC LIMIT 1",
                    (org, kind, conversation),
                ).fetchone()
            else:
                row = connection.execute(
                    "SELECT seq, kind, conversation_id, payload, created_at FROM org_events "
                    "WHERE org_id = ? AND kind = ? ORDER BY seq DESC LIMIT 1",
                    (org, kind),
                ).fetchone()
            if row is None:
                return None
            item = dict(row)
            try:
                item["payload"] = json.loads(item["payload"])
            except ValueError:
                pass
            return item

    def db_summary(self, org):
        with self.db_connect() as connection:
            rows = connection.execute(
                "SELECT kind, state, COUNT(*) AS count, SUM(CASE WHEN sha256 IS NOT NULL THEN 1 ELSE 0 END) AS images "
                "FROM contact_avatars WHERE org_id = ? GROUP BY kind, state ORDER BY kind, state",
                (org,),
            ).fetchall()
            events = connection.execute(
                "SELECT COUNT(*) AS count FROM org_events WHERE org_id = ? AND kind = 'conversation.avatar'",
                (org,),
            ).fetchone()["count"]
            return {
                "rows": [dict(row) for row in rows],
                "avatar_events": events,
                "files": self.db_files(org),
            }

    def db_phone(self, org, integration):
        with self.db_connect() as connection:
            row = connection.execute(
                "SELECT config_json FROM integrations WHERE org_id = ? AND id = ?",
                (org, integration),
            ).fetchone()
            if row is None:
                return None
            try:
                config = json.loads(row["config_json"] or "{}")
            except ValueError:
                return None
            return config.get("phone")

    def db_conversation(self, org, integration, peer):
        with self.db_connect() as connection:
            row = connection.execute(
                "SELECT id FROM conversations WHERE org_id = ? AND integration_id = ? "
                "AND channel = 'whatsapp' AND external_peer = ? ORDER BY created_at DESC LIMIT 1",
                (org, integration, peer),
            ).fetchone()
            return row["id"] if row is not None else None

    def wait_avatar(self, org, integration, kind, identity, predicate, timeout=20, label="avatar"):
        deadline = time.time() + timeout
        last = None
        while time.time() < deadline:
            last = self.db_avatar(org, integration, kind, identity)
            if last is not None and predicate(last):
                return last
            time.sleep(0.05)
        raise RuntimeError("%s did not settle: %s" % (label, json.dumps(last)))

    def wait_phone(self, org, integration, phone, timeout=20):
        deadline = time.time() + timeout
        while time.time() < deadline:
            if self.db_phone(org, integration) == phone:
                return True
            time.sleep(0.1)
        raise RuntimeError("integration phone not synced for %s" % integration)

    def prepare_identity(self):
        node_tool = self.workdir / "jwt-tool.mjs"
        node_tool.write_text(JWT_TOOL_SOURCE, encoding="utf-8")
        jwks_path = self.workdir / "jwks.json"
        key_path = self.workdir / "signing-key.pem"
        proc = subprocess.run(
            ["node", str(node_tool), "gen", str(jwks_path), str(key_path)],
            capture_output=True,
            text=True,
            timeout=60,
            check=False,
            env=self.base_env(),
        )
        if proc.returncode != 0:
            raise RuntimeError("signing key generation failed: %s" % proc.stderr[:300])
        proc = subprocess.run(
            [str(self.binary), "token", "global", "--label", "ava07-fixture", "--json"],
            capture_output=True,
            text=True,
            timeout=60,
            check=False,
            cwd=str(self.workdir),
            env=self.child_env(),
        )
        if proc.returncode != 0:
            raise RuntimeError("global token generation failed: %s" % proc.stderr[:300])
        issued = json.loads(proc.stdout)
        self.global_token = next(value for key, value in issued.items() if key.endswith("do_token"))
        self.global_hash = issued["hash"]
        self.jwks_path = jwks_path
        self.key_path = key_path
        self.jwt_tool = node_tool

    def mint_token(self, subject, tenant, roles, name):
        now = int(time.time())
        claims = {
            "iss": ISSUER,
            "aud": [AUDIENCE],
            "sub": subject,
            "org_id": tenant,
            "roles": roles,
            "scope": [],
            "name": name,
            "sid": "sid-ava07-" + subject,
            "jti": "jti-ava07-" + subject + "-" + str(now),
            "iat": now,
            "nbf": now - 30,
            "exp": now + 7200,
        }
        proc = subprocess.run(
            ["node", str(self.jwt_tool), "sign", str(self.key_path), json.dumps(claims)],
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
            env=self.base_env(),
        )
        if proc.returncode != 0 or not proc.stdout.strip():
            raise RuntimeError("jwt mint failed for %s: %s" % (subject, proc.stderr[:300]))
        return proc.stdout.strip()

    def make_tokens(self):
        actors = {
            "operator1": ("op1", TENANT_A, ["operator"], "Operator One"),
            "operator2": ("op2", TENANT_A, ["operator"], "Operator Two"),
            "viewer": ("viewer1", TENANT_A, ["viewer"], "Viewer One"),
            "foreign_operator": ("foreign-op", TENANT_A, ["operator"], "Foreign Operator"),
            "assignee_operator": ("assignee-op", TENANT_A, ["operator"], "Assignee Operator"),
            "orgb_operator": ("op-b", TENANT_B, ["operator"], "Org B Operator"),
            "manager": ("manager1", TENANT_A, ["manager"], "Manager One"),
        }
        for handle, (subject, tenant, roles, name) in actors.items():
            token = self.mint_token(subject, tenant, roles, name)
            self.tokens[handle] = {
                "jwt": token,
                "subject": subject,
                "actor_id": "user:" + subject,
                "name": name,
            }

    def write_config(self, with_evolution):
        data_dir = self.workdir / "data"
        lines = [
            "[server]",
            'address = "127.0.0.1"',
            "port = %d" % HARNESS_PORT,
            "",
            "[data]",
            "directory = " + toml_str(str(data_dir)),
            "",
            "[log]",
            'level = "info"',
            'format = "readable"',
            "",
            "[llm]",
            'provider = "openai_compativel"',
            "url_base = " + toml_str("http://127.0.0.1:%d/v1" % LLM_PORT),
            'key_env = "AVA07_LLM_KEY"',
            "model_turn_refusal = false",
            'model = "ava07-fake-model"',
            "timeout_seconds = 30",
            "retries = 0",
            "simultaneous = 4",
            "temperature = 0.0",
            "max_output_tokens = 512",
            "",
            "[jev]",
            "active = false",
            "",
            "[turn]",
            "dispatch_interval_ms = 200",
            "",
            "[flows]",
            "active = false",
            "",
            "[auth]",
            'mode = "token+external"',
            "pop_auth = false",
            "",
            "[auth.external]",
            "issuer = " + toml_str(ISSUER),
            "audience = " + toml_str(AUDIENCE),
            "jwks_file = " + toml_str(str(self.jwks_path)),
            'org_claim = "org_id"',
            'roles_claim = "roles"',
            'scope_claim = "scope"',
            'name_claim = "name"',
            "clock_skew_seconds = 60",
            "",
            "[auth.external.levels]",
            'viewer = "read"',
            'operator = "write"',
            'manager = "write"',
            'admin = "admin"',
            "",
            "[ui]",
            'default_locale = "en-US"',
            "",
            "[avatars]",
            'download_hosts = ["127.0.0.1", "%s"]' % CDN_HOSTNAME,
            "require_https = false",
            "per_integration_per_minute = 200",
            "per_integration_per_day = 2000",
            "",
            "[admin]",
            "global_tokens = [",
            '  { label = "ava07-fixture", hash = ' + toml_str(self.global_hash) + " },",
            "]",
        ]
        if with_evolution:
            lines.extend(
                [
                    "",
                    "[evolution]",
                    "url_base = " + toml_str(self.evo_url),
                    "",
                    "[[evolution.instances]]",
                    "org_id = " + toml_str(self.org_a),
                    "instance = " + toml_str(INSTANCE_A),
                    "integration_id = " + toml_str(self.ids["integration_a"]),
                    'secret_env = "AVA07_WEBHOOK_SECRET_A"',
                    "",
                    "[[evolution.instances]]",
                    "org_id = " + toml_str(self.org_a),
                    "instance = " + toml_str(INSTANCE_A2),
                    "integration_id = " + toml_str(self.ids["integration_a2"]),
                    'secret_env = "AVA07_WEBHOOK_SECRET_A2"',
                    "",
                    "[[evolution.instances]]",
                    "org_id = " + toml_str(self.org_b),
                    "instance = " + toml_str(INSTANCE_B),
                    "integration_id = " + toml_str(self.ids["integration_b"]),
                    'secret_env = "AVA07_WEBHOOK_SECRET_B"',
                ]
            )
        path = self.workdir / "poph.toml"
        path.write_text("\n".join(lines) + "\n", encoding="utf-8")
        os.chmod(path, 0o600)
        self.config_path = path

    def setup_structure(self):
        glob = self.global_token
        org_a = self.require(
            "POST",
            "/admin/v1/orgs",
            glob,
            {"name": "AVA-07 Org A", "slug": "ava07-org-a", "external_tenant_id": TENANT_A},
            201,
            "create org A",
        )["id"]
        org_b = self.require(
            "POST",
            "/admin/v1/orgs",
            glob,
            {"name": "AVA-07 Org B", "slug": "ava07-org-b", "external_tenant_id": TENANT_B},
            201,
            "create org B",
        )["id"]
        self.org_a = org_a
        self.org_b = org_b
        support = self.require(
            "POST", "/admin/v1/orgs/%s/departments" % org_a, glob, {"name": "Support"}, 201, "support dept"
        )["id"]
        sales = self.require(
            "POST", "/admin/v1/orgs/%s/departments" % org_a, glob, {"name": "Sales"}, 201, "sales dept"
        )["id"]
        support_b = self.require(
            "POST", "/admin/v1/orgs/%s/departments" % org_b, glob, {"name": "Support"}, 201, "org B dept"
        )["id"]
        agent_a = self.require(
            "POST",
            "/admin/v1/orgs/%s/agents" % org_a,
            glob,
            {"name": "AVA-07 Agent A", "slug": "ava07-agent-a", "department": support},
            201,
            "agent A",
        )["id"]
        agent_a2 = self.require(
            "POST",
            "/admin/v1/orgs/%s/agents" % org_a,
            glob,
            {"name": "AVA-07 Agent A2", "slug": "ava07-agent-a2", "department": support},
            201,
            "agent A2",
        )["id"]
        agent_b = self.require(
            "POST",
            "/admin/v1/orgs/%s/agents" % org_b,
            glob,
            {"name": "AVA-07 Agent B", "slug": "ava07-agent-b", "department": support_b},
            201,
            "agent B",
        )["id"]
        integration_a = self.create_integration(org_a, agent_a, "integration A")
        integration_a2 = self.create_integration(org_a, agent_a2, "integration A2")
        integration_b = self.create_integration(org_b, agent_b, "integration B")
        self.require(
            "PUT",
            "/admin/v1/orgs/%s/departments/%s/members" % (org_a, support),
            glob,
            {"actor_ids": ["user:op1", "user:op2"]},
            200,
            "support members",
        )
        self.require(
            "PUT",
            "/admin/v1/orgs/%s/departments/%s/members" % (org_a, sales),
            glob,
            {"actor_ids": ["user:foreign-op", "user:assignee-op"]},
            200,
            "sales members",
        )
        self.require(
            "PUT",
            "/admin/v1/orgs/%s/departments/%s/members" % (org_b, support_b),
            glob,
            {"actor_ids": ["user:op-b"]},
            200,
            "org B members",
        )
        self.ids.update(
            {
                "support": support,
                "sales": sales,
                "support_b": support_b,
                "agent_a": agent_a,
                "agent_a2": agent_a2,
                "agent_b": agent_b,
                "integration_a": integration_a,
                "integration_a2": integration_a2,
                "integration_b": integration_b,
            }
        )

    def create_integration(self, org, agent, label):
        created = self.require(
            "POST",
            "/admin/v1/orgs/%s/agents/%s/integrations" % (org, agent),
            self.global_token,
            {"kind": "whatsapp"},
            201,
            label,
        )
        self.require(
            "PATCH",
            "/admin/v1/orgs/%s/agents/%s/integrations/%s" % (org, agent, created["id"]),
            self.global_token,
            {"connection_state": "connected"},
            200,
            label + " connected",
            headers={"If-Match": str(created["version"])},
        )
        return created["id"]

    def enable_matrix(self):
        org = self.org_a
        status, payload, _ = self.api("GET", "/admin/v1/orgs/%s/matrix" % org, self.global_token)
        if status == 200:
            updated_at = payload.get("updated_at", 0)
        else:
            updated_at = 0
        self.require(
            "PUT",
            "/admin/v1/orgs/%s/matrix" % org,
            self.global_token,
            {"enabled": True},
            200,
            "enable matrix",
            headers={"If-Match": str(updated_at)},
        )

    def create_internal(self):
        op1 = self.tokens["operator1"]["jwt"]
        payload = self.require(
            "POST",
            "/admin/v1/orgs/%s/internal-conversations" % self.org_a,
            op1,
            {"title": "Fixture Internal", "participant_ids": ["user:op1", "user:op2"]},
            201,
            "create internal conversation",
        )
        self.ids["internal_conversation"] = payload["id"]

    def create_site(self):
        payload = self.require(
            "POST",
            "/admin/v1/orgs/%s/agents/%s/site-conversations" % (self.org_a, self.ids["agent_a"]),
            self.global_token,
            {"external_ref": "ava07-fixture-site"},
            201,
            "create site conversation",
        )
        self.ids["site_conversation"] = payload["conversation_id"]

    def text_event(
        self,
        instance,
        jid,
        external_id,
        text,
        push_name=None,
        participant=None,
        participant_alt=None,
        remote_jid_alt=None,
        from_me=False,
    ):
        key = {"id": external_id, "remoteJid": jid, "fromMe": from_me}
        if remote_jid_alt:
            key["remoteJidAlt"] = remote_jid_alt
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
        return {"event": "messages.upsert", "instance": instance, "data": data}

    def post_webhook(self, org, instance, body, secret):
        started = time.time()
        status, payload, _ = self.webhook(org, instance, body, secret)
        elapsed_ms = (time.time() - started) * 1000.0
        if status != 200:
            raise RuntimeError(
                "webhook %s/%s answered %s: %s"
                % (org, instance, status, json.dumps(payload)[:300])
            )
        return payload, elapsed_ms

    def seed_contact(self, handle, instance=INSTANCE_A, secret=WEBHOOK_SECRET_A, org=None, fixture=None):
        org = org or self.org_a
        fixture = fixture or FIXTURES[handle]
        if "handle" not in fixture:
            pass
        body = self.text_event(
            instance,
            fixture.get("event_jid", fixture["jid"]),
            "MSG-" + handle.upper(),
            fixture["text"],
            push_name=fixture["name"],
            participant=fixture.get("participant"),
            remote_jid_alt=fixture.get("remote_jid_alt"),
        )
        payload, elapsed_ms = self.post_webhook(org, instance, body, secret)
        integration = self.ids["integration_a"]
        if instance == INSTANCE_A2:
            integration = self.ids["integration_a2"]
        elif instance == INSTANCE_B:
            integration = self.ids["integration_b"]
        conv = self.db_conversation(org, integration, fixture["peer"])
        if conv:
            self.fixture_ids[handle] = conv
        return payload, elapsed_ms

    def avatar_route(self, org, conversation, token, kind="contact", headers=None):
        path = "/admin/v1/orgs/%s/conversations/%s/avatar?kind=%s" % (org, conversation, kind)
        status, raw, response_headers = http_raw("GET", self.base_url + path, token, headers=headers)
        return status, raw, response_headers

    def metrics(self):
        request = urllib.request.Request(self.base_url + "/metrics")
        try:
            with urllib.request.urlopen(request, timeout=10) as response:
                if response.status != 200:
                    raise RuntimeError("metrics answered %s" % response.status)
                raw = response.read().decode("utf-8", "replace")
        except urllib.error.HTTPError as error:
            raise RuntimeError("metrics answered %s" % error.code)
        values = {}
        for line in raw.splitlines():
            line = line.strip()
            if not line or line.startswith("#"):
                continue
            parts = line.split()
            if len(parts) < 2:
                continue
            name = parts[0].split("{")[0]
            try:
                values[name] = values.get(name, 0.0) + float(parts[-1])
            except ValueError:
                continue
        return values

    def metric_subset(self):
        values = self.metrics()
        keys = [
            "poph_calls_evolution_find_contact_picture_total",
            "poph_calls_evolution_profile_picture_url_total",
            "poph_calls_evolution_total",
            "poph_avatars_cdn_downloads_total",
            "poph_avatars_refresh_ready_total",
            "poph_avatars_refresh_same_total",
            "poph_avatars_refresh_absent_total",
            "poph_avatars_refresh_failed_total",
            "poph_avatars_refresh_skipped_total",
            "poph_avatars_queue_drops_total",
            "poph_avatars_route_200_total",
            "poph_avatars_route_304_total",
            "poph_avatars_route_404_total",
            "poph_avatars_stored_bytes",
        ]
        return {key: int(values.get(key, 0)) for key in keys}

    def delta_metrics(self, before, after):
        return {key: after.get(key, 0) - before.get(key, 0) for key in after}

    def start_fake_services(self):
        self.evo_server = start_fake(FakeEvolutionHandler, EVOLUTION_PORT)
        self.evo_server.runner = self
        self.cdn_server = start_fake(FakeCdnHandler, CDN_PORT)
        self.cdn_server.runner = self
        self.llm_server = start_fake(FakeLlmHandler, LLM_PORT)
        self.llm_server.runner = self
        self.forwarder = start_forwarder(CDN_PORT)
        self.base_url = "http://127.0.0.1:%d" % HARNESS_PORT
        self.evo_url = "http://127.0.0.1:%d" % EVOLUTION_PORT
        self.cdn_url = "http://127.0.0.1:%d" % CDN_PORT
        self.llm_url = "http://127.0.0.1:%d" % LLM_PORT

    def start_harness(self):
        self.harness = Harness(
            self.binary, self.config_path, self.workdir, self.base_url, self.child_env()
        )
        with self.lock:
            self.harness.start()

    def restart_harness(self):
        if self.harness is None:
            raise RuntimeError("harness not started")
        self.harness.restart()

    def stop_everything(self):
        try:
            if self.harness is not None:
                self.harness.stop()
        except Exception:
            pass
        for server in (self.evo_server, self.cdn_server, self.llm_server):
            try:
                if server is not None:
                    server.shutdown()
                    server.server_close()
            except Exception:
                pass
        try:
            if self.forwarder is not None:
                self.forwarder.shutdown()
                self.forwarder.server_close()
        except Exception:
            pass
        if self.browser_proc is not None and self.browser_proc.poll() is None:
            try:
                self.browser_proc.kill()
                self.browser_proc.wait(timeout=5)
            except Exception:
                pass

    def run_phase1(self):
        self.write_config(False)
        self.start_harness()
        self.setup_structure()
        self.harness.stop()
        self.write_config(True)
        self.harness.start()
        self.wait_phone(self.org_a, self.ids["integration_a"], PHONE_A)
        self.wait_phone(self.org_a, self.ids["integration_a2"], PHONE_A2)
        self.wait_phone(self.org_b, self.ids["integration_b"], PHONE_B)
        self.enable_matrix()
        self.create_internal()

    def build_handles(self):
        handles = {
            "main": ("contact", FIXTURES["main"]["peer"]),
            "no_pic": ("contact", FIXTURES["no_pic"]["peer"]),
            "lid": ("contact", FIXTURES["lid"]["peer"]),
            "alias": ("contact", FIXTURES["alias"]["peer"]),
            "group": ("contact", FIXTURES["group"]["peer"]),
            "device": ("contact", FIXTURES["device"]["peer"]),
            "account": ("account", PHONE_A),
            "integration_two": ("contact", FIXTURES["main"]["peer"]),
            "evolution_down": ("contact", FIXTURES["evolution_down"]["peer"]),
            "html": ("contact", FIXTURES["html"]["peer"]),
            "svg": ("contact", FIXTURES["svg"]["peer"]),
            "oversize": ("contact", FIXTURES["oversize"]["peer"]),
            "redirect": ("contact", FIXTURES["redirect"]["peer"]),
            "cdn403": ("contact", FIXTURES["cdn403"]["peer"]),
            "cdn404": ("contact", FIXTURES["cdn404"]["peer"]),
            "cdn410": ("contact", FIXTURES["cdn410"]["peer"]),
            "delay": ("contact", FIXTURES["delay"]["peer"]),
            "swap": ("contact", FIXTURES["swap"]["peer"]),
            "expiry": ("contact", FIXTURES["expiry"]["peer"]),
            "stale": ("contact", FIXTURES["stale"]["peer"]),
            "new_live": ("contact", FIXTURES["new_live"]["peer"]),
            "missing_row": ("contact", FIXTURES["missing_row"]["peer"]),
            "assignee": ("contact", FIXTURES["assignee"]["peer"]),
            "sse": ("contact", FIXTURES["sse"]["peer"]),
            "orgb": ("contact", FIXTURES["orgb"]["peer"]),
        }
        for handle, (kind, identity) in handles.items():
            integration = self.ids["integration_a"]
            instance = INSTANCE_A
            jid = identity if "@" in identity else identity + "@s.whatsapp.net"
            org = self.org_a
            if handle == "integration_two":
                integration = self.ids["integration_a2"]
                instance = INSTANCE_A2
            elif handle == "orgb":
                integration = self.ids["integration_b"]
                instance = INSTANCE_B
                org = self.org_b
            self.handles[handle] = {
                "org": org,
                "integration": integration,
                "kind": kind,
                "identity": identity,
                "instance": instance,
                "jid": jid,
            }

    def seed_base(self):
        a = self.ids["integration_a"]
        for handle in ("main", "no_pic", "lid", "alias", "group", "device", "evolution_down", "swap", "expiry", "stale", "missing_row", "sse", "assignee", "orgb"):
            fixture = FIXTURES[handle]
            if handle == "lid":
                self.configure_contact(INSTANCE_A, fixture["jid"], find_asset="lid", live_asset="lid")
            elif handle == "alias":
                self.configure_contact(INSTANCE_A, fixture["jid"], find_asset=None, live_asset=None)
                self.configure_contact(
                    INSTANCE_A,
                    fixture["alias_jid"],
                    find_asset="alias",
                    live_asset="alias",
                )
            elif handle == "no_pic":
                self.configure_contact(INSTANCE_A, fixture["jid"], find_asset=None, live_asset=None)
            elif handle == "missing_row":
                self.configure_contact(INSTANCE_A, fixture["jid"], find_asset=None, live_asset=None)
            elif handle == "group":
                self.configure_contact(INSTANCE_A, fixture["jid"], find_asset="group", live_asset="group")
            elif handle == "device":
                self.configure_contact(
                    INSTANCE_A, fixture["jid"], find_asset="device-contact", live_asset="device-contact"
                )
                self.configure_contact(
                    INSTANCE_A,
                    PHONE_A + "@s.whatsapp.net",
                    find_asset="account",
                    live_asset="account",
                )
            elif handle == "orgb":
                self.configure_contact(INSTANCE_B, fixture["jid"], find_asset=None, live_asset=None)
                self.seed_contact(handle, instance=INSTANCE_B, secret=WEBHOOK_SECRET_B, org=self.org_b)
                self.wait_avatar(
                    self.org_b,
                    self.ids["integration_b"],
                    "contact",
                    fixture["peer"],
                    lambda row: row["state"] == "absent",
                    label="org B avatar",
                )
                continue
            else:
                asset = fixture["asset"]
                self.configure_contact(INSTANCE_A, fixture["jid"], find_asset=asset, live_asset=asset)
            if handle == "alias":
                fixture = dict(fixture)
                fixture["event_jid"] = fixture["alias_jid"]
                fixture["remote_jid_alt"] = fixture["jid"]
                self.seed_contact(handle, fixture=fixture)
            else:
                self.seed_contact(handle)
            if handle in ("main", "lid", "alias", "group", "device", "evolution_down", "swap", "expiry", "stale", "sse", "assignee"):
                self.wait_avatar(
                    self.org_a,
                    a,
                    "contact",
                    fixture["peer"],
                    lambda row: row["state"] == "ready",
                    label=handle + " avatar",
                )
            elif handle == "no_pic":
                self.wait_avatar(
                    self.org_a,
                    a,
                    "contact",
                    fixture["peer"],
                    lambda row: row["state"] == "absent",
                    label="no picture avatar",
                )
            elif handle == "missing_row":
                self.wait_avatar(
                    self.org_a,
                    a,
                    "contact",
                    fixture["peer"],
                    lambda row: row["state"] == "absent",
                    label="missing row avatar",
                )
        self.configure_contact(
            INSTANCE_A,
            FIXTURES["device"]["jid"],
            find_asset="device-contact",
            live_asset="device-contact",
        )
        device_body = self.text_event(
            INSTANCE_A,
            FIXTURES["device"]["jid"],
            "MSG-DEVICE-TYPED",
            FIXTURES["device"]["device_text"],
            from_me=True,
        )
        payload, _ = self.post_webhook(self.org_a, INSTANCE_A, device_body, WEBHOOK_SECRET_A)
        self.ids["device_message_id"] = payload.get("message_id")
        self.wait_avatar(
            self.org_a,
            a,
            "account",
            PHONE_A,
            lambda row: row["state"] == "ready",
            label="account avatar",
        )
        self.configure_contact(
            INSTANCE_A2,
            FIXTURES["main"]["jid"],
            find_asset="integration-two",
            live_asset="integration-two",
        )
        self.seed_contact("integration_two", instance=INSTANCE_A2, secret=WEBHOOK_SECRET_A2)
        self.wait_avatar(
            self.org_a,
            self.ids["integration_a2"],
            "contact",
            FIXTURES["main"]["peer"],
            lambda row: row["state"] == "ready",
            label="integration two avatar",
        )
        self.scenario(
            "seed",
            "Fictitious seeding through the real webhook route",
            True,
            "orgs, agents, integrations, departments, memberships, matrix link, site/internal conversations and %d fixture conversations seeded"
            % len(self.fixture_ids),
        )

    def scenario_lid_alias(self):
        with self.lock:
            bodies = list(self.find_contacts_bodies)
        lid_seen = any(
            item["jid"] == FIXTURES["lid"]["jid"] and item["has_where"] for item in bodies
        )
        alias_first = any(
            item["jid"] == FIXTURES["alias"]["jid"] and item["has_where"] for item in bodies
        )
        alias_second = any(
            item["jid"] == FIXTURES["alias"]["alias_jid"] and item["has_where"] for item in bodies
        )
        no_where = self.find_contacts_without_where
        lid_row = self.db_avatar(
            self.org_a, self.ids["integration_a"], "contact", FIXTURES["lid"]["peer"]
        )
        alias_row = self.db_avatar(
            self.org_a, self.ids["integration_a"], "contact", FIXTURES["alias"]["peer"]
        )
        lid_sha = sha256_hex(self.assets["lid"])
        alias_sha = sha256_hex(self.assets["alias"])
        passed = (
            lid_seen
            and alias_first
            and alias_second
            and no_where == 0
            and lid_row is not None
            and lid_row["sha256"] == lid_sha
            and alias_row is not None
            and alias_row["sha256"] == alias_sha
        )
        self.scenario(
            "lookup-lid-alias",
            "LID-only and phone-with-alias contacts resolve through findContacts with where.remoteJid",
            passed,
            "lid_find=%s alias_phone_find=%s alias_lid_find=%s missing_where=%s lid_sha=%s alias_sha=%s"
            % (
                lid_seen,
                alias_first,
                alias_second,
                no_where,
                (lid_row or {}).get("sha256", "")[:12],
                (alias_row or {}).get("sha256", "")[:12],
            ),
        )

    def scenario_cdn_failures(self):
        a = self.ids["integration_a"]
        expectations = [
            ("html", "failed_cdn_type"),
            ("svg", "failed_cdn_type"),
            ("oversize", "failed_cdn_size"),
            ("redirect", "failed_cdn_status"),
        ]
        for handle, expected_error in expectations:
            fixture = FIXTURES[handle]
            self.configure_contact(INSTANCE_A, fixture["jid"], find_asset=fixture["asset"], live_asset=None)
            before_cdn_total = self.cdn_total
            files_before = {item["name"] for item in self.db_files(self.org_a)}
            self.seed_contact(handle)
            row = self.wait_avatar(
                self.org_a,
                a,
                "contact",
                fixture["peer"],
                lambda value: value["state"] == "failed"
                and value["lease_until"] is None
                and value["last_error"] is not None,
                label=handle + " failed avatar",
            )
            files_after = {item["name"] for item in self.db_files(self.org_a)}
            cdns = dict(self.cdn_calls)
            redirect_target = cdns.get("/cdn/redirect-target", 0) if handle == "redirect" else 0
            passed = (
                row["state"] == "failed"
                and row["last_error"] == expected_error
                and row["sha256"] is None
                and row["version"] is None
                and files_before == files_after
                and redirect_target == 0
                and self.cdn_total > before_cdn_total
            )
            self.scenario(
                "cdn-" + handle,
                "CDN %s is refused and no image or file is stored for the key" % handle,
                passed,
                "state=%s last_error=%s sha=%s version=%s files_added=%d redirect_target_calls=%d"
                % (
                    row["state"],
                    row["last_error"],
                    row["sha256"],
                    row["version"],
                    len(files_after - files_before),
                    redirect_target,
                ),
            )
        fixture = FIXTURES["cdn403"]
        self.configure_contact(
            INSTANCE_A,
            fixture["jid"],
            find_asset="status-403",
            live_asset="cdn403-live",
        )
        before = self.counter_snapshot()["evolution"]
        self.seed_contact("cdn403")
        row = self.wait_avatar(
            self.org_a,
            a,
            "contact",
            fixture["peer"],
            lambda value: value["state"] == "ready",
            label="cdn 403 fallback avatar",
        )
        after = self.counter_snapshot()["evolution"]
        live_delta = after["fetchProfilePictureUrl"] - before["fetchProfilePictureUrl"]
        expected_sha = sha256_hex(self.assets["cdn403-live"])
        self.scenario(
            "cdn-403-fallback",
            "CDN 403 on the stored URL triggers exactly one live lookup and the new image is stored",
            live_delta == 1 and row["sha256"] == expected_sha and row["source"] == "live",
            "live_calls_delta=%d source=%s sha=%s" % (live_delta, row["source"], (row["sha256"] or "")[:12]),
        )
        for handle, error_asset in (("cdn404", "status-404"), ("cdn410", "status-410")):
            fixture = FIXTURES[handle]
            self.configure_contact(
                INSTANCE_A,
                fixture["jid"],
                find_asset=error_asset,
                live_asset=error_asset + "-live",
            )
            before = self.counter_snapshot()["evolution"]
            files_before = {item["name"] for item in self.db_files(self.org_a)}
            self.seed_contact(handle)
            row = self.wait_avatar(
                self.org_a,
                a,
                "contact",
                fixture["peer"],
                lambda value: value["state"] == "failed"
                and value["lease_until"] is None
                and value["last_error"] is not None,
                label=handle + " expired avatar",
            )
            files_after = {item["name"] for item in self.db_files(self.org_a)}
            after = self.counter_snapshot()["evolution"]
            live_delta = after["fetchProfilePictureUrl"] - before["fetchProfilePictureUrl"]
            passed = (
                row["state"] == "failed"
                and row["last_error"] == "failed_cdn_expired"
                and row["sha256"] is None
                and files_before == files_after
                and live_delta == 1
            )
            self.scenario(
                "cdn-" + handle,
                "CDN %s is treated as expired and no image or file is stored for the key"
                % handle.replace("cdn", ""),
                passed,
                "state=%s last_error=%s live_calls_delta=%d files_added=%d"
                % (row["state"], row["last_error"], live_delta, len(files_after - files_before)),
            )
        fixture = FIXTURES["delay"]
        self.configure_contact(
            INSTANCE_A,
            fixture["jid"],
            find_asset="delay",
            live_asset="delay",
            find_delay_ms=0,
            live_delay_ms=0,
        )
        payload, latency = self.seed_contact("delay")
        row = self.wait_avatar(
            self.org_a,
            a,
            "contact",
            fixture["peer"],
            lambda value: value["state"] == "ready",
            label="delay avatar",
        )
        expected_sha = sha256_hex(self.assets["delay"])
        self.scenario(
            "cdn-delay",
            "A delayed CDN download does not block the webhook and still stores the image",
            latency < 800 and row["sha256"] == expected_sha,
            "webhook_latency_ms=%.1f stored=%s" % (latency, (row["sha256"] or "")[:12]),
        )

    def scenario_efficiency(self):
        fixture = FIXTURES["efficiency"]
        self.configure_contact(
            INSTANCE_A,
            fixture["jid"],
            find_asset="efficiency",
            live_asset="efficiency",
        )
        op1 = self.tokens["operator1"]["jwt"]
        self.configure_contact(
            INSTANCE_A2, PHONE_A2 + "@s.whatsapp.net", find_asset=None, live_asset=None
        )
        self.api("GET", "/admin/v1/orgs/%s/conversations?limit=100" % self.org_a, op1)
        self.wait_avatar(
            self.org_a,
            self.ids["integration_a2"],
            "account",
            PHONE_A2,
            lambda value: value["state"] == "absent",
            label="integration A2 account prewarm",
        )
        before_evo = self.counter_snapshot()["evolution"]
        before_cdn = self.cdn_total
        before_metrics = self.metric_subset()
        for index in range(200):
            body = self.text_event(
                INSTANCE_A,
                fixture["jid"],
                "MSG-EFF-%03d" % index,
                "Fixture efficiency message %03d" % index,
                push_name=fixture["name"],
            )
            payload, _ = self.post_webhook(self.org_a, INSTANCE_A, body, WEBHOOK_SECRET_A)
            if index == 0:
                self.fixture_ids["efficiency"] = self.db_conversation(
                    self.org_a, self.ids["integration_a"], fixture["peer"]
                )
        row = self.wait_avatar(
            self.org_a,
            self.ids["integration_a"],
            "contact",
            fixture["peer"],
            lambda value: value["state"] == "ready",
            timeout=30,
            label="efficiency avatar",
        )
        conv = self.fixture_ids["efficiency"]
        for _ in range(100):
            status, payload, _ = self.api("GET", "/admin/v1/orgs/%s/conversations?limit=100" % self.org_a, op1)
            if status != 200:
                raise RuntimeError("list load answered %s" % status)
        after_evo = self.counter_snapshot()["evolution"]
        after_cdn = self.cdn_total
        after_metrics = self.metric_subset()
        find_delta = after_evo["findContacts"] - before_evo["findContacts"]
        live_delta = after_evo["fetchProfilePictureUrl"] - before_evo["fetchProfilePictureUrl"]
        download_delta = after_cdn - before_cdn
        m = self.delta_metrics(before_metrics, after_metrics)
        evolution_total = find_delta + live_delta
        passed = (
            evolution_total <= 2
            and find_delta == 1
            and live_delta == 0
            and download_delta == 1
            and m.get("poph_calls_evolution_find_contact_picture_total") == 1
            and m.get("poph_calls_evolution_profile_picture_url_total") == 0
            and m.get("poph_avatars_cdn_downloads_total") == 1
            and row["sha256"] == sha256_hex(self.assets["efficiency"])
        )
        self.scenario(
            "efficiency",
            "200 messages plus 100 list loads for one contact: at most 2 Evolution calls and 1 download",
            passed,
            "findContacts_delta=%d fetchProfilePictureUrl_delta=%d evolution_total=%d cdn_downloads_delta=%d metrics={find:%s live:%s downloads:%s} conversation=%s"
            % (
                find_delta,
                live_delta,
                evolution_total,
                download_delta,
                m.get("poph_calls_evolution_find_contact_picture_total"),
                m.get("poph_calls_evolution_profile_picture_url_total"),
                m.get("poph_avatars_cdn_downloads_total"),
                conv,
            ),
        )

    def concurrent_list_loads(self, token, count=50):
        results = [None] * count
        barrier = threading.Barrier(count)

        def worker(index):
            try:
                barrier.wait(timeout=20)
            except threading.BrokenBarrierError:
                pass
            started = time.time()
            try:
                status, payload, _ = self.api(
                    "GET", "/admin/v1/orgs/%s/conversations?limit=100" % self.org_a, token
                )
                results[index] = {
                    "status": status,
                    "elapsed_ms": (time.time() - started) * 1000.0,
                    "items": len(payload.get("items") or []),
                }
            except Exception as error:
                results[index] = {"status": 0, "error": str(error)[:200]}

        threads = [threading.Thread(target=worker, args=(index,)) for index in range(count)]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join(timeout=60)
        return results

    def scenario_parallel(self):
        fixture = FIXTURES["parallel"]
        self.configure_contact(
            INSTANCE_A, fixture["jid"], find_asset=None, live_asset=None
        )
        self.seed_contact("parallel")
        self.wait_avatar(
            self.org_a,
            self.ids["integration_a"],
            "contact",
            fixture["peer"],
            lambda value: value["state"] == "absent",
            label="parallel initial absent",
        )
        self.harness.stop()
        self.delete_avatar(
            self.org_a, self.ids["integration_a"], "contact", fixture["peer"]
        )
        self.configure_contact(
            INSTANCE_A, fixture["jid"], find_asset="parallel", live_asset="parallel"
        )
        self.harness.start()
        before_evo = self.counter_snapshot()["evolution"]
        before_cdn = self.cdn_total
        before_metrics = self.metric_subset()
        results = self.concurrent_list_loads(self.tokens["operator1"]["jwt"], 50)
        row = self.wait_avatar(
            self.org_a,
            self.ids["integration_a"],
            "contact",
            fixture["peer"],
            lambda value: value["state"] == "ready",
            timeout=30,
            label="parallel avatar",
        )
        after_evo = self.counter_snapshot()["evolution"]
        after_cdn = self.cdn_total
        after_metrics = self.metric_subset()
        m = self.delta_metrics(before_metrics, after_metrics)
        ok_responses = sum(1 for item in results if item and item.get("status") == 200)
        find_delta = after_evo["findContacts"] - before_evo["findContacts"]
        live_delta = after_evo["fetchProfilePictureUrl"] - before_evo["fetchProfilePictureUrl"]
        download_delta = after_cdn - before_cdn
        passed = (
            ok_responses == 50
            and find_delta == 1
            and live_delta == 0
            and download_delta == 1
            and row["sha256"] == sha256_hex(self.assets["parallel"])
            and m.get("poph_calls_evolution_find_contact_picture_total") == 1
            and m.get("poph_avatars_cdn_downloads_total") == 1
        )
        self.scenario(
            "parallel-loads",
            "50 parallel list loads request exactly one refresh",
            passed,
            "responses_200=%d/50 findContacts_delta=%d live_delta=%d downloads_delta=%d metrics={find:%s downloads:%s}"
            % (
                ok_responses,
                find_delta,
                live_delta,
                download_delta,
                m.get("poph_calls_evolution_find_contact_picture_total"),
                m.get("poph_avatars_cdn_downloads_total"),
            ),
        )

    def scenario_restart(self):
        conv = self.fixture_ids["main"]
        before_evo = self.counter_snapshot()["evolution"]
        before_cdn = self.cdn_total
        self.harness.stop()
        self.harness.start()
        op1 = self.tokens["operator1"]["jwt"]
        status, payload, _ = self.api("GET", "/admin/v1/orgs/%s/conversations?limit=100" % self.org_a, op1)
        if status != 200:
            raise RuntimeError("list after restart answered %s" % status)
        item = next((entry for entry in payload.get("items") or [] if entry["id"] == conv), None)
        version = (item or {}).get("avatar_version")
        avatar_status, raw, _ = self.avatar_route(self.org_a, conv, op1)
        after_evo = self.counter_snapshot()["evolution"]
        after_cdn = self.cdn_total
        find_delta = after_evo["findContacts"] - before_evo["findContacts"]
        live_delta = after_evo["fetchProfilePictureUrl"] - before_evo["fetchProfilePictureUrl"]
        download_delta = after_cdn - before_cdn
        passed = (
            version == self.asset_versions["main"]
            and avatar_status == 200
            and sha256_hex(raw) == sha256_hex(self.assets["main"])
            and find_delta == 0
            and live_delta == 0
            and download_delta == 0
        )
        self.scenario(
            "restart-keeps-picture",
            "Harness restart keeps the stored picture and makes zero new Evolution or CDN calls",
            passed,
            "version=%s route=%s bytes_match=%s findContacts_delta=%d live_delta=%d downloads_delta=%d"
            % (
                version,
                avatar_status,
                avatar_status == 200 and sha256_hex(raw) == sha256_hex(self.assets["main"]),
                find_delta,
                live_delta,
                download_delta,
            ),
        )

    def scenario_evolution_down(self):
        a = self.ids["integration_a"]
        fixture = FIXTURES["evolution_down"]
        self.age_avatar(self.org_a, a, "contact", fixture["peer"], "soft")
        before_evo = self.counter_snapshot()["evolution"]
        before_metrics = self.metric_subset()
        with self.lock:
            self.evolution_down = True
        try:
            op1 = self.tokens["operator1"]["jwt"]
            conv = self.fixture_ids["evolution_down"]
            status, payload, _ = self.api(
                "GET", "/admin/v1/orgs/%s/conversations?limit=100" % self.org_a, op1
            )
            if status != 200:
                raise RuntimeError("list during evolution down answered %s" % status)
            row = self.wait_avatar(
                self.org_a,
                a,
                "contact",
                fixture["peer"],
                lambda value: value["state"] == "failed" and value["failures"] == 1,
                label="evolution down backoff",
            )
            item = next((entry for entry in payload.get("items") or [] if entry["id"] == conv), None)
            version_after = (item or {}).get("avatar_version")
            avatar_status, raw, _ = self.avatar_route(self.org_a, conv, op1)
            after_first_evo = self.counter_snapshot()["evolution"]
            after_first_metrics = self.metric_subset()
            for _ in range(3):
                self.api("GET", "/admin/v1/orgs/%s/conversations?limit=100" % self.org_a, op1)
                self.avatar_route(self.org_a, conv, op1)
            time.sleep(0.3)
            after_second_evo = self.counter_snapshot()["evolution"]
            backoff_ms = (row["next_attempt_at"] or 0) - (row["updated_at"] or 0)
            find_delta = after_first_evo["findContacts"] - before_evo["findContacts"]
            live_delta = after_first_evo["fetchProfilePictureUrl"] - before_evo["fetchProfilePictureUrl"]
            extra_find = after_second_evo["findContacts"] - after_first_evo["findContacts"]
            m = self.delta_metrics(before_metrics, after_first_metrics)
            log_text = ""
            try:
                log_text = self.harness.log_path.read_text("utf-8", "replace")
            except OSError:
                pass
            log_ok = "failed_evolution_response" in log_text
            passed = (
                row["state"] == "failed"
                and row["failures"] == 1
                and row["last_error"] == "failed_evolution_response"
                and 15 * 60 * 1000 - 5000 <= backoff_ms <= 15 * 60 * 1000 + 5000
                and version_after == self.asset_versions["evolution-down"]
                and avatar_status == 200
                and sha256_hex(raw) == sha256_hex(self.assets["evolution-down"])
                and find_delta == 1
                and live_delta == 0
                and extra_find == 0
                and m.get("poph_avatars_refresh_failed_total") == 1
                and log_ok
            )
            self.scenario(
                "evolution-down",
                "Evolution down keeps the old picture and schedules the 15 minute backoff",
                passed,
                "state=%s failures=%s last_error=%s backoff_ms=%d version_kept=%s route=%s find_delta=%d live_delta=%d extra_find_during_backoff=%d failed_metric_delta=%s log_outcome=%s"
                % (
                    row["state"],
                    row["failures"],
                    row["last_error"],
                    backoff_ms,
                    version_after == self.asset_versions["evolution-down"],
                    avatar_status,
                    find_delta,
                    live_delta,
                    extra_find,
                    m.get("poph_avatars_refresh_failed_total"),
                    log_ok,
                ),
            )
        finally:
            with self.lock:
                self.evolution_down = False

    def sse_collect(self, org, token, duration=10):
        url = "%s/admin/v1/orgs/%s/events" % (self.base_url, org)
        request = urllib.request.Request(
            url, headers={"Accept": "text/event-stream", "Authorization": "Bearer " + token}
        )
        frames = []
        stop = threading.Event()
        status_holder = {"status": 0}

        def reader():
            try:
                with urllib.request.urlopen(request, timeout=duration + 5) as response:
                    status_holder["status"] = response.status
                    buffer = b""
                    while not stop.is_set():
                        chunk = response.read1(4096) if hasattr(response, "read1") else response.readline()
                        if not chunk:
                            break
                        buffer += chunk
                        while b"\n\n" in buffer:
                            raw, buffer = buffer.split(b"\n\n", 1)
                            frames.append(raw.decode("utf-8", "replace"))
            except urllib.error.HTTPError as error:
                status_holder["status"] = error.code
            except Exception:
                pass

        thread = threading.Thread(target=reader, daemon=True)
        thread.start()
        return frames, stop, thread, status_holder

    def scenario_isolation(self):
        op1 = self.tokens["operator1"]["jwt"]
        op2 = self.tokens["operator2"]["jwt"]
        viewer = self.tokens["viewer"]["jwt"]
        foreign = self.tokens["foreign_operator"]["jwt"]
        assignee_op = self.tokens["assignee_operator"]["jwt"]
        orgb = self.tokens["orgb_operator"]["jwt"]
        manager = self.tokens["manager"]["jwt"]
        main_conv = self.fixture_ids["main"]
        assignee_conv = self.fixture_ids["assignee"]
        orgb_conv = self.fixture_ids["orgb"]
        integration_two_conv = self.fixture_ids["integration_two"]
        site_conv = self.ids["site_conversation"]
        internal_conv = self.ids["internal_conversation"]
        time.sleep(0.5)
        assign_status, assign_payload, _ = self.api(
            "POST",
            "/admin/v1/orgs/%s/conversations/%s/assign" % (self.org_a, assignee_conv),
            manager,
            {"actor_id": "user:assignee-op"},
        )
        assign_ok = assign_status == 200
        foreign_list_status, foreign_list, _ = self.api(
            "GET", "/admin/v1/orgs/%s/conversations?limit=100" % self.org_a, foreign
        )
        foreign_ids = [item["id"] for item in (foreign_list.get("items") or [])]
        foreign_route_status, foreign_route_raw, _ = self.avatar_route(self.org_a, main_conv, foreign)
        foreign_route_code = parse_body(foreign_route_raw).get("code")
        assignee_list_status, assignee_list, _ = self.api(
            "GET", "/admin/v1/orgs/%s/conversations?limit=100" % self.org_a, assignee_op
        )
        assignee_ids = [item["id"] for item in (assignee_list.get("items") or [])]
        assignee_target_status, _, _ = self.avatar_route(self.org_a, main_conv, assignee_op)
        assignee_own_status, assignee_own_raw, _ = self.avatar_route(
            self.org_a, assignee_conv, assignee_op
        )
        viewer_status, _, _ = self.avatar_route(self.org_a, main_conv, viewer)
        op1_status, _, _ = self.avatar_route(self.org_a, main_conv, op1)
        op2_status, _, _ = self.avatar_route(self.org_a, main_conv, op2)
        foreign_org_status, foreign_org_raw, _ = self.avatar_route(self.org_a, main_conv, orgb)
        orgb_list_status, orgb_list, _ = self.api(
            "GET", "/admin/v1/orgs/%s/conversations?limit=100" % self.org_b, orgb
        )
        orgb_items = orgb_list.get("items") or []
        orgb_item = next((item for item in orgb_items if item["id"] == orgb_conv), None)
        orgb_route_status, orgb_route_raw, _ = self.avatar_route(self.org_b, orgb_conv, orgb)
        orgb_route_code = parse_body(orgb_route_raw).get("code")
        site_detail_status, site_detail, _ = self.api(
            "GET", "/admin/v1/orgs/%s/conversations/%s" % (self.org_a, site_conv), op1
        )
        site_route_status, _, _ = self.avatar_route(self.org_a, site_conv, op1)
        internal_route_status, _, _ = self.avatar_route(self.org_a, internal_conv, op1)
        main_bytes = self.avatar_route(self.org_a, main_conv, op1)[1]
        int2_bytes = self.avatar_route(self.org_a, integration_two_conv, op1)[1]
        int2_sha = sha256_hex(int2_bytes) if int2_bytes else ""
        main_sha = sha256_hex(main_bytes) if main_bytes else ""
        row_main = self.db_avatar(
            self.org_a, self.ids["integration_a"], "contact", FIXTURES["main"]["peer"]
        )
        row_int2 = self.db_avatar(
            self.org_a, self.ids["integration_a2"], "contact", FIXTURES["main"]["peer"]
        )
        files_a = {item["name"] for item in self.db_files(self.org_a)}
        passed = (
            assign_ok
            and foreign_list_status == 200
            and main_conv not in foreign_ids
            and foreign_route_status == 404
            and foreign_route_code == "not_found"
            and assignee_list_status == 200
            and assignee_conv in assignee_ids
            and main_conv not in assignee_ids
            and assignee_target_status == 404
            and assignee_own_status == 200
            and viewer_status == 200
            and op1_status == 200
            and op2_status == 200
            and foreign_org_status == 403
            and parse_body(foreign_org_raw).get("code") == "forbidden"
            and orgb_list_status == 200
            and orgb_item is not None
            and orgb_item.get("avatar_version") is None
            and orgb_route_status == 404
            and orgb_route_code == "avatar_unavailable"
            and site_detail_status == 200
            and site_detail.get("avatar_version") is None
            and site_detail.get("account_avatar_version") is None
            and site_route_status == 404
            and internal_route_status == 404
            and main_sha == sha256_hex(self.assets["main"])
            and int2_sha == sha256_hex(self.assets["integration-two"])
            and main_sha != int2_sha
            and row_main is not None
            and row_int2 is not None
            and row_main["sha256"] != row_int2["sha256"]
            and row_main["sha256"] in files_a
            and row_int2["sha256"] in files_a
        )
        self.scenario(
            "isolation",
            "Second organization, foreign department and assignee-only visibility are isolated, integration keys are separate",
            passed,
            "foreign_list_has_main=%s foreign_route=%s/%s assignee_target=%s assignee_own=%s viewer=%s orgb_list_route=%s orgb_route=%s/%s site_fields=%s/%s site_route=%s internal_route=%s main_sha=%s int2_sha=%s"
            % (
                main_conv in foreign_ids,
                foreign_route_status,
                foreign_route_code,
                assignee_target_status,
                assignee_own_status,
                viewer_status,
                orgb_list_status,
                orgb_route_status,
                orgb_route_code,
                site_detail.get("avatar_version"),
                site_detail.get("account_avatar_version"),
                site_route_status,
                internal_route_status,
                main_sha[:12],
                int2_sha[:12],
            ),
        )

    def scenario_sse_isolation(self):
        op1 = self.tokens["operator1"]["jwt"]
        foreign = self.tokens["foreign_operator"]["jwt"]
        assignee = self.tokens["assignee_operator"]["jwt"]
        orgb = self.tokens["orgb_operator"]["jwt"]
        sse_conv = self.fixture_ids["sse"]
        frames_op1, stop_op1, _, status_op1 = self.sse_collect(self.org_a, op1, 8)
        frames_foreign, stop_foreign, _, status_foreign = self.sse_collect(self.org_a, foreign, 8)
        frames_assignee, stop_assignee, _, status_assignee = self.sse_collect(self.org_a, assignee, 8)
        frames_orgb, stop_orgb, _, status_orgb = self.sse_collect(self.org_b, orgb, 8)
        cross_status, cross_payload, _ = self.api(
            "GET", "/admin/v1/orgs/%s/events" % self.org_a, orgb
        )
        time.sleep(0.7)
        fixture = FIXTURES["sse"]
        self.age_avatar(self.org_a, self.ids["integration_a"], "contact", fixture["peer"], "soft")
        self.configure_contact(
            INSTANCE_A,
            fixture["jid"],
            find_asset="sse-old",
            live_asset="sse-new",
            find_expired=True,
            live_expired=False,
        )
        self.api("GET", "/admin/v1/orgs/%s/conversations?limit=100" % self.org_a, op1)
        deadline = time.time() + 10
        while time.time() < deadline:
            row = self.db_avatar(self.org_a, self.ids["integration_a"], "contact", fixture["peer"])
            if row and row["sha256"] == sha256_hex(self.assets["sse-new"]):
                break
            time.sleep(0.1)
        time.sleep(1.0)
        for stop in (stop_op1, stop_foreign, stop_assignee, stop_orgb):
            stop.set()
        time.sleep(0.3)
        expected_version = sha256_hex(self.assets["sse-new"])[:16]
        op1_done = [
            frame
            for frame in frames_op1
            if "conversation.avatar" in frame and sse_conv in frame and expected_version in frame
        ]
        foreign_done = [frame for frame in frames_foreign if "conversation.avatar" in frame and sse_conv in frame]
        assignee_done = [frame for frame in frames_assignee if "conversation.avatar" in frame and sse_conv in frame]
        orgb_done = [frame for frame in frames_orgb if "conversation.avatar" in frame and sse_conv in frame]
        payload_ok = False
        for frame in op1_done:
            data_line = ""
            for line in frame.splitlines():
                if line.startswith("data:"):
                    data_line += line[5:].strip()
            try:
                parsed = json.loads(data_line)
                payload = parsed.get("payload") or {}
                text = json.dumps(parsed)
                payload_ok = (
                    list(payload.keys()) == ["kind", "version"]
                    and payload.get("kind") == "contact"
                    and payload.get("version") == expected_version
                    and all(
                        forbidden not in text
                        for forbidden in (
                            fixture["peer"],
                            fixture["jid"],
                            "http",
                            "localhost4",
                            "@",
                            fixture["name"],
                        )
                    )
                )
            except ValueError:
                payload_ok = False
            if payload_ok:
                break
        passed = (
            status_op1["status"] == 200
            and status_foreign["status"] == 200
            and status_assignee["status"] == 200
            and status_orgb["status"] == 200
            and bool(op1_done)
            and payload_ok
            and not foreign_done
            and not assignee_done
            and not orgb_done
            and cross_status == 403
        )
        self.scenario(
            "sse-isolation",
            "conversation.avatar reaches only visible actors, carries only kind and version, and never crosses orgs or departments",
            passed,
            "operator_events=%d foreign_events=%d assignee_events=%d orgb_events=%d cross_org_status=%s payload_ok=%s"
            % (
                len(op1_done),
                len(foreign_done),
                len(assignee_done),
                len(orgb_done),
                cross_status,
                payload_ok,
            ),
        )

    def scenario_metrics_and_privacy(self):
        metrics = self.metric_subset()
        counters = self.counter_snapshot()
        with self.lock:
            missing_where = self.find_contacts_without_where
        log_lines = []
        try:
            log_lines = self.harness.log_path.read_text("utf-8", "replace").splitlines()
        except OSError:
            pass
        avatar_logs = [
            line
            for line in log_lines
            if "avatar refresh finished" in line or "avatar" in line.lower() and "sweep" in line.lower()
        ]
        leaked = [
            line
            for line in avatar_logs
            if any(token in line for token in ("@", "http://", "https://", "5511000000", "Fixture"))
        ]
        self.scenario(
            "privacy-logs-and-events",
            "Avatar logs carry ids, outcome and latency only and findContacts never omits where.remoteJid",
            missing_where == 0 and not leaked,
            "findContacts_without_where=%d avatar_log_lines=%d leaked=%d"
            % (missing_where, len(avatar_logs), len(leaked)),
        )
        self.final_metrics = metrics
        self.final_counters = counters
        self.scenario(
            "metrics-observed",
            "Prometheus avatar and Evolution operation counters are populated",
            metrics.get("poph_avatars_refresh_ready_total", 0) > 0
            and metrics.get("poph_avatars_cdn_downloads_total", 0) > 0
            and metrics.get("poph_calls_evolution_find_contact_picture_total", 0) > 0,
            json.dumps(metrics, sort_keys=True),
        )

    def prepare_browser_state(self):
        fixture = FIXTURES["missing_row"]
        self.delete_avatar(
            self.org_a, self.ids["integration_a"], "contact", fixture["peer"]
        )
        self.configure_contact(
            INSTANCE_A,
            fixture["jid"],
            find_asset="missing-row",
            live_asset="missing-row",
        )
        live_fixture = FIXTURES["new_live"]
        self.configure_contact(
            INSTANCE_A,
            live_fixture["jid"],
            find_asset="new-live",
            live_asset="new-live",
        )
        time.sleep(0.3)

    def browser_config(self):
        assets = {name: sha256_hex(data) for name, data in self.assets.items()}
        handles = {}
        for handle, info in self.handles.items():
            handles[handle] = dict(info)
        conv_ids = dict(self.fixture_ids)
        conv_ids.update(
            {
                "site": self.ids["site_conversation"],
                "internal": self.ids["internal_conversation"],
                "support": self.ids["support"],
                "sales": self.ids["sales"],
                "agent_a": self.ids["agent_a"],
            }
        )
        return {
            "label": "SIMULATED",
            "data": "fictitious",
            "base_url": self.base_url,
            "control_url": self.evo_url + "/__ava07",
            "out_dir": str(self.out_dir),
            "work_dir": str(self.workdir),
            "org_a": self.org_a,
            "org_b": self.org_b,
            "actors": self.tokens,
            "global_token": self.global_token,
            "integration": {
                "a": self.ids["integration_a"],
                "a2": self.ids["integration_a2"],
                "b": self.ids["integration_b"],
            },
            "ids": conv_ids,
            "handles": handles,
            "assets": assets,
            "versions": self.asset_versions,
            "fixtures": FIXTURES,
            "webhook": {
                "org_a": self.org_a,
                "instance_a": INSTANCE_A,
                "secret_a": WEBHOOK_SECRET_A,
                "instance_a2": INSTANCE_A2,
                "secret_a2": WEBHOOK_SECRET_A2,
                "org_b": self.org_b,
                "instance_b": INSTANCE_B,
                "secret_b": WEBHOOK_SECRET_B,
            },
        }

    def run_browser(self):
        config_path = self.workdir / "ava07-browser-config.json"
        config_path.write_text(json.dumps(self.browser_config()), encoding="utf-8")
        os.chmod(config_path, 0o600)
        proof = REPO_ROOT / "console" / "scripts" / "avatars-proof.mjs"
        log_path = self.out_dir / "browser.log"
        with open(log_path, "wb") as log:
            proc = subprocess.Popen(
                ["node", str(proof), "--config", str(config_path)],
                stdout=log,
                stderr=subprocess.STDOUT,
                cwd=str(REPO_ROOT),
                env=self.child_env(),
            )
            self.browser_proc = proc
            deadline = time.time() + 900
            while proc.poll() is None:
                if time.time() > deadline:
                    proc.kill()
                    raise RuntimeError("browser proof timed out; tail in browser.log")
                time.sleep(0.1)
            code = proc.returncode
            self.browser_proc = None
        report_path = self.out_dir / "report.json"
        if report_path.exists():
            try:
                self.browser_report = json.loads(report_path.read_text(encoding="utf-8"))
            except ValueError:
                self.browser_report = {}
        for entry in self.browser_report.get("scenarios") or []:
            self.scenarios.append(entry)
        if code != 0 and not self.browser_report:
            self.scenario(
                "browser",
                "Browser proof exited nonzero without a report",
                False,
                "exit=%s; see browser.log" % code,
            )
        return code

    def run(self):
        self.started_at = time.time()
        self.out_dir.mkdir(parents=True, exist_ok=True)
        (self.out_dir / "screenshots").mkdir(parents=True, exist_ok=True)
        binary_sha = sha256_hex(self.binary.read_bytes())
        try:
            commit = (
                subprocess.run(
                    ["git", "-C", str(REPO_ROOT), "rev-parse", "HEAD"],
                    capture_output=True,
                    text=True,
                    timeout=30,
                ).stdout.strip()
                or "unknown"
            )
        except Exception:
            commit = "unknown"
        fatal = ""
        try:
            self.prepare_assets()
            self.prepare_identity()
            self.make_tokens()
            self.start_fake_services()
            self.run_phase1()
            self.build_handles()
            self.seed_base()
            self.create_site()
            self.scenario_lid_alias()
            self.scenario_cdn_failures()
            self.scenario_efficiency()
            self.scenario_parallel()
            self.scenario_restart()
            self.scenario_evolution_down()
            self.scenario_isolation()
            self.scenario_sse_isolation()
            self.scenario_metrics_and_privacy()
            self.prepare_browser_state()
            self.run_browser()
            self.final_counters = self.counter_snapshot()
            try:
                self.final_metrics = self.metric_subset()
            except Exception:
                pass
        except Exception as error:
            fatal = traceback.format_exc()
            sys.stderr.write(fatal + "\n")
            tail = fatal.splitlines()[-1] if fatal.splitlines() else str(error)
            self.scenario("fatal", "Simulation aborted", False, tail[:600])
        finally:
            self.stop_everything()
        try:
            harness_log = self.workdir / "harness.log"
            if harness_log.exists():
                shutil.copyfile(harness_log, self.out_dir / "harness.log")
        except OSError:
            pass
        browser_scenarios = self.browser_report.get("scenarios") or []
        all_scenarios = [entry for entry in self.scenarios if entry not in browser_scenarios]
        browser_network = self.browser_report.get("network") or {}
        existing_report = dict(self.browser_report)
        existing_report.update(
            {
                "task": "AVA-07",
                "label": "SIMULATED",
                "data": "fictitious",
                "binary": str(self.binary),
                "binary_sha256": binary_sha,
                "commit": commit,
                "base_url": self.base_url,
                "evolution_url": self.evo_url,
                "cdn_url": self.cdn_url,
                "llm_url": self.llm_url,
                "ports": {
                    "harness": HARNESS_PORT,
                    "evolution": EVOLUTION_PORT,
                    "cdn": CDN_PORT,
                    "llm": LLM_PORT,
                    "cdn_forwarder": 80,
                },
                "network_namespace": True,
                "loopback_only": True,
                "simulation": {
                    "method": "fake Evolution, fake CDN, fake LLM and real poph inside a private Linux user and network namespace; localhost4 port 80 forwarder to the fake CDN on 127.0.0.1:18897; Playwright with system Chrome",
                    "controlled_time": "controlled-time simulation on the temporary isolated database: aging contact_avatars timestamps (soft-stale day 14, hard expiry day 20) and fake Evolution URL swaps whose stored URL has oe in the past; details under controlled_time",
                    "stale_url_guard": "old stored Evolution URLs with oe in the past are never downloaded; CDN serves old path 200 if requested and asserts zero requests during swaps",
                    "deviation": "the product refuses IP literal hosts and explicit ports, so the temp config allowlists 127.0.0.1 and localhost4 and downloads use http://localhost4/... forwarded inside the private network namespace to 127.0.0.1:18897",
                },
                "scenarios": self.scenarios,
                "screenshots": self.browser_report.get("screenshots", []),
                "metrics": getattr(self, "final_metrics", {}),
                "counters": getattr(self, "final_counters", self.counter_snapshot()),
                "network": browser_network,
                "fatal": fatal[-4000:] if fatal else "",
                "duration_seconds": round(time.time() - self.started_at, 1),
                "pass": all(entry.get("pass") for entry in self.scenarios)
                and not fatal
                and bool(browser_scenarios),
            }
        )
        report_path = self.out_dir / "report.json"
        tmp_path = self.out_dir / "report.json.tmp"
        tmp_path.write_text(json.dumps(existing_report, indent=2, ensure_ascii=False), encoding="utf-8")
        tmp_path.replace(report_path)
        shutil.rmtree(self.workdir, ignore_errors=True)
        passed = existing_report["pass"]
        print(
            json.dumps(
                {
                    "pass": passed,
                    "label": "SIMULATED",
                    "scenarios_passed": sum(1 for entry in self.scenarios if entry.get("pass")),
                    "scenarios_total": len(self.scenarios),
                    "report": str(report_path),
                    "fatal": bool(fatal),
                },
                ensure_ascii=False,
            )
        )
        return 0 if passed else 1


def ensure_namespace():
    if os.environ.get("AVA07_NETNS") == "1":
        return
    script = os.path.abspath(__file__)
    command = [
        "unshare",
        "--user",
        "--map-root-user",
        "--net",
        "sh",
        "-c",
        'ip link set lo up && exec "$@"',
        "sh",
        sys.executable,
        script,
        *sys.argv[1:],
    ]
    env = dict(os.environ)
    env["AVA07_NETNS"] = "1"
    os.execvpe("unshare", command, env)


def main():
    parser = argparse.ArgumentParser(description="AVA-07 isolated avatar proof")
    parser.add_argument("--binary", required=True, help="path to the poph binary built from this worktree")
    parser.add_argument("--out", required=True, help="output directory for report.json, logs and screenshots")
    args = parser.parse_args()
    ensure_namespace()
    runner = Simulation(args.binary, args.out)

    def terminate(signum, frame):
        runner.stop_everything()
        raise SystemExit(128 + signum)

    signal.signal(signal.SIGINT, terminate)
    signal.signal(signal.SIGTERM, terminate)
    signal.signal(signal.SIGHUP, terminate)
    return runner.run()


if __name__ == "__main__":
    sys.exit(main())
