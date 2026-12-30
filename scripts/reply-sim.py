#!/usr/bin/env python3
import argparse
import base64
import copy
import email.parser
import email.policy
import hashlib
import json
import os
import shutil
import signal
import sqlite3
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

WEBHOOK_SECRET_HEADER = "X-Evolution-Webhook-Secret"
WEBHOOK_SECRET = "rpl16-webhook-secret"
EVOLUTION_KEY = "rpl16-evolution-key"
LLM_KEY = "rpl16-llm-key"
CIPHER_KEY = "rpl16-throwaway-cipher-key"
INSTANCE_A = "rpl16-a"
INSTANCE_B = "rpl16-b"
ACCOUNT_PHONE_A = "5511000000091"
ACCOUNT_PHONE_B = "5511000000092"
CONTACT_PHONE = "5511000000101"
CONTACT_JID = CONTACT_PHONE + "@s.whatsapp.net"
SECOND_PHONE = "5511000000102"
SECOND_JID = SECOND_PHONE + "@s.whatsapp.net"
ORG_B_PHONE = "5511000000109"
ORG_B_JID = ORG_B_PHONE + "@s.whatsapp.net"
OTHER_CHAT_PHONE = "5511000000107"
OTHER_CHAT_JID = OTHER_CHAT_PHONE + "@s.whatsapp.net"
REPO_ROOT = Path(__file__).resolve().parent.parent
THUMB_BASE64 = "/9j/4AAQSkZJRgAB"
TINY_PNG_BASE64 = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII="
PDF_BYTES = b"%PDF-1.4\n%%EOF\n"
MP4_BYTES = bytes.fromhex("000000186674797069736f6d0000020069736f6d69736f32")
MP3_BYTES = b"ID3\x04\x00\x00\x00\x00\x00\x00" + b"\xff\xfb\x90\x00" * 32


def json_response(handler, status, payload):
    raw = json.dumps(payload).encode()
    handler.send_response(status)
    handler.send_header("Content-Type", "application/json")
    handler.send_header("Content-Length", str(len(raw)))
    handler.end_headers()
    handler.wfile.write(raw)


def evolution_jid(number):
    text = str(number).strip()
    if "@" in text:
        return text
    digits = "".join(character for character in text if character.isdigit())
    if digits.startswith("55") and len(digits) == 12:
        return "%s9%s@s.whatsapp.net" % (digits[:4], digits[4:])
    if digits:
        return digits + "@s.whatsapp.net"
    return text


def read_bytes(handler):
    size = int(handler.headers.get("Content-Length") or 0)
    return handler.rfile.read(size) if size > 0 else b""


def parse_multipart(content_type, raw):
    head = ("Content-Type: " + content_type + "\r\nMIME-Version: 1.0\r\n\r\n").encode("latin-1")
    message = email.parser.BytesParser(policy=email.policy.default).parsebytes(head + raw)
    fields = []
    file_info = None
    if not message.is_multipart():
        return fields, file_info
    for part in message.walk():
        if part.is_multipart():
            continue
        name = part.get_param("name", header="content-disposition")
        filename = part.get_filename()
        payload = part.get_payload(decode=True) or b""
        if filename is not None:
            file_info = {
                "name": name or "file",
                "filename": filename,
                "content_type": part.get_content_type(),
                "size": len(payload),
            }
        elif name is not None:
            fields.append((name, payload.decode("utf-8", "replace")))
    return fields, file_info


def bracket_segments(name):
    if "[" not in name:
        return None
    prefix, rest = name.split("[", 1)
    segments = [prefix]
    rest = "[" + rest
    while rest:
        if not rest.startswith("["):
            return None
        inner = rest[1:]
        close = inner.find("]")
        if close < 0:
            return None
        segments.append(inner[:close])
        rest = inner[close + 1:]
    return segments


def insert_nested(root, head, tail, value):
    if not tail:
        root[head] = value
        return
    entry = root.get(head)
    if not isinstance(entry, dict):
        entry = {}
        root[head] = entry
    insert_nested(entry, tail[0], tail[1:], value)


def nested_quoted(fields):
    root = {}
    for name, value in fields:
        segments = bracket_segments(name)
        if not segments or segments[0] != "quoted":
            continue
        rest = segments[1:]
        if len(rest) < 2:
            continue
        insert_nested(root, rest[0], rest[1:], value)
    return root


def check_json_quoted(body):
    if not isinstance(body, dict) or "quoted" not in body:
        return 200, None, None
    quoted = body.get("quoted")
    if isinstance(quoted, str):
        return 400, "the quoted field is JSON text", None
    if not isinstance(quoted, dict):
        return 200, None, None
    key = quoted.get("key")
    if "fromMe" in quoted or (isinstance(key, dict) and "fromMe" in key):
        return 400, "the quoted key carries fromMe", None
    if not isinstance(key, dict):
        return 200, None, None
    quoted_id = key.get("id")
    has_id = isinstance(quoted_id, str) and quoted_id != ""
    complete_key = (
        has_id
        and isinstance(key.get("remoteJid"), str)
        and isinstance(key.get("participant"), str)
    )
    message = quoted.get("message")
    has_message = isinstance(message, dict) and len(message) > 0
    if complete_key and has_message:
        return 200, None, copy.deepcopy(quoted)
    if has_id:
        return 200, None, None
    return 400, "the quoted key has no id", None


def check_multipart_quoted(fields):
    for name, value in fields:
        if name == "quoted" and value.lstrip().startswith("{"):
            return 500, "the quoted field is JSON text in a multipart body", None
    for name, _value in fields:
        if name in ("fromMe", "quoted[fromMe]", "quoted[key][fromMe]"):
            return 400, "fromMe is not accepted as a field", None
    if not any(name.startswith("quoted[") for name, _value in fields):
        return 200, None, None
    names = {name for name, _value in fields}
    if "quoted[key][id]" not in names:
        return 400, "the quoted key has no id", None
    has_remote = "quoted[key][remoteJid]" in names
    has_participant = "quoted[key][participant]" in names
    has_message = any(name.startswith("quoted[message][") for name in names)
    if has_remote and has_participant and has_message:
        return 200, None, nested_quoted(fields)
    if not has_message and not has_remote and not has_participant:
        return 200, None, None
    return 400, "the quoted block is incomplete", None


def media_payload_for(content):
    if content is None:
        return TINY_PNG_BASE64, "image/png"
    image = content.get("imageMessage")
    if isinstance(image, dict):
        mime = image.get("mimetype") or "image/png"
        if "jpeg" in mime:
            return THUMB_BASE64 + "AAQSkZJRgABAQAAAQABAAD/2wBDAA==", mime
        return TINY_PNG_BASE64, mime
    video = content.get("videoMessage")
    if isinstance(video, dict):
        return base64.b64encode(MP4_BYTES).decode(), video.get("mimetype") or "video/mp4"
    audio = content.get("audioMessage")
    if isinstance(audio, dict):
        return base64.b64encode(MP3_BYTES).decode(), audio.get("mimetype") or "audio/mpeg"
    document = content.get("documentMessage")
    if isinstance(document, dict):
        return base64.b64encode(PDF_BYTES).decode(), document.get("mimetype") or "application/pdf"
    sticker = content.get("stickerMessage")
    if isinstance(sticker, dict):
        return TINY_PNG_BASE64, sticker.get("mimetype") or "image/webp"
    return TINY_PNG_BASE64, "image/png"


class EvolutionStore:
    def __init__(self, instances):
        self.lock = threading.Lock()
        self.instances = list(instances)
        self.owners = {INSTANCE_A: ACCOUNT_PHONE_A, INSTANCE_B: ACCOUNT_PHONE_B}
        self.records = []
        self.rejected = []
        self.rules = []
        self.sequence = 0

    def snapshot(self):
        with self.lock:
            return {
                "records": copy.deepcopy(self.records),
                "rejected": copy.deepcopy(self.rejected),
                "rules": copy.deepcopy(self.rules),
            }

    def add_rule(self, rule):
        with self.lock:
            self.rules.append(rule)

    def clear_rules(self):
        with self.lock:
            self.rules.clear()

    def match_rule(self, kind, fields, body):
        text = ""
        if isinstance(body, dict):
            text = str(body.get("text") or body.get("caption") or "")
        if fields is not None:
            mapping = dict(fields)
            text = mapping.get("text") or mapping.get("caption") or mapping.get("fileName") or ""
        with self.lock:
            for index, rule in enumerate(list(self.rules)):
                wanted_kind = rule.get("kind")
                if wanted_kind and wanted_kind != kind:
                    continue
                marker = rule.get("match_text")
                if marker and marker not in text:
                    continue
                remaining = rule.get("remaining")
                if remaining is not None:
                    if remaining <= 0:
                        continue
                    rule["remaining"] = remaining - 1
                return copy.deepcopy(rule)
        return None

    def note_attempt(self, entry, rejected):
        with self.lock:
            self.sequence += 1
            entry["sequence"] = self.sequence
            if rejected:
                self.rejected.append(entry)
            else:
                self.records.append(entry)


def make_evolution_handler(store):
    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, fmt, *args):
            pass

        def do_GET(self):
            path = self.path.split("?")[0]
            if path == "/__reply_evolution/state":
                json_response(self, 200, store.snapshot())
                return
            if path == "/instance/fetchInstances":
                items = []
                for name in store.instances:
                    owner = store.owners.get(name, ACCOUNT_PHONE_A) + "@s.whatsapp.net"
                    items.append({
                        "name": name,
                        "instance": {"instanceName": name, "ownerJid": owner, "state": "open"},
                        "ownerJid": owner,
                        "connectionState": "open",
                    })
                json_response(self, 200, items)
                return
            if path.startswith("/instance/connectionState/"):
                name = path.rsplit("/", 1)[-1]
                json_response(self, 200, {
                    "instance": {"instanceName": name, "state": "open"},
                    "state": "open",
                })
                return
            json_response(self, 404, {"error": "not found"})

        def do_POST(self):
            path = self.path.split("?")[0]
            raw = read_bytes(self)
            content_type = self.headers.get("Content-Type") or ""
            if path == "/__reply_evolution/fail_next":
                body = json.loads(raw or b"{}")
                store.add_rule({
                    "kind": body.get("kind"),
                    "status": int(body.get("status") or 500),
                    "remaining": int(body.get("count") or 1),
                    "delay_ms": int(body.get("delay_ms") or 0),
                    "match_text": body.get("match_text"),
                })
                json_response(self, 200, {"ok": True})
                return
            if path == "/__reply_evolution/reject_text":
                body = json.loads(raw or b"{}")
                store.add_rule({
                    "kind": body.get("kind") or "sendText",
                    "status": int(body.get("status") or 400),
                    "remaining": None,
                    "delay_ms": int(body.get("delay_ms") or 0),
                    "match_text": body.get("marker") or "",
                })
                json_response(self, 200, {"ok": True})
                return
            if path == "/__reply_evolution/clear_rules":
                store.clear_rules()
                json_response(self, 200, {"ok": True})
                return
            parts = [part for part in path.split("/") if part]
            if path.startswith("/chat/getBase64FromMediaMessage"):
                body = json.loads(raw or b"{}")
                message = body.get("message") or {}
                content = message.get("message")
                data, mime = media_payload_for(content)
                json_response(self, 200, {"data": {"base64": data, "mimetype": mime}})
                return
            if path.startswith("/chat/findMessages"):
                json_response(self, 200, {"messages": {"records": [], "total": 0}, "count": 0})
                return
            if path.startswith("/chat/whatsappNumbers/"):
                body = json.loads(raw or b"{}")
                numbers = body.get("numbers") or []
                rows = []
                for value in numbers:
                    text = str(value)
                    jid = evolution_jid(text)
                    if text.strip().endswith("@lid"):
                        rows.append({"jid": text, "exists": True, "number": text, "lid": "lid"})
                    else:
                        rows.append({"jid": jid, "exists": bool(jid), "number": text})
                json_response(self, 200, rows)
                return
            if path.startswith("/chat/fetchProfile/"):
                body = json.loads(raw or b"{}")
                text = str(body.get("number") or "").strip()
                if not text:
                    json_response(self, 400, {"status": 400, "error": "Bad Request", "message": []})
                    return
                json_response(self, 200, {
                    "wuid": evolution_jid(text),
                    "numberExists": True,
                    "picture": None,
                    "status": None,
                    "isBusiness": False,
                })
                return
            if path.startswith("/chat/fetchProfilePictureUrl/"):
                body = json.loads(raw or b"{}")
                json_response(self, 200, {
                    "wuid": evolution_jid(body.get("number") or ""),
                    "profilePictureUrl": None,
                })
                return
            if path.startswith("/chat/findContacts"):
                json_response(self, 200, [])
                return
            if path.startswith("/message/sendPresence"):
                json_response(self, 200, {"success": True})
                return
            if len(parts) >= 3 and parts[0] == "message" and parts[1] in ("sendText", "sendMedia"):
                self.handle_send(parts[1], parts[2], raw, content_type)
                return
            if parts and parts[0] in ("webhook", "instance", "settings"):
                json_response(self, 200, {})
                return
            message = ("Cannot POST " + path).encode()
            self.send_response(404)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(message)))
            self.end_headers()
            self.wfile.write(message)

        def handle_send(self, kind, instance, raw, content_type):
            body = None
            fields = None
            file_info = None
            if content_type.startswith("application/json"):
                try:
                    body = json.loads(raw or b"{}")
                except ValueError:
                    body = None
                status, reason, quoted = check_json_quoted(body)
            elif content_type.startswith("multipart/form-data"):
                fields, file_info = parse_multipart(content_type, raw)
                status, reason, quoted = check_multipart_quoted(fields)
            else:
                status, reason, quoted = 400, "the request body is neither JSON nor a multipart form", None
            rule = store.match_rule(kind, fields, body) if status == 200 else None
            if rule is not None:
                if rule.get("delay_ms"):
                    time.sleep(rule["delay_ms"] / 1000.0)
                status = int(rule.get("status") or 500)
                reason = "simulated failure"
            attempt = {
                "kind": kind,
                "instance": instance,
                "status": status,
                "content_type": content_type,
                "received_at": int(time.time() * 1000),
                "json": copy.deepcopy(body),
                "fields": dict(fields) if fields is not None else None,
                "file": copy.deepcopy(file_info),
                "quoted": copy.deepcopy(quoted),
                "quote_applied": quoted is not None,
                "reason": reason,
            }
            rejected = status >= 400
            store.note_attempt(attempt, rejected)
            if rejected:
                json_response(self, status, {"message": reason or "rejected"})
                return
            json_response(self, 200, {
                "key": {
                    "id": "RPL16-SENT-%d" % attempt["sequence"],
                    "remoteJid": (CONTACT_JID if not isinstance(body, dict) or not body.get("number")
                                  else str(body.get("number"))),
                    "fromMe": True,
                },
                "messageTimestamp": int(time.time()),
            })

        def do_DELETE(self):
            json_response(self, 200, {})

    return Handler


def make_llm_handler():
    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, fmt, *args):
            pass

        def do_GET(self):
            json_response(self, 404, {"error": "not found"})

        def do_POST(self):
            read_bytes(self)
            payload = (
                'data: {"choices":[{"delta":{"content":"RPL-16 simulated reply."}}]}\n\n'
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


def start_server(handler, port):
    server = ThreadingHTTPServer(("127.0.0.1", port), handler)
    server.daemon_threads = True
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    return server


def http_call(method, url, token=None, body=None, headers=None, timeout=30, raw=None, content_type=None):
    data = None
    hdrs = {"Accept": "application/json"}
    if raw is not None:
        data = raw
        if content_type:
            hdrs["Content-Type"] = content_type
    elif body is not None:
        data = json.dumps(body).encode()
        hdrs["Content-Type"] = "application/json"
    if token:
        hdrs["Authorization"] = "Bearer " + token
    if headers:
        hdrs.update(headers)
    request = urllib.request.Request(url, data=data, headers=hdrs, method=method)
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            payload = response.read()
            return response.status, parse_json_body(payload)
    except urllib.error.HTTPError as error:
        return error.code, parse_json_body(error.read())


def parse_json_body(raw):
    if not raw:
        return {}
    try:
        value = json.loads(raw)
        return value
    except ValueError:
        return {"raw": raw.decode("utf-8", "replace")[:500]}


def multipart_body(boundary, fields, file_field=None):
    chunks = []
    for name, value in fields:
        chunks.append(
            ("--%s\r\nContent-Disposition: form-data; name=\"%s\"\r\n\r\n%s\r\n"
             % (boundary, name, value)).encode()
        )
    if file_field is not None:
        name, filename, mime, content = file_field
        chunks.append(
            ("--%s\r\nContent-Disposition: form-data; name=\"%s\"; filename=\"%s\"\r\n"
             "Content-Type: %s\r\n\r\n" % (boundary, name, filename, mime)).encode()
        )
        chunks.append(content)
        chunks.append(b"\r\n")
    chunks.append(("--%s--\r\n" % boundary).encode())
    return b"".join(chunks)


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
                raise RuntimeError("harness exited early with code %s; log tail: %s"
                                   % (self.process.returncode, self.log_tail()))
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


def write_config(path, data_dir, harness_port, llm_port, evolution_port, global_hash,
                 with_evolution, org_a, integration_a, org_b, integration_b):
    lines = [
        "[server]",
        'address = "127.0.0.1"',
        "port = %d" % harness_port,
        "",
        "[data]",
        "directory = " + json.dumps(str(data_dir)),
        "",
        "[log]",
        'level = "info"',
        'format = "readable"',
        "",
        "[llm]",
        'provider = "openai_compativel"',
        "url_base = " + json.dumps("http://127.0.0.1:%d/v1" % llm_port),
        'key_env = "RPL16_LLM_KEY"',
        "model_turn_refusal = false",
        'model = "rpl16-fake-model"',
        "timeout_seconds = 30",
        "retries = 0",
        "simultaneous = 4",
        "temperature = 0.0",
        "max_output_tokens = 256",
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
        'mode = "token"',
        "",
        "[ui]",
        'default_locale = "en-US"',
        "",
        "[media]",
        'backend = "disk"',
        "",
        "[assistant]",
        "enabled = false",
        "",
    ]
    lines.extend([
        "[evolution]",
        "url_base = " + json.dumps("http://127.0.0.1:%d" % evolution_port),
        "webhook_base_url = " + json.dumps("http://127.0.0.1:%d" % harness_port),
        "",
    ])
    if with_evolution:
        lines.extend([
            "[[evolution.instances]]",
            "org_id = " + json.dumps(org_a),
            "instance = " + json.dumps(INSTANCE_A),
            "integration_id = " + json.dumps(integration_a),
            'secret_env = "RPL16_WEBHOOK_SECRET"',
            "",
            "[[evolution.instances]]",
            "org_id = " + json.dumps(org_b),
            "instance = " + json.dumps(INSTANCE_B),
            "integration_id = " + json.dumps(integration_b),
            'secret_env = "RPL16_WEBHOOK_SECRET"',
            "",
        ])
    lines.extend([
        "[admin]",
        "global_tokens = [",
        '  { label = "rpl16-sim", hash = %s },' % json.dumps(global_hash),
        "]",
        "",
    ])
    path.write_text("\n".join(lines), encoding="utf-8")


def text_quote(stanza_id, participant, quoted_message, remote_jid=None, from_me=None):
    quote = {
        "stanzaId": stanza_id,
        "participant": participant,
        "quotedMessage": quoted_message,
    }
    if remote_jid:
        quote["remoteJid"] = remote_jid
    if from_me is not None:
        quote["fromMe"] = from_me
    return quote


def reply_event(jid, external_id, text, quote, push_name="RPL-16 Contact", inner=False,
                from_me=False, instance=INSTANCE_A, participant=None, participant_alt=None):
    key = {"id": external_id, "remoteJid": jid, "fromMe": from_me}
    if participant:
        key["participant"] = participant
    if participant_alt:
        key["participantAlt"] = participant_alt
    data = {
        "key": key,
        "messageType": "extendedTextMessage" if inner else "conversation",
        "message": (
            {"extendedTextMessage": {"text": text, "contextInfo": quote}}
            if inner else {"conversation": text}
        ),
        "messageTimestamp": int(time.time()),
    }
    if not inner:
        data["contextInfo"] = quote
    if push_name:
        data["pushName"] = push_name
    return {"event": "messages.upsert", "instance": instance, "data": data}


def plain_event(jid, external_id, text, push_name="RPL-16 Contact", from_me=False,
                instance=INSTANCE_A):
    key = {"id": external_id, "remoteJid": jid, "fromMe": from_me}
    data = {
        "key": key,
        "messageType": "conversation",
        "message": {"conversation": text},
        "messageTimestamp": int(time.time()),
    }
    if push_name:
        data["pushName"] = push_name
    return {"event": "messages.upsert", "instance": instance, "data": data}


def media_event(jid, external_id, message_type, content, instance=INSTANCE_A,
                push_name="RPL-16 Contact"):
    data = {
        "key": {"id": external_id, "remoteJid": jid, "fromMe": False},
        "messageType": message_type,
        "message": {message_type: content},
        "messageTimestamp": int(time.time()),
    }
    if push_name:
        data["pushName"] = push_name
    return {"event": "messages.upsert", "instance": instance, "data": data}


class Proof:
    def __init__(self, binary, out_dir):
        self.binary = Path(binary).resolve()
        self.out_dir = Path(out_dir).resolve()
        self.scenarios = []
        self.store = EvolutionStore([INSTANCE_A, INSTANCE_B])
        self.harness = None
        self.evo_server = None
        self.llm_server = None
        self.workdir = Path(tempfile.mkdtemp(prefix="rpl16-"))
        self.base_url = ""
        self.evo_url = ""
        self.llm_url = ""
        self.global_token = ""
        self.org_a = ""
        self.org_b = ""
        self.integration_a = ""
        self.integration_b = ""
        self.conv_a = ""
        self.conv_b = ""
        self.messages_a = {}

    def scenario(self, sid, name, passed, detail):
        self.scenarios.append({
            "id": sid,
            "name": name,
            "pass": bool(passed),
            "detail": str(detail)[:700],
        })

    def api(self, method, path, token=None, body=None):
        return http_call(method, self.base_url + path, token=token or self.global_token, body=body)

    def require(self, method, path, body, expect, label):
        status, payload = self.api(method, path, body=body)
        if status != expect:
            raise RuntimeError("%s answered %s (expected %s): %s"
                               % (label, status, expect, json.dumps(payload)[:300]))
        return payload

    def webhook(self, org, instance, event, secret=WEBHOOK_SECRET):
        url = "%s/webhook/evolution/%s/%s" % (self.base_url, org, instance)
        return http_call("POST", url, body=event, headers={WEBHOOK_SECRET_HEADER: secret})

    def list_conversations(self, org, peer=None):
        suffix = "" if not peer else "&external_peer=%s" % peer
        payload = self.require("GET", "/admin/v1/orgs/%s/conversations?limit=200%s" % (org, suffix),
                               None, 200, "list conversations")
        return payload.get("items") or []

    def find_conversation(self, org, peer):
        for item in self.list_conversations(org, peer):
            if item.get("external_peer") == peer:
                return item["id"]
        raise RuntimeError("conversation not found for peer %s" % peer)

    def messages(self, org, conversation):
        payload = self.require(
            "GET", "/admin/v1/orgs/%s/conversations/%s/messages?limit=200" % (org, conversation),
            None, 200, "list messages")
        return payload.get("items") or []

    def wait_message(self, org, conversation, predicate, timeout=30):
        deadline = time.time() + timeout
        last = []
        while time.time() < deadline:
            last = self.messages(org, conversation)
            for item in last:
                if predicate(item):
                    return item
            time.sleep(0.25)
        raise RuntimeError("message did not appear; last texts=%s"
                           % [item.get("text") for item in last[-8:]])

    def message_by_text(self, org, conversation, text, timeout=30):
        return self.wait_message(org, conversation, lambda item: item.get("text") == text, timeout)

    def record_text_contains(self, record, marker):
        value = (record.get("json") or {}).get("text") or ""
        return marker in value

    def wait_record(self, predicate, timeout=30):
        deadline = time.time() + timeout
        while time.time() < deadline:
            snapshot = self.store.snapshot()
            for record in snapshot["records"]:
                if predicate(record):
                    return record, snapshot
            time.sleep(0.25)
        raise RuntimeError("simulator record did not appear")

    def post_message(self, org, conversation, body):
        return self.api("POST", "/admin/v1/orgs/%s/conversations/%s/messages" % (org, conversation),
                        body=body)

    def send_inbound_media(self, message_type, content, external_id,
                           jid=CONTACT_JID, instance=INSTANCE_A, timeout=30):
        before = {item["id"] for item in self.messages(self.org_a, self.conv_a)} \
            if jid == CONTACT_JID else set()
        status, payload = self.webhook(
            self.org_a, instance,
            media_event(jid, external_id, message_type, content, instance=instance))
        if status != 200:
            raise RuntimeError("media webhook %s answered %s: %s"
                               % (external_id, status, json.dumps(payload)[:300]))
        deadline = time.time() + timeout
        while time.time() < deadline:
            items = self.messages(self.org_a, self.conv_a)
            for item in reversed(items):
                if item["id"] not in before:
                    return item
            time.sleep(0.25)
        raise RuntimeError("inbound media message %s did not appear" % external_id)

    def post_file(self, org, conversation, fields, file_content, filename="rpl16-photo.jpg",
                  mime="image/jpeg"):
        boundary = "rpl16-boundary-%d" % int(time.time() * 1000000)
        body = multipart_body(boundary, fields, ("file", filename, mime, file_content))
        return http_call(
            "POST",
            "%s/admin/v1/orgs/%s/conversations/%s/files" % (self.base_url, org, conversation),
            token=self.global_token,
            raw=body,
            content_type="multipart/form-data; boundary=%s" % boundary,
            timeout=60,
        )

    def sse_collect(self, org, seconds):
        url = "%s/admin/v1/orgs/%s/events" % (self.base_url, org)
        request = urllib.request.Request(
            url, headers={"Accept": "text/event-stream",
                          "Authorization": "Bearer " + self.global_token})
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
        return frames, stop

    def setup_identity(self):
        proc = subprocess.run(
            [str(self.binary), "token", "global", "--label", "rpl16-sim", "--json"],
            capture_output=True, text=True, timeout=60, check=False)
        if proc.returncode != 0:
            raise RuntimeError("global token generation failed: %s" % proc.stderr[:300])
        issued = json.loads(proc.stdout)
        self.global_token = next(value for key, value in issued.items() if key.endswith("do_token"))
        return issued["hash"]

    def seed_phase1(self):
        org_a = self.require("POST", "/admin/v1/orgs",
                             {"name": "RPL-16 Org A", "slug": "rpl16-org-a",
                              "external_tenant_id": "rpl16-tenant-a"}, 201, "create org A")["id"]
        org_b = self.require("POST", "/admin/v1/orgs",
                             {"name": "RPL-16 Org B", "slug": "rpl16-org-b",
                              "external_tenant_id": "rpl16-tenant-b"}, 201, "create org B")["id"]
        self.org_a = org_a
        self.org_b = org_b
        integration_a = self.require(
            "POST", "/admin/v1/orgs/%s/integrations" % org_a,
            {"kind": "whatsapp", "status": "active",
             "config_json": {"evolution_instance_name": INSTANCE_A}},
            201, "create integration A")["id"]
        integration_b = self.require(
            "POST", "/admin/v1/orgs/%s/integrations" % org_b,
            {"kind": "whatsapp", "status": "active",
             "config_json": {"evolution_instance_name": INSTANCE_B}},
            201, "create integration B")["id"]
        self.integration_a = integration_a
        self.integration_b = integration_b

    def seed_conversations(self):
        status, payload = self.webhook(
            self.org_a, INSTANCE_A,
            plain_event(CONTACT_JID, "RPL-ORIG-TXT-1", "RPL-16 customer original text"))
        if status != 200:
            raise RuntimeError("seed webhook answered %s: %s" % (status, json.dumps(payload)[:300]))
        self.conv_a = self.find_conversation(self.org_a, CONTACT_PHONE)
        original = self.message_by_text(self.org_a, self.conv_a, "RPL-16 customer original text")
        self.messages_a["original"] = original["id"]
        status, _ = self.webhook(
            self.org_b, INSTANCE_B,
            plain_event(ORG_B_JID, "RPL-ORG-B-1", "RPL-16 org B original",
                        instance=INSTANCE_B))
        if status != 200:
            raise RuntimeError("org B seed webhook answered %s" % status)
        self.conv_b = self.find_conversation(self.org_b, ORG_B_PHONE)
        self.message_by_text(self.org_b, self.conv_b, "RPL-16 org B original")

    def scenario_simulator_rules(self):
        base = self.evo_url
        boundary = "rpl16check"
        def multipart(fields, filename="photo.jpg", content=b"\xff\xd8\xff\xe0data"):
            raw = multipart_body(boundary, fields, ("file", filename, "image/jpeg", content))
            return http_call("POST", base + "/message/sendMedia/%s" % INSTANCE_A,
                             raw=raw, content_type="multipart/form-data; boundary=%s" % boundary)
        before = len(self.store.snapshot()["records"])
        status_json, _ = multipart([("number", CONTACT_PHONE), ("mediatype", "image"),
                                    ("quoted", '{"key":{"id":"X"}}')])
        status_fromme, _ = multipart([("number", CONTACT_PHONE), ("mediatype", "image"),
                                      ("quoted[key][id]", "X"),
                                      ("quoted[key][fromMe]", "false")])
        status_top, _ = multipart([("number", CONTACT_PHONE), ("mediatype", "image"),
                                   ("fromMe", "false")])
        status_only, _ = multipart([("number", CONTACT_PHONE), ("mediatype", "image"),
                                    ("quoted[key][id]", "RPL-ONLY-ID")])
        status_valid, _ = multipart([
            ("number", CONTACT_PHONE), ("mediatype", "image"),
            ("quoted[key][id]", "RPL-VALID-ID"),
            ("quoted[key][remoteJid]", CONTACT_JID),
            ("quoted[key][participant]", CONTACT_JID),
            ("quoted[message][conversation]", "Valid quoted text"),
        ])
        status_incomplete, _ = multipart([("number", CONTACT_PHONE), ("mediatype", "image"),
                                          ("quoted[key][id]", "X"),
                                          ("quoted[key][remoteJid]", CONTACT_JID)])
        rec_text_only, rec_state = None, None
        status_json_only, _ = http_call("POST", base + "/message/sendText/%s" % INSTANCE_A,
                                        body={"number": CONTACT_PHONE, "text": "only id",
                                              "quoted": {"key": {"id": "JSON-ONLY"}}})
        status_json_fromme, _ = http_call(
            "POST", base + "/message/sendText/%s" % INSTANCE_A,
            body={"number": CONTACT_PHONE, "text": "bad",
                  "quoted": {"key": {"id": "X", "remoteJid": CONTACT_JID,
                                     "participant": CONTACT_JID, "fromMe": False},
                             "message": {"conversation": "bad"}}})
        status_json_valid, _ = http_call(
            "POST", base + "/message/sendText/%s" % INSTANCE_A,
            body={"number": CONTACT_PHONE, "text": "valid json",
                  "quoted": {"key": {"id": "JSON-VALID", "remoteJid": CONTACT_JID,
                                     "participant": CONTACT_JID},
                             "message": {"conversation": "JSON quoted"}}})
        snapshot = self.store.snapshot()
        new_records = snapshot["records"][before:]
        only_records = [r for r in new_records if r["json"] and r["json"].get("text") == "only id"]
        valid_records = [r for r in new_records if r["fields"] and
                         r["fields"].get("quoted[key][id]") == "RPL-VALID-ID"]
        rec_text_only = only_records[0] if only_records else None
        rec_state = valid_records[0] if valid_records else None
        ok = (
            status_json == 500
            and status_fromme == 400
            and status_top == 400
            and status_only == 200
            and rec_text_only is not None and not rec_text_only["quote_applied"]
            and status_valid == 200
            and rec_state is not None
            and rec_state["quote_applied"]
            and rec_state["quoted"]["key"]["id"] == "RPL-VALID-ID"
            and rec_state["quoted"]["message"]["conversation"] == "Valid quoted text"
            and rec_state["file"]["filename"] == "photo.jpg"
            and status_incomplete == 400
            and status_json_only == 200
            and status_json_fromme == 400
            and status_json_valid == 200
        )
        self.scenario(
            "simulator-rules",
            "Simulator rejects 500 JSON-text quoted in multipart and 400 fromMe as a field, "
            "answers 200 without a quote for an identifier only, and records accepted bodies",
            ok,
            "json-text=%s fromMe=%s top-fromMe=%s only-id=%s quoted=%s incomplete=%s "
            "json-only=%s json-fromMe=%s json-valid=%s"
            % (status_json, status_fromme, status_top, status_only, status_valid,
               status_incomplete, status_json_only, status_json_fromme, status_json_valid))

    def scenario_inbound_linked(self):
        quote = text_quote("RPL-ORIG-TXT-1", CONTACT_JID,
                           {"conversation": "RPL-16 customer original text"})
        status, payload = self.webhook(
            self.org_a, INSTANCE_A,
            reply_event(CONTACT_JID, "RPL-INBOUND-TEXT-1", "RPL-16 customer reply text",
                        quote, inner=True))
        item = self.message_by_text(self.org_a, self.conv_a, "RPL-16 customer reply text")
        reply = item.get("reply") or {}
        ok = (
            status == 200
            and item.get("can_reply") is True
            and reply.get("state") == "linked"
            and reply.get("message_id") == self.messages_a["original"]
            and reply.get("author", {}).get("kind") == "contact"
            and reply.get("kind") == "text"
            and reply.get("text") == "RPL-16 customer original text"
        )
        self.messages_a["linked_reply"] = item["id"]
        self.scenario(
            "inbound-linked-text",
            "Customer reply through the webhook links to the local original and carries can_reply",
            ok,
            "webhook=%s reply=%s" % (status, json.dumps(reply)))

    def inbound_kind_event(self, marker, quoted_message, stanza_id=None, **extra):
        quote = text_quote(stanza_id or ("MISSING-" + marker), CONTACT_JID, quoted_message)
        status, payload = self.webhook(
            self.org_a, INSTANCE_A,
            reply_event(CONTACT_JID, "RPL-KIND-" + marker, "RPL-16 kind " + marker, quote, **extra))
        if status != 200:
            raise RuntimeError("kind webhook %s answered %s: %s"
                               % (marker, status, json.dumps(payload)[:300]))
        item = self.message_by_text(self.org_a, self.conv_a, "RPL-16 kind " + marker)
        return item

    def scenario_inbound_kinds(self):
        cases = [
            ("image", {"imageMessage": {"mimetype": "image/jpeg", "caption": "RPL-16 image caption",
                                        "jpegThumbnail": THUMB_BASE64}},
             {"kind": "image", "text": "RPL-16 image caption", "thumb": True}),
            ("video", {"videoMessage": {"mimetype": "video/mp4", "caption": "RPL-16 video caption",
                                        "seconds": 18,
                                        "jpegThumbnail": {str(i): b for i, b in
                                                          enumerate([255, 216, 255, 224, 0, 16])}}},
             {"kind": "video", "text": "RPL-16 video caption", "duration_ms": 18000, "thumb": True}),
            ("gif", {"videoMessage": {"mimetype": "video/mp4", "gifPlayback": True,
                                      "caption": "RPL-16 gif caption", "seconds": 2,
                                      "jpegThumbnail": {"type": "Buffer",
                                                        "data": [255, 216, 255, 224, 0, 16]}}},
             {"kind": "gif", "text": "RPL-16 gif caption", "duration_ms": 2000, "thumb": True}),
            ("sticker", {"stickerMessage": {"mimetype": "image/webp",
                                            "jpegThumbnail": THUMB_BASE64}},
             {"kind": "sticker", "text": "", "thumb": True}),
            ("voice", {"audioMessage": {"mimetype": "audio/ogg; codecs=opus", "ptt": True,
                                        "seconds": 32}},
             {"kind": "voice", "text": "", "duration_ms": 32000}),
            ("audio", {"audioMessage": {"mimetype": "audio/mpeg", "ptt": False,
                                        "seconds": "185", "fileName": "recording.mp3"}},
             {"kind": "audio", "text": "", "duration_ms": 185000}),
            ("document", {"documentMessage": {"mimetype": "application/pdf",
                                              "caption": "RPL-16 document caption",
                                              "fileName": "rpl16-contract.pdf"}},
             {"kind": "document", "text": "RPL-16 document caption",
              "file_name": "rpl16-contract.pdf"}),
            ("document_name", {"documentMessage": {"mimetype": "application/pdf",
                                                    "fileName": "rpl16-only-name.pdf"}},
             {"kind": "document", "text": "", "file_name": "rpl16-only-name.pdf"}),
            ("location", {"locationMessage": {"degreesLatitude": -22.9, "degreesLongitude": -43.2}},
             {"kind": "location", "text": ""}),
            ("contact", {"contactMessage": {"displayName": "RPL-16 Contact Card"}},
             {"kind": "contact", "text": ""}),
            ("poll", {"pollCreationMessage": {"name": "RPL-16 Poll"}},
             {"kind": "poll", "text": "RPL-16 Poll"}),
            ("other", {"weirdUnsupportedMessage": {"value": 1}},
             {"kind": "other", "text": ""}),
        ]
        failures = []
        for marker, quoted, expected in cases:
            item = self.inbound_kind_event(marker, quoted)
            reply = item.get("reply") or {}
            for field, wanted in expected.items():
                if field == "thumb":
                    present = isinstance(reply.get("thumbnail"), dict) and \
                        reply["thumbnail"].get("data")
                    if bool(present) != bool(wanted):
                        failures.append("%s thumbnail=%s" % (marker, reply.get("thumbnail")))
                elif reply.get(field) != wanted:
                    failures.append("%s %s=%r wanted %r" % (marker, field, reply.get(field), wanted))
            if reply.get("state") != "missing":
                failures.append("%s state=%s" % (marker, reply.get("state")))
        unavailable = self.inbound_kind_event(
            "unavailable", {"extendedTextMessage": {"text": ""}},
            push_name=None)
        reply_unavailable = unavailable.get("reply") or {}
        if not (reply_unavailable.get("kind") == "text" and reply_unavailable.get("text") in (None, "")):
            failures.append("unavailable reply=%s" % json.dumps(reply_unavailable))
        self.scenario(
            "inbound-kinds",
            "Reply summaries for every quoted kind and thumbnail shape are stored and returned",
            not failures,
            "; ".join(failures) if failures else "all quoted kinds matched")

    def scenario_inbound_other_chat(self):
        quote = text_quote("RPL-OTHER-1", CONTACT_JID,
                           {"conversation": "RPL-16 status snippet"},
                           remote_jid=OTHER_CHAT_JID)
        status, _ = self.webhook(
            self.org_a, INSTANCE_A,
            reply_event(CONTACT_JID, "RPL-OTHER-CHAT-1", "RPL-16 other chat reply", quote))
        item = self.message_by_text(self.org_a, self.conv_a, "RPL-16 other chat reply")
        reply = item.get("reply") or {}
        ok = (
            status == 200
            and reply.get("state") == "other_chat"
            and reply.get("message_id") is None
            and reply.get("text") == "RPL-16 status snippet"
        )
        self.scenario("inbound-other-chat",
                      "Quoted message from another chat stays elsewhere and never links",
                      ok, "webhook=%s reply=%s" % (status, json.dumps(reply)))

    def scenario_inbound_late_link(self):
        quote = text_quote("RPL-LATE-ORIG-1", CONTACT_JID,
                           {"conversation": "RPL-16 late original"})
        status, _ = self.webhook(
            self.org_a, INSTANCE_A,
            reply_event(CONTACT_JID, "RPL-LATE-REPLY-1", "RPL-16 late reply", quote))
        early = self.message_by_text(self.org_a, self.conv_a, "RPL-16 late reply")
        early_reply = early.get("reply") or {}
        frames, stop = self.sse_collect(self.org_a, 10)
        time.sleep(1.0)
        self.webhook(self.org_a, INSTANCE_A,
                     plain_event(CONTACT_JID, "RPL-LATE-ORIG-1", "RPL-16 late original"))
        linked_message_id = ""
        deadline = time.time() + 20
        while time.time() < deadline:
            current = self.message_by_text(self.org_a, self.conv_a, "RPL-16 late reply")
            if (current.get("reply") or {}).get("message_id"):
                linked_message_id = current["reply"]["message_id"]
                linked = current
                break
            time.sleep(0.25)
        else:
            linked = early
        time.sleep(1.0)
        stop.set()
        original = self.message_by_text(self.org_a, self.conv_a, "RPL-16 late original")
        saw_event = any("message.updated" in frame and early["id"] in frame for frame in frames)
        ok = (
            status == 200
            and early_reply.get("state") == "missing"
            and early_reply.get("message_id") is None
            and linked_message_id == original["id"]
            and saw_event
        )
        self.scenario(
            "inbound-late-link",
            "A reply that arrives before the original links when the original arrives and "
            "publishes message.updated",
            ok,
            "early=%s linked=%s event=%s" % (early_reply.get("state"), linked_message_id, saw_event))

    def scenario_inbound_invalid(self):
        before = len(self.messages(self.org_a, self.conv_a))
        event = plain_event(CONTACT_JID, "RPL-INVALID-1", "RPL-16 invalid quote message")
        event["data"]["contextInfo"] = "not-an-object"
        status, _ = self.webhook(self.org_a, INSTANCE_A, event)
        item = self.message_by_text(self.org_a, self.conv_a, "RPL-16 invalid quote message")
        after = len(self.messages(self.org_a, self.conv_a))
        self.scenario("inbound-invalid",
                      "An invalid quote never stops the message from being stored",
                      status == 200 and after == before + 1 and item.get("reply") is None,
                      "webhook=%s messages %s->%s reply=%s"
                      % (status, before, after, item.get("reply")))

    def scenario_outbound_text_quote(self):
        status, payload = self.post_message(self.org_a, self.conv_a, {
            "text": "RPL-16 human text reply",
            "client_message_id": "rpl16-out-text",
            "reply_to_message_id": self.messages_a["original"],
        })
        record, snapshot = self.wait_record(
            lambda r: r["kind"] == "sendText"
            and self.record_text_contains(r, "RPL-16 human text reply"))
        quoted = record.get("quoted") or {}
        key = quoted.get("key") or {}
        message = quoted.get("message") or {}
        current = self.wait_message(
            self.org_a, self.conv_a,
            lambda item: item.get("text") == "RPL-16 human text reply"
            and (item.get("reply") or {}).get("delivery") == "sent")
        delivery = (current.get("reply") or {}).get("delivery")
        ok = (
            status == 201
            and record["quote_applied"] is True
            and key.get("id") == "RPL-ORIG-TXT-1"
            and key.get("remoteJid") == CONTACT_JID
            and key.get("participant") == CONTACT_JID
            and "fromMe" not in key and "fromMe" not in quoted
            and message.get("conversation") == "RPL-16 customer original text"
            and delivery == "sent"
        )
        self.scenario(
            "outbound-text-quote",
            "A human text reply reaches the simulator with a valid quote and marks delivery sent",
            ok,
            "status=%s quoted=%s delivery=%s" % (status, json.dumps(quoted), delivery))

    def scenario_outbound_file_quote(self):
        image_original = self.send_inbound_media(
            "imageMessage",
            {"mimetype": "image/jpeg", "caption": "RPL-16 quoted photo",
             "jpegThumbnail": THUMB_BASE64, "fileLength": "2048",
             "directPath": "/e2e/media", "url": "https://e2e.invalid/media"},
            "RPL-FILE-ORIG-ID")
        photo = (REPO_ROOT / "console" / "playwright" / "assets" / "tiny.jpg").read_bytes()
        status, payload = self.post_file(
            self.org_a, self.conv_a,
            [("caption", "RPL-16 human photo"), ("client_message_id", "rpl16-out-file"),
             ("reply_to_message_id", image_original["id"])],
            photo, filename="rpl16-photo.jpg")
        record, _snapshot = self.wait_record(
            lambda r: r["kind"] == "sendMedia" and r["fields"]
            and r["fields"].get("caption") == "RPL-16 human photo")
        fields = record.get("fields") or {}
        quoted = record.get("quoted") or {}
        message = quoted.get("message") or {}
        image = message.get("imageMessage") or {}
        current = self.wait_message(
            self.org_a, self.conv_a,
            lambda item: item.get("text") == "RPL-16 human photo"
            and (item.get("reply") or {}).get("delivery") == "sent")
        delivery = (current.get("reply") or {}).get("delivery")
        ok = (
            status == 201
            and record["quote_applied"] is True
            and fields.get("quoted[key][id]") == "RPL-FILE-ORIG-ID"
            and fields.get("quoted[key][remoteJid]") == CONTACT_JID
            and fields.get("quoted[key][participant]") == CONTACT_JID
            and not any("fromMe" in name for name in fields)
            and "quoted" not in fields
            and image.get("caption") == "RPL-16 quoted photo"
            and str(image.get("mimetype") or "").startswith("image/")
            and record["file"] is not None
            and delivery == "sent"
        )
        self.scenario(
            "outbound-file-quote",
            "A human file reply reaches the simulator as multipart with nested quoted fields "
            "and no fromMe",
            ok,
            "status=%s fields=%s quoted=%s delivery=%s"
            % (status, json.dumps(fields), json.dumps(quoted), delivery))

    def scenario_outbound_quote_kinds(self):
        media_messages = {
            "image": ("imageMessage", "imageMessage", {
                "mimetype": "image/jpeg", "caption": "RPL-16 quote image",
                "jpegThumbnail": THUMB_BASE64}),
            "video": ("videoMessage", "videoMessage", {
                "mimetype": "video/mp4", "caption": "RPL-16 quote video", "seconds": 18,
                "jpegThumbnail": THUMB_BASE64}),
            "gif": ("videoMessage", "videoMessage", {
                "mimetype": "video/mp4", "gifPlayback": True, "caption": "RPL-16 quote gif",
                "seconds": 2, "jpegThumbnail": THUMB_BASE64}),
            "sticker": ("stickerMessage", "stickerMessage", {
                "mimetype": "image/webp", "jpegThumbnail": THUMB_BASE64}),
            "voice": ("audioMessage", "audioMessage", {
                "mimetype": "audio/ogg; codecs=opus", "ptt": True, "seconds": 17}),
            "audio": ("audioMessage", "audioMessage", {
                "mimetype": "audio/mpeg", "ptt": False, "seconds": 42}),
            "document": ("documentMessage", "documentMessage", {
                "mimetype": "application/pdf", "caption": "RPL-16 quote document",
                "fileName": "rpl16-quote.pdf"}),
        }
        failures = []
        for kind, (message_type, _key, content) in media_messages.items():
            external_id = "RPL-KIND-ORIG-" + kind
            enriched = dict(content)
            enriched["directPath"] = "/e2e/media"
            enriched["url"] = "https://e2e.invalid/media"
            enriched["fileLength"] = "4096"
            try:
                target = self.send_inbound_media(message_type, enriched, external_id)
            except RuntimeError as error:
                failures.append("%s webhook=%s" % (kind, error))
                continue
            reply_text = "RPL-16 quote sent for " + kind
            status, _ = self.post_message(self.org_a, self.conv_a, {
                "text": reply_text,
                "client_message_id": "rpl16-quote-" + kind,
                "reply_to_message_id": target["id"],
            })
            if status != 201:
                failures.append("%s send=%s" % (kind, status))
                continue
            try:
                record, _snapshot = self.wait_record(
                    lambda r, reply_text=reply_text: r["kind"] == "sendText"
                    and self.record_text_contains(r, reply_text))
            except RuntimeError as error:
                failures.append("%s record=%s" % (kind, error))
                continue
            quoted = record.get("quoted") or {}
            inner = ((quoted.get("message") or {}).get(message_type)) or {}
            if not record.get("quote_applied"):
                failures.append("%s not applied" % kind)
            if "fromMe" in quoted or "fromMe" in (quoted.get("key") or {}):
                failures.append("%s fromMe" % kind)
            if not inner:
                failures.append("%s missing %s" % (kind, message_type))
        self.scenario(
            "outbound-quote-kinds",
            "Text replies quoting image, video, gif, sticker, voice, audio and document carry "
            "the matching quoted message payload",
            not failures,
            "; ".join(failures) if failures else "all seven kinds verified")

    def scenario_outbound_retry(self):
        http_call("POST", self.evo_url + "/__reply_evolution/fail_next",
                  body={"kind": "sendText", "status": 500, "count": 1})
        marker = "RPL-16 retry answer"
        status, _ = self.post_message(self.org_a, self.conv_a, {
            "text": marker,
            "client_message_id": "rpl16-out-retry",
            "reply_to_message_id": self.messages_a["original"],
        })
        record, snapshot = self.wait_record(
            lambda r: r["kind"] == "sendText" and self.record_text_contains(r, marker), timeout=30)
        attempts = [a for a in snapshot["rejected"] + snapshot["records"]
                    if a["kind"] == "sendText" and self.record_text_contains(a, marker)]
        attempts.sort(key=lambda a: a["sequence"])
        current = self.wait_message(
            self.org_a, self.conv_a,
            lambda item: item.get("text") == marker
            and (item.get("reply") or {}).get("delivery") == "sent")
        delivery = (current.get("reply") or {}).get("delivery")
        ok = (
            status == 201
            and len(attempts) >= 2
            and attempts[0]["status"] == 500
            and record["quote_applied"] is True
            and (record.get("quoted") or {}).get("key", {}).get("id") == "RPL-ORIG-TXT-1"
            and delivery == "sent"
        )
        self.scenario(
            "outbound-retry",
            "A transient failure retries and keeps the quote on the successful attempt",
            ok,
            "status=%s attempts=%s delivery=%s"
            % (status, [a["status"] for a in attempts], delivery))

    def scenario_outbound_skipped(self):
        marker = "RPL-16 fail-original"
        reply_text = "RPL-16 reply-after-failure"
        http_call("POST", self.evo_url + "/__reply_evolution/reject_text",
                  body={"marker": marker, "status": 400, "delay_ms": 800})
        first_status, first_payload = self.post_message(self.org_a, self.conv_a, {
            "text": marker,
            "client_message_id": "rpl16-fail-original",
        })
        original_id = ((first_payload.get("message") or {}).get("id"))
        second_status, second_payload = self.post_message(self.org_a, self.conv_a, {
            "text": reply_text,
            "client_message_id": "rpl16-fail-reply",
            "reply_to_message_id": original_id,
        })
        reply_id = ((second_payload.get("message") or {}).get("id"))
        record, snapshot = self.wait_record(
            lambda r: r["kind"] == "sendText"
            and self.record_text_contains(r, reply_text), timeout=30)
        rejected = [a for a in snapshot["rejected"]
                    if self.record_text_contains(a, marker)]
        current = self.wait_message(
            self.org_a, self.conv_a,
            lambda item: item.get("text") == reply_text
            and (item.get("reply") or {}).get("delivery") == "skipped")
        delivery = (current.get("reply") or {}).get("delivery")
        ok = (
            first_status == 201
            and second_status == 201
            and reply_id is not None
            and len(rejected) >= 1
            and record["quote_applied"] is False
            and "quoted" not in (record["json"] or {})
            and delivery == "skipped"
        )
        self.scenario(
            "outbound-skipped",
            "A failed quoted message sends the answer without a quote and marks delivery skipped",
            ok,
            "first=%s second=%s rejected=%s quoted=%s delivery=%s"
            % (first_status, second_status, len(rejected), record.get("quote_applied"), delivery))
        http_call("POST", self.evo_url + "/__reply_evolution/clear_rules", body={})

    def scenario_api_isolation_and_repeat(self):
        status, _ = self.webhook(
            self.org_a, INSTANCE_A,
            plain_event(SECOND_JID, "RPL-SECOND-1", "RPL-16 second conversation",
                        push_name="RPL-16 Second"))
        second_conv = self.find_conversation(self.org_a, SECOND_PHONE)
        second_message = self.message_by_text(self.org_a, second_conv, "RPL-16 second conversation")
        before = len(self.messages(self.org_a, self.conv_a))
        cross_status, cross_payload = self.post_message(self.org_a, self.conv_a, {
            "text": "RPL-16 cross conversation",
            "client_message_id": "rpl16-cross-conv",
            "reply_to_message_id": second_message["id"],
        })
        org_b_status, org_b_payload = self.post_message(self.org_b, self.conv_b, {
            "text": "RPL-16 cross org",
            "client_message_id": "rpl16-cross-org",
            "reply_to_message_id": self.messages_a["original"],
        })
        after = len(self.messages(self.org_a, self.conv_a))
        with_conv = self.require("GET", "/admin/v1/orgs/%s/conversations?external_peer=%s"
                                 % (self.org_a, CONTACT_PHONE), None, 200, "find conversation")
        conv_items = with_conv.get("items") or []
        conv_id = conv_items[0]["id"] if conv_items else self.conv_a
        repeat_body = {
            "text": "RPL-16 repeated answer",
            "client_message_id": "rpl16-repeat",
            "reply_to_message_id": self.messages_a["original"],
        }
        first_status, first_payload = self.post_message(self.org_a, conv_id, repeat_body)
        second_status, second_payload = self.post_message(self.org_a, conv_id, repeat_body)
        conflict_body = dict(repeat_body)
        conflict_body["reply_to_message_id"] = self.messages_a["linked_reply"]
        conflict_status, conflict_payload = self.post_message(self.org_a, conv_id, conflict_body)
        count = sum(1 for item in self.messages(self.org_a, conv_id)
                    if item.get("text") == "RPL-16 repeated answer")
        ok = (
            cross_status == 404
            and cross_payload.get("code") == "reply_target_not_found"
            and org_b_status == 404
            and org_b_payload.get("code") == "reply_target_not_found"
            and after == before
            and first_status == 201
            and second_status == 200
            and second_payload.get("repeated") is True
            and conflict_status == 409
            and conflict_payload.get("code") == "idempotency_conflict"
            and count == 1
        )
        self.scenario(
            "api-isolation-repeat",
            "Citing another conversation or organization answers 404 without writing, and the "
            "same client key does not duplicate or accepts another quote",
            ok,
            "cross=%s/%s org-b=%s/%s first=%s second=%s conflict=%s/%s count=%s"
            % (cross_status, cross_payload.get("code"), org_b_status, org_b_payload.get("code"),
               first_status, second_status, conflict_status, conflict_payload.get("code"), count))

    def scenario_backup(self):
        status, exported = self.api(
            "GET", "/admin/v1/orgs/%s/backup?with_conversations=true" % self.org_a)
        rows = (((exported or {}).get("tables") or {}).get("message_replies") or [])
        backup_file = self.workdir / "rpl16-backup.json"
        backup_file.write_text(json.dumps(exported), encoding="utf-8")
        restore_data = self.workdir / "restore-data"
        restore_data.mkdir(parents=True, exist_ok=True)
        restore_config = self.workdir / "restore.toml"
        write_config(restore_config, restore_data, self.restore_port,
                     self.restore_llm_port, self.restore_evo_port,
                     self.global_hash, False, "", "", "", "")
        env = dict(os.environ)
        env["POPH_CIPHER_KEY"] = CIPHER_KEY
        env["EVOLUTION_API_KEY"] = EVOLUTION_KEY
        env["RPL16_WEBHOOK_SECRET"] = WEBHOOK_SECRET
        env["RPL16_LLM_KEY"] = LLM_KEY
        proc = subprocess.run(
            [str(self.binary), "--config", str(restore_config), "--offline",
             "backup", "import", str(backup_file), "--json"],
            capture_output=True, text=True, timeout=120, env=env, cwd=str(self.workdir),
            check=False)
        restored_reply = {}
        restored_original = ""
        try:
            connection = sqlite3.connect(str(restore_data / "harness.db"))
            row = connection.execute(
                "SELECT r.kind, r.text, r.quoted_message_id, m.text "
                "FROM message_replies r JOIN messages m ON m.id = r.message_id "
                "WHERE m.text = ?", ("RPL-16 human text reply",)).fetchone()
            if row is not None:
                restored_reply = {"kind": row[0], "text": row[1],
                                  "quoted_message_id": row[2], "message": row[3]}
            original = connection.execute(
                "SELECT id FROM messages WHERE text = ?",
                ("RPL-16 customer original text",)).fetchone()
            restored_original = original[0] if original else ""
            connection.close()
        except sqlite3.Error as error:
            restored_reply = {"error": str(error)}
        ok = (
            status == 200
            and len(rows) > 0
            and proc.returncode == 0
            and restored_reply.get("text") == "RPL-16 customer original text"
            and restored_reply.get("kind") == "text"
            and bool(restored_reply.get("quoted_message_id"))
            and restored_reply.get("quoted_message_id") == restored_original
        )
        self.scenario(
            "backup-preserves-replies",
            "Backup export and CLI import preserve replies and their linked originals",
            ok,
            "export=%s reply_rows=%s import_rc=%s restored=%s stderr=%s"
            % (status, len(rows), proc.returncode, json.dumps(restored_reply)[:300],
               proc.stderr[-200:]))


    def run(self):
        started = time.time()
        self.out_dir.mkdir(parents=True, exist_ok=True)
        try:
            commit = subprocess.run(
                ["git", "-C", str(REPO_ROOT), "rev-parse", "HEAD"],
                capture_output=True, text=True, timeout=30).stdout.strip() or "unknown"
        except Exception:
            commit = "unknown"
        harness_port = pick_port(18785)
        evolution_port = pick_port(18786, taken={harness_port})
        llm_port = pick_port(18787, taken={harness_port, evolution_port})
        self.base_url = "http://127.0.0.1:%d" % harness_port
        self.evo_url = "http://127.0.0.1:%d" % evolution_port
        self.llm_url = "http://127.0.0.1:%d" % llm_port
        self.restore_port = pick_port(18788, taken={harness_port, evolution_port, llm_port})
        self.restore_evo_port = pick_port(18789, taken={harness_port, evolution_port, llm_port,
                                                        self.restore_port})
        self.restore_llm_port = pick_port(18790, taken={harness_port, evolution_port, llm_port,
                                                        self.restore_port, self.restore_evo_port})
        fatal = ""
        try:
            self.evo_server = start_server(make_evolution_handler(self.store), evolution_port)
            self.llm_server = start_server(make_llm_handler(), llm_port)
            global_hash = self.setup_identity()
            self.global_hash = global_hash
            env = dict(os.environ)
            env["POPH_CIPHER_KEY"] = CIPHER_KEY
            env["EVOLUTION_API_KEY"] = EVOLUTION_KEY
            env["RPL16_WEBHOOK_SECRET"] = WEBHOOK_SECRET
            env["RPL16_LLM_KEY"] = LLM_KEY
            data_dir = self.workdir / "data"
            data_dir.mkdir(parents=True, exist_ok=True)
            config_path = self.workdir / "poph.toml"
            write_config(config_path, data_dir, harness_port, llm_port, evolution_port,
                         global_hash, False, "", "", "", "")
            self.harness = Harness(self.binary, config_path, self.workdir, self.base_url, env)
            self.harness.start()
            self.seed_phase1()
            self.harness.stop()
            write_config(config_path, data_dir, harness_port, llm_port, evolution_port,
                         global_hash, True, self.org_a, self.integration_a,
                         self.org_b, self.integration_b)
            self.harness.start()
            self.scenario("seed", "Temporary Harness seeded with two organizations and channels",
                          True, "orgs, integrations and containers created")
            self.scenario_simulator_rules()
            self.seed_conversations()
            self.scenario_inbound_linked()
            self.scenario_inbound_kinds()
            self.scenario_inbound_other_chat()
            self.scenario_inbound_late_link()
            self.scenario_inbound_invalid()
            self.scenario_outbound_text_quote()
            self.scenario_outbound_quote_kinds()
            self.scenario_outbound_file_quote()
            self.scenario_outbound_retry()
            self.scenario_outbound_skipped()
            self.scenario_api_isolation_and_repeat()
            self.scenario_backup()
        except Exception:
            fatal = traceback.format_exc()
            tail = fatal.splitlines()[-1] if fatal.splitlines() else "unknown"
            self.scenario("fatal", "Simulation aborted", False, tail[:700])
        finally:
            if self.harness is not None:
                self.harness.stop()
            for server in (self.evo_server, self.llm_server):
                if server is not None:
                    server.shutdown()
        snapshot = self.store.snapshot()
        all_pass = all(entry["pass"] for entry in self.scenarios) and not fatal
        report = {
            "binary": str(self.binary),
            "commit": commit,
            "base_url": self.base_url,
            "evolution_url": self.evo_url,
            "duration_seconds": round(time.time() - started, 1),
            "fatal": fatal[-3000:] if fatal else "",
            "scenarios": self.scenarios,
            "simulator": {
                "records": len(snapshot["records"]),
                "rejected": len(snapshot["rejected"]),
            },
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
            "report": str(report_path),
        }, ensure_ascii=False))
        shutil.rmtree(self.workdir, ignore_errors=True)
        return 0 if all_pass else 1


def main():
    parser = argparse.ArgumentParser(description="RPL-16 isolated reply simulation proof")
    parser.add_argument("--binary", required=True, help="path to the poph binary built from this worktree")
    parser.add_argument("--out", required=True, help="output directory for report.json and logs")
    args = parser.parse_args()
    proof = Proof(args.binary, args.out)
    return proof.run()


if __name__ == "__main__":
    sys.exit(main())
