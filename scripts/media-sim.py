#!/usr/bin/env python3
import argparse
import base64
import hashlib
import hmac
import json
import os
import random
import re
import secrets
import shutil
import signal
import socket
import sqlite3
import struct
import subprocess
import sys
import tempfile
import threading
import time
import traceback
import urllib.error
import urllib.parse
import urllib.request
import xml.etree.ElementTree as ET
import zlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

LABEL = "SIMULATED"
DEFAULT_LIMIT = 20_971_520
TEST_BUCKET = "pop-harness-media-test"
SECRET_HEADER = "X-Evolution-Webhook-Secret"
ISSUER = "https://auth.arq07.test"
AUDIENCE = "arq07-harness"
TENANT_A = "arq07-org-a"
TENANT_B = "arq07-org-b"
INSTANCE_A = "arq07-a"
INSTANCE_B = "arq07-b"
ACCOUNT_PHONE = "5511000000000"
CONTACT_PEER = "5511000000001"
CONTACT_JID = CONTACT_PEER + "@s.whatsapp.net"
ORG_B_PEER = "5511000000000"
ORG_B_JID = ORG_B_PEER + "@s.whatsapp.net"
WEBHOOK_SECRET_A = "arq07-webhook-secret-a"
WEBHOOK_SECRET_B = "arq07-webhook-secret-b"
EVOLUTION_KEY = "arq07-evolution-key"
LLM_KEY = "arq07-llm-key"
CIPHER_KEY = "arq07-throwaway-cipher-key"
S3_NAMES = [
    "POPH_TEST_S3_ENDPOINT",
    "POPH_TEST_S3_REGION",
    "POPH_TEST_S3_BUCKET",
    "POPH_TEST_S3_ACCESS_KEY",
    "POPH_TEST_S3_SECRET_KEY",
]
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
  const jwks = { keys: [{ kty: "OKP", crv: "Ed25519", x: pub.x, kid: "arq07-key-1", use: "sig", alg: "EdDSA" }] };
  writeFileSync(process.argv[3], JSON.stringify(jwks));
} else if (mode === "sign") {
  const pem = readFileSync(process.argv[3], "utf8");
  const claims = JSON.parse(process.argv[4]);
  const key = createPrivateKey(pem);
  const enc = (value) => Buffer.from(JSON.stringify(value)).toString("base64url");
  const head = enc({ alg: "EdDSA", typ: "JWT", kid: "arq07-key-1" });
  const body = enc(claims);
  const input = head + "." + body;
  const sig = sign(null, Buffer.from(input), key).toString("base64url");
  process.stdout.write(input + "." + sig);
}
"""
HISTORY_FILE = "[The customer sent a file, which the system cannot open]"
HISTORY_TOO_LARGE = "[The customer sent a file that is above the size limit, which the system cannot open]"
HISTORY_UNAVAILABLE = "[The customer sent a file that could not be downloaded, which the system cannot open]"


class Counter:
    def __init__(self):
        self.lock = threading.Lock()
        self.llm_requests = 0
        self.send_media = []
        self.send_text = 0
        self.download_calls = []
        self.find_messages = 0

    def note_llm(self):
        with self.lock:
            self.llm_requests += 1

    def snapshot(self):
        with self.lock:
            return {
                "llm_requests": self.llm_requests,
                "send_media": list(self.send_media),
                "send_text": self.send_text,
                "download_calls": list(self.download_calls),
                "find_messages": self.find_messages,
            }


def json_response(handler, status, payload):
    raw = json.dumps(payload).encode()
    handler.send_response(status)
    handler.send_header("Content-Type", "application/json")
    handler.send_header("Content-Length", str(len(raw)))
    handler.send_header("Connection", "close")
    handler.end_headers()
    handler.wfile.write(raw)
    handler.close_connection = True


def read_json(handler):
    size = int(handler.headers.get("Content-Length") or 0)
    raw = handler.rfile.read(size) if size > 0 else b"{}"
    try:
        return json.loads(raw or b"{}")
    except ValueError:
        return {}


def request_path(handler):
    return urllib.parse.urlsplit(handler.path).path


def evolution_api_key(handler):
    value = handler.headers.get("apikey")
    if value is None:
        value = handler.headers.get("apiKey")
    return (value or "").strip()


def make_evolution_handler(counter, fixtures):
    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, fmt, *args):
            pass

        def do_GET(self):
            path = request_path(self)
            if evolution_api_key(self) != EVOLUTION_KEY:
                json_response(self, 401, {"message": "unauthorized"})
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
            json_response(self, 200, {})

        def do_POST(self):
            path = request_path(self)
            if evolution_api_key(self) != EVOLUTION_KEY:
                json_response(self, 401, {"message": "unauthorized"})
                return
            body = read_json(self)
            parts = [part for part in path.split("/") if part]
            if len(parts) >= 3 and parts[0] == "message" and parts[1] == "sendMedia":
                media = body.get("media") or ""
                try:
                    raw = base64.b64decode(media.encode(), validate=False)
                except Exception:
                    raw = b""
                with counter.lock:
                    counter.send_media.append({
                        "instance": parts[2],
                        "mediatype": body.get("mediatype"),
                        "mimetype": body.get("mimetype"),
                        "caption": body.get("caption"),
                        "size": len(raw),
                        "sha256": hashlib.sha256(raw).hexdigest(),
                    })
                    sequence = len(counter.send_media)
                json_response(self, 201, {
                    "key": {"id": "out-media-%d" % sequence, "remoteJid": body.get("number"), "fromMe": True},
                    "messageTimestamp": int(time.time()),
                    "messageType": body.get("mediatype"),
                    "status": "sent",
                })
                return
            if len(parts) >= 3 and parts[0] == "message" and parts[1] == "sendText":
                with counter.lock:
                    counter.send_text += 1
                    sequence = counter.send_text
                json_response(self, 201, {
                    "key": {"id": "out-text-%d" % sequence, "remoteJid": body.get("number"), "fromMe": True},
                    "messageTimestamp": int(time.time()),
                    "status": "sent",
                })
                return
            if len(parts) >= 3 and parts[0] == "chat" and parts[1] == "getBase64FromMediaMessage":
                message = body.get("message") or {}
                key = message.get("key") or {}
                message_id = key.get("id") or ""
                fixture = fixtures.get(message_id)
                with counter.lock:
                    counter.download_calls.append(message_id)
                if fixture is None:
                    json_response(self, 404, {"status": 404, "error": "Not Found", "message": "Message not found"})
                    return
                status = int(fixture.get("status", 201))
                if fixture.get("mode") == "status":
                    json_response(self, status, fixture.get("body") or {})
                    return
                try:
                    raw = Path(fixture["path"]).read_bytes()
                except OSError:
                    json_response(self, 500, {"message": "fixture unavailable"})
                    return
                payload = {
                    "mediaType": "imageMessage" if fixture["mime"].startswith("image/") else "documentMessage",
                    "fileName": fixture.get("name") or "file",
                    "mimetype": fixture["mime"],
                    "size": {"fileLength": len(raw)},
                    "base64": base64.b64encode(raw).decode(),
                    "buffer": None,
                }
                json_response(self, status, payload)
                return
            if len(parts) >= 3 and parts[0] == "chat" and parts[1] == "findMessages":
                with counter.lock:
                    counter.find_messages += 1
                json_response(self, 200, {"messages": {"total": 0, "pages": 1, "currentPage": 1, "records": []}})
                return
            if path.startswith("/webhook") or path.startswith("/settings") or path.startswith("/instance") or path.startswith("/chat/"):
                json_response(self, 201, {})
                return
            json_response(self, 200, {})

        def do_DELETE(self):
            json_response(self, 200, {})

    return Handler


class TrackingServer(ThreadingHTTPServer):
    allow_reuse_address = True
    daemon_threads = True

    def __init__(self, address, handler):
        super().__init__(address, handler)
        self.tracked = set()
        self.tracked_lock = threading.Lock()

    def process_request(self, request, client_address):
        with self.tracked_lock:
            self.tracked.add(request)
        super().process_request(request, client_address)

    def shutdown_request(self, request):
        with self.tracked_lock:
            self.tracked.discard(request)
        super().shutdown_request(request)

    def close_connections(self):
        with self.tracked_lock:
            sockets = list(self.tracked)
            self.tracked.clear()
        for item in sockets:
            try:
                item.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass
            try:
                item.close()
            except OSError:
                pass


class Server:
    def __init__(self, port, handler_factory):
        self.port = port
        self.handler_factory = handler_factory
        self.server = None
        self.thread = None

    def start(self):
        server = TrackingServer(("127.0.0.1", self.port), self.handler_factory())
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        self.server = server
        self.thread = thread

    def stop(self):
        server = self.server
        thread = self.thread
        self.server = None
        self.thread = None
        if server is None:
            return
        server.close_connections()
        server.shutdown()
        server.server_close()
        if thread is not None:
            thread.join(timeout=5)


class ToggleProxy:
    def __init__(self, upstream_host, upstream_port):
        self.upstream_host = upstream_host
        self.upstream_port = upstream_port
        self.port = pick_port(18997)
        self.listener = None
        self.thread = None
        self.lock = threading.Lock()
        self.up = True
        self.stopping = False
        self.pairs = set()

    def start(self):
        listener = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        listener.bind(("127.0.0.1", self.port))
        listener.listen(128)
        listener.settimeout(0.2)
        self.listener = listener
        self.thread = threading.Thread(target=self.accept_loop, daemon=True)
        self.thread.start()

    def set_up(self, value):
        with self.lock:
            self.up = bool(value)
            pairs = list(self.pairs)
        if not value:
            for client, upstream in pairs:
                self.close_socket(client)
                self.close_socket(upstream)

    def close_socket(self, item):
        try:
            item.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass
        try:
            item.close()
        except OSError:
            pass

    def accept_loop(self):
        while not self.stopping:
            try:
                client, _ = self.listener.accept()
            except socket.timeout:
                continue
            except OSError:
                break
            with self.lock:
                allowed = self.up and not self.stopping
            if not allowed:
                self.close_socket(client)
                continue
            try:
                upstream = socket.create_connection((self.upstream_host, self.upstream_port), timeout=10)
                upstream.settimeout(None)
            except OSError:
                self.close_socket(client)
                continue
            pair = (client, upstream)
            with self.lock:
                self.pairs.add(pair)
            threading.Thread(target=self.pump, args=(client, upstream, pair), daemon=True).start()
            threading.Thread(target=self.pump, args=(upstream, client, pair), daemon=True).start()

    def pump(self, source, target, pair):
        try:
            while True:
                chunk = source.recv(65536)
                if not chunk:
                    break
                target.sendall(chunk)
        except OSError:
            pass
        finally:
            self.close_socket(source)
            self.close_pair(pair)

    def close_pair(self, pair):
        with self.lock:
            if pair in self.pairs:
                self.pairs.discard(pair)
                close = True
            else:
                close = False
        if close:
            for item in pair:
                self.close_socket(item)

    def close(self):
        self.stopping = True
        with self.lock:
            pairs = list(self.pairs)
            self.pairs.clear()
        for pair in pairs:
            for item in pair:
                self.close_socket(item)
        if self.listener is not None:
            try:
                self.listener.close()
            except OSError:
                pass
        if self.thread is not None:
            self.thread.join(timeout=5)


def make_llm_handler(counter, sim):
    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, fmt, *args):
            pass

        def do_GET(self):
            path = request_path(self)
            if path == "/__arq07/state":
                json_response(self, 200, sim.state_json())
                return
            if path == "/__arq07/health":
                json_response(self, 200, {"ok": True})
                return
            json_response(self, 404, {"error": "not found"})

        def do_POST(self):
            path = request_path(self)
            if path.startswith("/__arq07/"):
                body = read_json(self)
                try:
                    payload, status = sim.control(path, body)
                except Exception as error:
                    json_response(self, 500, {"error": str(error)[:400]})
                    return
                json_response(self, status, payload)
                return
            read_json(self)
            counter.note_llm()
            payload = (
                'data: {"choices":[{"delta":{"content":"ARQ-07 simulated reply."}}]}\n\n'
                'data: {"choices":[{"delta":{},"finish_reason":"stop"}],'
                '"usage":{"prompt_tokens":10,"completion_tokens":4,"total_tokens":14}}\n\n'
                "data: [DONE]\n\n"
            ).encode()
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Content-Length", str(len(payload)))
            self.send_header("Connection", "close")
            self.end_headers()
            self.wfile.write(payload)
            self.close_connection = True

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


def toml_str(value):
    return json.dumps(str(value), ensure_ascii=False)


def png_chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)


def make_png(seed, width=96, height=96):
    rng = random.Random(seed)
    raw = bytearray()
    for _ in range(height):
        raw.append(0)
        for _ in range(width):
            raw.extend((rng.randrange(256), rng.randrange(256), rng.randrange(256)))
    header = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + png_chunk(b"IHDR", header)
        + png_chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        + png_chunk(b"IEND", b"")
    )


def pdf_document(content):
    objects = [
        b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n",
        b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n",
        b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>\nendobj\n",
        b"4 0 obj\n<< /Length " + str(len(content)).encode() + b" >>\nstream\n" + content + b"\nendstream\nendobj\n",
        b"5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n",
    ]
    out = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
    offsets = []
    for item in objects:
        offsets.append(len(out))
        out.extend(item)
    xref = len(out)
    out.extend(b"xref\n0 6\n0000000000 65535 f \n")
    for offset in offsets:
        out.extend(("%010d 00000 n \n" % offset).encode())
    out.extend(
        b"trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n"
        + str(xref).encode()
        + b"\n%%EOF\n"
    )
    return bytes(out)


def pdf_content(size, marker):
    text = b"BT /F1 12 Tf 72 720 Td (" + marker.encode() + b") Tj ET\n"
    line = b"% " + b"A" * 76 + b"\n"
    if size < len(text):
        return text[:size]
    body = text + line * ((size - len(text)) // len(line))
    body += b" " * (size - len(body))
    return body


def exact_pdf(target, marker):
    content_size = max(1024, target // 4)
    for _ in range(40):
        data = pdf_document(pdf_content(content_size, marker))
        difference = target - len(data)
        if difference == 0:
            return data
        content_size += difference
        if content_size < 128:
            raise RuntimeError("cannot build a PDF of %d bytes" % target)
    raise RuntimeError("cannot build a PDF of %d bytes" % target)


def load_s3_environment(path_value):
    values = {}
    for name in S3_NAMES:
        value = os.environ.get(name)
        if value:
            values[name] = value.strip()
    if len(values) != len(S3_NAMES) and path_value:
        path = Path(path_value)
        if not path.is_file():
            raise RuntimeError("the S3 environment file does not exist")
        for line in path.read_text(encoding="utf-8").splitlines():
            entry = line.strip()
            if not entry or entry.startswith("#"):
                continue
            name, separator, value = entry.partition("=")
            if separator and name.strip() in S3_NAMES and value.strip():
                values[name.strip()] = value.strip()
    missing = [name for name in S3_NAMES if not values.get(name)]
    if missing:
        raise RuntimeError("set the MinIO test variables: " + ", ".join(missing))
    return {name: values[name] for name in S3_NAMES}


class S3Client:
    def __init__(self, endpoint, region, bucket, access_key, secret_key):
        parsed = urllib.parse.urlsplit(endpoint.strip())
        if parsed.scheme not in ("http", "https") or not parsed.hostname:
            raise RuntimeError("invalid S3 endpoint")
        default_port = 443 if parsed.scheme == "https" else 80
        self.scheme = parsed.scheme
        self.host = parsed.hostname
        self.port = parsed.port or default_port
        self.host_header = self.host if self.port == default_port else "%s:%d" % (self.host, self.port)
        self.region = region
        self.bucket = bucket
        self.access_key = access_key
        self.secret_key = secret_key

    def signing_key(self, date):
        key = ("AWS4" + self.secret_key).encode()
        for part in (date, self.region, "s3", "aws4_request"):
            key = hmac.new(key, part.encode(), hashlib.sha256).digest()
        return key

    def request(self, method, path, query=None, body=b"", timeout=30):
        query = query or {}
        canonical_query = "&".join(
            "%s=%s" % (urllib.parse.quote(str(key), safe="-_.~"), urllib.parse.quote(str(value), safe="-_.~"))
            for key, value in sorted(query.items())
        )
        canonical_uri = "/" + urllib.parse.quote(self.bucket, safe="-_.~") + path
        now = time.gmtime()
        date = time.strftime("%Y%m%d", now)
        stamp = time.strftime("%Y%m%dT%H%M%SZ", now)
        payload_hash = hashlib.sha256(body).hexdigest()
        canonical_headers = "host:%s\nx-amz-content-sha256:%s\nx-amz-date:%s\n" % (
            self.host_header,
            payload_hash,
            stamp,
        )
        signed_headers = "host;x-amz-content-sha256;x-amz-date"
        canonical_request = "\n".join([
            method,
            canonical_uri,
            canonical_query,
            canonical_headers,
            signed_headers,
            payload_hash,
        ])
        scope = "%s/%s/s3/aws4_request" % (date, self.region)
        string_to_sign = "\n".join([
            "AWS4-HMAC-SHA256",
            stamp,
            scope,
            hashlib.sha256(canonical_request.encode()).hexdigest(),
        ])
        signature = hmac.new(self.signing_key(date), string_to_sign.encode(), hashlib.sha256).hexdigest()
        authorization = (
            "AWS4-HMAC-SHA256 Credential=%s/%s, SignedHeaders=%s, Signature=%s"
            % (self.access_key, scope, signed_headers, signature)
        )
        url = "%s://%s%s" % (self.scheme, self.host_header, canonical_uri)
        if canonical_query:
            url += "?" + canonical_query
        headers = {
            "Host": self.host_header,
            "x-amz-content-sha256": payload_hash,
            "x-amz-date": stamp,
            "Authorization": authorization,
        }
        request = urllib.request.Request(url, data=body if body else None, headers=headers, method=method)
        try:
            with urllib.request.urlopen(request, timeout=timeout) as response:
                return response.status, response.read()
        except urllib.error.HTTPError as error:
            return error.code, error.read()

    def list_prefix(self, prefix):
        keys = []
        continuation = None
        for _ in range(1000):
            query = {"list-type": "2", "prefix": prefix}
            if continuation:
                query["continuation-token"] = continuation
            status, raw = self.request("GET", "", query=query)
            if status != 200:
                raise RuntimeError("the test bucket listing answered %s" % status)
            root = ET.fromstring(raw)
            namespace = ""
            if root.tag.startswith("{"):
                namespace = root.tag.split("}")[0] + "}"
            for item in root.findall(namespace + "Contents") or []:
                key = item.findtext(namespace + "Key") or ""
                size = item.findtext(namespace + "Size") or "0"
                modified = item.findtext(namespace + "LastModified") or ""
                keys.append({"key": key, "size": int(size), "last_modified": modified})
            truncated = (root.findtext(namespace + "IsTruncated") or "false").lower() == "true"
            continuation = root.findtext(namespace + "NextContinuationToken")
            if not truncated or not continuation:
                break
        return keys

    def head(self, key):
        path = "/" + urllib.parse.quote(key, safe="/-_.~")
        status, _ = self.request("HEAD", path)
        if status == 200:
            return True
        if status == 404:
            return False
        raise RuntimeError("the test bucket HEAD answered %s" % status)

    def delete(self, key):
        path = "/" + urllib.parse.quote(key, safe="/-_.~")
        status, _ = self.request("DELETE", path)
        if status not in (200, 204, 404):
            raise RuntimeError("the test bucket DELETE answered %s" % status)


class Harness:
    def __init__(self, binary, extractor, config_path, workdir, base_url, env):
        self.binary = binary
        self.extractor = extractor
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
        log.close()
        deadline = time.time() + 120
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
                proc.wait(timeout=15)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait(timeout=15)

    def restart(self):
        self.stop()
        self.start()


def write_config(path, data_dir, harness_port, llm_port, evolution_port, global_hash, jwks_path, with_evolution, org_a, integration_a, org_b, integration_b, media):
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
    lines.append('key_env = "ARQ07_LLM_KEY"')
    lines.append("model_turn_refusal = false")
    lines.append('model = "arq07-fake-model"')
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
    lines.append("[media]")
    lines.append("max_file_bytes = %d" % media["max_file_bytes"])
    lines.append('backend = "s3"')
    lines.append("")
    lines.append("[media.s3]")
    lines.append("endpoint = " + toml_str(media["endpoint"]))
    lines.append("region = " + toml_str(media["region"]))
    lines.append("bucket = " + toml_str(media["bucket"]))
    lines.append("prefix = " + toml_str(media["prefix"]))
    lines.append("path_style = true")
    lines.append('access_key_env = "POPH_MEDIA_S3_ACCESS_KEY"')
    lines.append('secret_key_env = "POPH_MEDIA_S3_SECRET_KEY"')
    lines.append("")
    lines.append("[admin]")
    lines.append("global_tokens = [")
    lines.append('  { label = "arq07-sim", hash = ' + toml_str(global_hash) + " },")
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
        lines.append('secret_env = "ARQ07_WEBHOOK_SECRET_A"')
        lines.append("")
        lines.append("[[evolution.instances]]")
        lines.append("org_id = " + toml_str(org_b))
        lines.append("instance = " + toml_str(INSTANCE_B))
        lines.append("integration_id = " + toml_str(integration_b))
        lines.append('secret_env = "ARQ07_WEBHOOK_SECRET_B"')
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
        "sid": "sid-arq07-" + subject,
        "jti": "jti-arq07-" + subject + "-" + str(now),
        "iat": now,
        "nbf": now - 30,
        "exp": now + 3600,
    }
    proc = subprocess.run(
        ["node", str(tool_path), "sign", str(key_path), json.dumps(claims)],
        capture_output=True,
        text=True,
        timeout=30,
        check=False,
    )
    if proc.returncode != 0 or not proc.stdout.strip():
        raise RuntimeError("jwt mint failed for %s: %s" % (subject, proc.stderr[:300]))
    return proc.stdout.strip()


def text_event(jid, external_id, text, instance=INSTANCE_A, push_name=None):
    data = {
        "key": {"id": external_id, "remoteJid": jid, "fromMe": False},
        "messageType": "conversation",
        "message": {"conversation": text},
        "messageTimestamp": int(time.time()),
    }
    if push_name:
        data["pushName"] = push_name
    return {"event": "messages.upsert", "instance": instance, "data": data}


class Sim:
    def __init__(self, binary, out_dir, extractor=None, s3_env_file=None):
        self.binary = Path(binary).resolve()
        self.out_dir = Path(out_dir).resolve()
        self.requested_extractor = Path(extractor).resolve() if extractor else None
        self.s3_env_file = s3_env_file
        self.scenarios = []
        self.counter = Counter()
        self.fixtures = {}
        self.harness = None
        self.evolution = None
        self.llm = None
        self.proxy = None
        self.s3 = None
        self.s3_values = {}
        self.workdir = Path(tempfile.mkdtemp(prefix="arq07-"))
        self.ports = {}
        self.base_url = ""
        self.evo_url = ""
        self.llm_url = ""
        self.tokens = {}
        self.global_token = ""
        self.global_hash = ""
        self.org_a = ""
        self.org_b = ""
        self.ids = {}
        self.media = {}
        self.browser_report = {}
        self.browser_code = None
        self.staging_dir = None
        self.binary_sha256 = ""
        self.extractor_sha256 = ""
        self.fixture_values = {}
        self.api_response_path = self.workdir / "api-responses.jsonl"
        self.started_at = 0.0
        self.base_commit = ""
        self.head_commit = ""
        self.git_branch = ""

    def scenario(self, sid, name, passed, detail):
        self.scenarios.append({"id": sid, "name": name, "pass": bool(passed), "detail": str(detail)[:800]})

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

    def git_value(self, *arguments):
        try:
            return subprocess.run(
                ["git", "-C", str(REPO_ROOT)] + list(arguments),
                capture_output=True,
                text=True,
                timeout=30,
                check=False,
            ).stdout.strip()
        except Exception:
            return ""

    def setup_identity(self):
        node_tool = self.workdir / "jwt-tool.mjs"
        node_tool.write_text(JWT_TOOL_SOURCE, encoding="utf-8")
        jwks_path = self.workdir / "jwks.json"
        key_path = self.workdir / "signing-key.pem"
        proc = subprocess.run(["node", str(node_tool), "gen", str(jwks_path), str(key_path)], capture_output=True, text=True, timeout=60, check=False)
        if proc.returncode != 0:
            raise RuntimeError("signing key generation failed: %s" % proc.stderr[:300])
        proc = subprocess.run([str(self.binary), "token", "global", "--label", "arq07-sim", "--json"], capture_output=True, text=True, timeout=60, check=False)
        if proc.returncode != 0:
            raise RuntimeError("global token generation failed: %s" % proc.stderr[:300])
        issued = json.loads(proc.stdout)
        self.global_token = next(value for key, value in issued.items() if key.endswith("do_token"))
        self.global_hash = issued["hash"]
        return jwks_path, key_path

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

    def phase1_seed(self):
        glob = self.global_token
        org_a = self.require("POST", "/admin/v1/orgs", glob, {"name": "ARQ-07 Org A", "slug": "arq07-org-a", "external_tenant_id": TENANT_A}, 201, "create org A")["id"]
        org_b = self.require("POST", "/admin/v1/orgs", glob, {"name": "ARQ-07 Org B", "slug": "arq07-org-b", "external_tenant_id": TENANT_B}, 201, "create org B")["id"]
        self.org_a = org_a
        self.org_b = org_b
        support = self.require("POST", "/admin/v1/orgs/%s/departments" % org_a, glob, {"name": "Support"}, 201, "create support department")["id"]
        sales = self.require("POST", "/admin/v1/orgs/%s/departments" % org_a, glob, {"name": "Sales"}, 201, "create sales department")["id"]
        self.require("POST", "/admin/v1/orgs/%s/departments" % org_b, glob, {"name": "Support"}, 201, "create org B department")
        agent_a = self.require("POST", "/admin/v1/orgs/%s/agents" % org_a, glob, {"name": "ARQ-07 Agent", "slug": "arq07-agent", "department": support}, 201, "create agent A")["id"]
        agent_b = self.require("POST", "/admin/v1/orgs/%s/agents" % org_b, glob, {"name": "ARQ-07 Agent B", "slug": "arq07-agent-b"}, 201, "create agent B")["id"]
        integration_a = self.require("POST", "/admin/v1/orgs/%s/agents/%s/integrations" % (org_a, agent_a), glob, {"kind": "whatsapp", "config_json": {"evolution_instance_name": INSTANCE_A}}, 201, "create integration A")["id"]
        integration_b = self.require("POST", "/admin/v1/orgs/%s/agents/%s/integrations" % (org_b, agent_b), glob, {"kind": "whatsapp", "config_json": {"evolution_instance_name": INSTANCE_B}}, 201, "create integration B")["id"]
        self.require("PUT", "/admin/v1/orgs/%s/departments/%s/members" % (org_a, support), glob, {"actor_ids": ["user:op1", "user:op2"]}, 200, "support members")
        self.require("PUT", "/admin/v1/orgs/%s/departments/%s/members" % (org_a, sales), glob, {"actor_ids": ["user:foreign-op"]}, 200, "sales members")
        self.ids.update({
            "support_department": support,
            "sales_department": sales,
            "agent_a": agent_a,
            "agent_b": agent_b,
            "integration_a": integration_a,
            "integration_b": integration_b,
        })

    def write_harness_config(self, phase, jwks_path):
        if phase == 1:
            media = dict(self.media)
            media["max_file_bytes"] = DEFAULT_LIMIT
            write_config(
                self.workdir / "poph.toml",
                str(self.workdir / "data"),
                self.ports["harness"],
                self.ports["llm"],
                self.ports["evolution"],
                self.global_hash,
                str(jwks_path),
                False,
                "",
                "",
                "",
                "",
                media,
            )
        else:
            write_config(
                self.workdir / "poph.toml",
                str(self.workdir / "data"),
                self.ports["harness"],
                self.ports["llm"],
                self.ports["evolution"],
                self.global_hash,
                str(jwks_path),
                True,
                self.org_a,
                self.ids["integration_a"],
                self.org_b,
                self.ids["integration_b"],
                self.media,
            )

    def find_conversation(self, org, peer, token):
        payload = self.require("GET", "/admin/v1/orgs/%s/conversations?external_peer=%s&limit=100" % (org, peer), token, None, 200, "find conversation")
        for item in payload.get("items") or []:
            if item.get("external_peer") == peer:
                return item["id"]
        raise RuntimeError("conversation for the seeded contact was not found")

    def internal_ids(self, conversation, token):
        payload = self.require("GET", "/admin/v1/orgs/%s/internal-conversations/%s/messages?limit=100" % (self.org_a, conversation), token, None, 200, "list internal messages")
        return [item.get("id") for item in payload.get("items") or []]

    def phase2_seed(self):
        op1 = self.tokens["operator1"]["jwt"]
        op2_actor = self.tokens["operator2"]["actor_id"]
        internal = self.require("POST", "/admin/v1/orgs/%s/internal-conversations" % self.org_a, op1, {"title": "ARQ-07 simulated internal", "participant_ids": [op2_actor]}, 201, "create internal conversation")
        private = self.require("POST", "/admin/v1/orgs/%s/internal-conversations" % self.org_a, op1, {"title": "ARQ-07 simulated private", "participant_ids": []}, 201, "create private internal conversation")
        self.require("POST", "/admin/v1/orgs/%s/internal-conversations/%s/messages" % (self.org_a, private["id"]), op1, {"text": "ARQ-07 simulated private message"}, 201, "post private internal message")
        status, payload = self.webhook(self.org_a, INSTANCE_A, text_event(CONTACT_JID, "ARQ07-SEED-CONTACT", "ARQ-07 simulated contact seed", push_name="ARQ-07 Contact"), WEBHOOK_SECRET_A)
        if status != 200:
            raise RuntimeError("contact seed webhook answered %s: %s" % (status, json.dumps(payload)[:300]))
        org_b_body = text_event(ORG_B_JID, "ARQ07-SEED-ORG-B", "ARQ-07 simulated org B seed", instance=INSTANCE_B, push_name="ARQ-07 Org B Contact")
        status, payload = self.webhook(self.org_b, INSTANCE_B, org_b_body, WEBHOOK_SECRET_B)
        if status != 200:
            raise RuntimeError("org B seed webhook answered %s: %s" % (status, json.dumps(payload)[:300]))
        contact = self.find_conversation(self.org_a, CONTACT_PEER, op1)
        orgb = self.find_conversation(self.org_b, ORG_B_PEER, self.tokens["orgb_operator"]["jwt"])
        self.ids.update({
            "internal_conversation": internal["id"],
            "private_internal_conversation": private["id"],
            "contact_conversation": contact,
            "orgb_conversation": orgb,
        })

    def wait_seed_replies(self, seconds=90):
        op1 = self.tokens["operator1"]["jwt"]
        orgb = self.tokens["orgb_operator"]["jwt"]
        deadline = time.time() + seconds
        contact_seen = False
        orgb_seen = False
        while time.time() < deadline:
            if not contact_seen:
                payload = self.require("GET", "/admin/v1/orgs/%s/conversations/%s/messages?limit=100" % (self.org_a, self.ids["contact_conversation"]), op1, None, 200, "contact seed messages")
                contact_seen = any(item.get("origin") == "agent" for item in payload.get("items") or [])
            if not orgb_seen:
                payload = self.require("GET", "/admin/v1/orgs/%s/conversations/%s/messages?limit=100" % (self.org_b, self.ids["orgb_conversation"]), orgb, None, 200, "org B seed messages")
                orgb_seen = any(item.get("origin") == "agent" for item in payload.get("items") or [])
            if contact_seen and orgb_seen:
                return
            time.sleep(1)
        raise RuntimeError("the seeded agent replies did not settle before the browser run")

    def db_state(self):
        db_path = self.workdir / "data" / "harness.db"
        if not db_path.is_file():
            return {"ready": False}
        connection = sqlite3.connect("file:%s?mode=ro" % db_path, uri=True)
        connection.row_factory = sqlite3.Row
        try:
            attachments = []
            for row in connection.execute(
                "SELECT id, org_id, message_id, mime, size_bytes, sha256, extraction_status, stored_at FROM attachments ORDER BY created_at, id"
            ):
                attachments.append({
                    "id": row["id"],
                    "org_id": row["org_id"],
                    "message_id": row["message_id"],
                    "mime": row["mime"],
                    "size_bytes": row["size_bytes"],
                    "sha256": row["sha256"],
                    "extraction_status": row["extraction_status"],
                    "stored_at": row["stored_at"],
                })
            outbox = []
            for row in connection.execute(
                "SELECT id, conversation_id, kind, state, attempts, last_error FROM outbox ORDER BY created_at, id"
            ):
                outbox.append({
                    "id": row["id"],
                    "conversation_id": row["conversation_id"],
                    "kind": row["kind"],
                    "state": row["state"],
                    "attempts": row["attempts"],
                    "last_error": row["last_error"],
                })
            counts = {
                "messages": connection.execute("SELECT COUNT(*) FROM messages").fetchone()[0],
                "conversations": connection.execute("SELECT COUNT(*) FROM conversations").fetchone()[0],
                "attachments": len(attachments),
                "outbox_pending": sum(1 for item in outbox if item["state"] in ("pending", "sending")),
                "outbox_sent": sum(1 for item in outbox if item["state"] == "sent"),
                "outbox_failed": sum(1 for item in outbox if item["state"] == "failed"),
            }
            return {"ready": True, "attachments": attachments, "outbox": outbox, "counts": counts}
        finally:
            connection.close()

    def state_json(self):
        snapshot = self.counter.snapshot()
        return {
            "proxy_up": bool(self.proxy.up) if self.proxy is not None else False,
            "evolution_up": self.evolution is not None and self.evolution.server is not None,
            "send_media": snapshot["send_media"],
            "send_text": snapshot["send_text"],
            "download_calls": snapshot["download_calls"],
            "find_messages": snapshot["find_messages"],
            "llm_requests": snapshot["llm_requests"],
            "db": self.db_state(),
        }

    def control(self, path, body):
        if path == "/__arq07/proxy":
            value = bool(body.get("up"))
            self.proxy.set_up(value)
            return {"proxy_up": value}, 200
        if path == "/__arq07/evolution":
            value = bool(body.get("up"))
            if value:
                if self.evolution.server is None:
                    self.evolution.start()
            else:
                self.evolution.stop()
            return {"evolution_up": self.evolution.server is not None}, 200
        if path == "/__arq07/restart":
            self.harness.restart()
            return {"restarted": True, "starts": self.harness.starts}, 200
        if path == "/__arq07/object-exists":
            org = str(body.get("org") or "")
            sha = str(body.get("sha256") or "")
            key = "%sorgs/%s/attachments/%s" % (self.media["prefix"], org, sha)
            try:
                return {"exists": self.s3.head(key)}, 200
            except Exception as error:
                return {"exists": False, "error": str(error)[:200]}, 200
        return {"error": "unknown control action"}, 404

    def wait_outbox_idle(self, seconds=90):
        deadline = time.time() + seconds
        stable = 0
        while time.time() < deadline:
            state = self.db_state()
            if state.get("ready") and state["counts"]["outbox_pending"] == 0:
                stable += 1
                if stable >= 3:
                    return
            else:
                stable = 0
            time.sleep(1)
        raise RuntimeError("the outbox did not settle before the browser run")

    def prepare_fixtures(self):
        fixtures_dir = self.workdir / "fixtures"
        fixtures_dir.mkdir(parents=True, exist_ok=True)
        definitions = {
            "t1_image": ("arq07-internal-image.png", "image/png", make_png(701), "ARQ-07 simulated internal image"),
            "t1_pdf": ("arq07-internal-document.pdf", "application/pdf", exact_pdf(65_536, "ARQ-07 simulated internal document"), "ARQ-07 simulated internal document"),
            "t2_image": ("arq07-whatsapp-image.png", "image/png", make_png(702), "ARQ-07 simulated WhatsApp image"),
            "t2_pdf": ("arq07-whatsapp-document.pdf", "application/pdf", exact_pdf(DEFAULT_LIMIT, "ARQ-07 simulated WhatsApp document body"), "ARQ-07 simulated WhatsApp document"),
            "route_exact": ("arq07-route-exact.pdf", "application/pdf", exact_pdf(DEFAULT_LIMIT, "ARQ-07 simulated route exact body"), "ARQ-07 simulated route exact"),
            "route_over": ("arq07-route-over-limit.pdf", "application/pdf", exact_pdf(DEFAULT_LIMIT + 1, "ARQ-07 simulated route over body"), "ARQ-07 simulated route over"),
            "console_over": ("arq07-console-over-limit.pdf", "application/pdf", exact_pdf(DEFAULT_LIMIT + 1, "ARQ-07 simulated console over body"), "ARQ-07 simulated console over"),
            "unaccepted_zip": ("arq07-unaccepted.zip", "application/zip", b"PK\x03\x04" + b"ARQ-07 simulated archive" * 8, ""),
            "store_down": ("arq07-store-down.png", "image/png", make_png(703), "ARQ-07 simulated store down"),
            "evolution_down": ("arq07-evolution-down.png", "image/png", make_png(704), "ARQ-07 simulated evolution down"),
            "keyboard": ("arq07-keyboard.png", "image/png", make_png(705), "ARQ-07 simulated keyboard"),
        }
        values = {}
        for key, (name, mime, raw, caption) in definitions.items():
            path = fixtures_dir / name
            path.write_bytes(raw)
            values[key] = {
                "path": str(path),
                "name": name,
                "mime": mime,
                "size": len(raw),
                "sha256": hashlib.sha256(raw).hexdigest(),
                "caption": caption,
            }
        inbound_dir = fixtures_dir / "inbound"
        inbound_dir.mkdir(exist_ok=True)
        inbound = {
            "inbound_image": ("arq07-inbound-image.png", "image/png", make_png(801), "ARQ07-IN-IMG-1", "ARQ-07 simulated inbound image"),
            "inbound_small_document": ("arq07-inbound-small.pdf", "application/pdf", exact_pdf(32_768, "ARQ-07 simulated inbound small document"), "ARQ07-IN-DOC-SMALL", "ARQ-07 simulated inbound small document"),
            "inbound_large_document": ("arq07-inbound-large.pdf", "application/pdf", exact_pdf(DEFAULT_LIMIT, "ARQ-07 simulated inbound large document body"), "ARQ07-IN-DOC-LARGE", "ARQ-07 simulated inbound large document"),
            "inbound_decoded_over": ("arq07-inbound-decoded-over.pdf", "application/pdf", exact_pdf(DEFAULT_LIMIT + 1, "ARQ-07 simulated inbound decoded over body"), "ARQ07-IN-DECODED-OVER", "ARQ-07 simulated inbound decoded over"),
            "inbound_store_down": ("arq07-inbound-store-down.png", "image/png", make_png(706), "ARQ07-IN-STORE-DOWN", "ARQ-07 simulated inbound store down"),
        }
        for key, (name, mime, raw, message_id, caption) in inbound.items():
            path = inbound_dir / name
            path.write_bytes(raw)
            values[key] = {
                "path": str(path),
                "name": name,
                "mime": mime,
                "size": len(raw),
                "sha256": hashlib.sha256(raw).hexdigest(),
                "caption": caption,
                "message_id": message_id,
            }
        self.fixture_values = values
        prepared = {}
        for key in ("inbound_image", "inbound_small_document", "inbound_large_document", "inbound_decoded_over", "inbound_store_down"):
            fixture = values[key]
            prepared[fixture["message_id"]] = {
                "mode": "ok",
                "path": fixture["path"],
                "mime": fixture["mime"],
                "name": fixture["name"],
            }
        prepared["ARQ07-IN-EXPIRED"] = {
            "mode": "status",
            "status": 404,
            "body": {"status": 404, "error": "Not Found", "message": "Message not found"},
        }
        prepared["ARQ07-IN-FAILURE"] = {
            "mode": "status",
            "status": 500,
            "body": {"message": "simulated internal failure"},
        }
        prepared["ARQ07-IN-DECLARED-OVER"] = {
            "mode": "status",
            "status": 400,
            "body": {"message": "this fixture must not be downloaded"},
        }
        self.fixtures.clear()
        self.fixtures.update(prepared)

    def browser_config(self):
        return {
            "base_url": self.base_url,
            "out_dir": str(self.out_dir),
            "work_dir": str(self.workdir),
            "control_url": self.llm_url,
            "label": LABEL,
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
            },
            "peers": {
                "contact_jid": CONTACT_JID,
                "contact_peer": CONTACT_PEER,
                "contact_name": "ARQ-07 Contact",
                "orgb_jid": ORG_B_JID,
                "orgb_peer": ORG_B_PEER,
                "media_url": "https://mmg.whatsapp.net/v/t62.7118-24/arq07-secret-url",
                "direct_path": "/v/t62.7118-24/arq07-secret-direct-path",
                "media_key": "arq07-secret-media-key",
            },
            "fixtures": self.fixture_values,
            "history": {
                "file": HISTORY_FILE,
                "too_large": HISTORY_TOO_LARGE,
                "unavailable": HISTORY_UNAVAILABLE,
            },
            "max_file_bytes": DEFAULT_LIMIT,
            "media": {
                "bucket": self.media["bucket"],
                "prefix": self.media["prefix"],
                "region": self.media["region"],
            },
        }

    def run_browser(self):
        config_path = self.workdir / "browser-config.json"
        config_path.write_text(json.dumps(self.browser_config()), encoding="utf-8")
        os.chmod(config_path, 0o600)
        proof = REPO_ROOT / "console" / "scripts" / "media-proof.mjs"
        log_path = self.out_dir / "browser.log"
        with open(log_path, "wb") as log:
            proc = subprocess.Popen(
                ["node", str(proof), "--config", str(config_path)],
                stdout=log,
                stderr=subprocess.STDOUT,
                cwd=str(REPO_ROOT),
            )
            try:
                self.browser_code = proc.wait(timeout=1800)
            except subprocess.TimeoutExpired:
                proc.kill()
                proc.wait(timeout=30)
                self.browser_code = -1
        report_path = self.workdir / "browser-report.json"
        if report_path.is_file():
            self.browser_report = json.loads(report_path.read_text(encoding="utf-8"))
        for entry in self.browser_report.get("scenarios") or []:
            self.scenarios.append(entry)
        if self.browser_code != 0 and not self.browser_report:
            self.scenario("browser", "Browser proof exited nonzero without a report", False, "exit=%s; see browser.log" % self.browser_code)
        return self.browser_code

    def scan_api_responses(self):
        findings = []
        p3_allowed = 0
        scanned = 0
        if not self.api_response_path.is_file():
            return {"scanned": 0, "violations": [], "p3_remote_jid": 0, "missing": True}
        for line in self.api_response_path.read_text(encoding="utf-8", errors="replace").splitlines():
            if not line.strip():
                continue
            scanned += 1
            try:
                entry = json.loads(line)
            except ValueError:
                continue
            body = entry.get("body") or ""
            for token in ("mmg.", "directPath", "mediaKey", "arq07-secret-url", "arq07-secret-direct-path", "arq07-secret-media-key"):
                if token in body:
                    findings.append({"url": entry.get("url"), "token": token})
            for name in ("POPH_TEST_S3_ACCESS_KEY", "POPH_TEST_S3_SECRET_KEY"):
                value = self.s3_values.get(name) or ""
                if value and value in body:
                    findings.append({"url": entry.get("url"), "token": name})
            try:
                document = json.loads(body)
            except ValueError:
                document = None
            if document is not None:
                stack = [(document, "")]
                while stack:
                    value, trail = stack.pop()
                    if isinstance(value, dict):
                        for key, child in value.items():
                            next_trail = trail + "." + key if trail else key
                            if key == "remote_jid" and trail.endswith("metadata") and isinstance(child, str) and "whatsapp.net" in child:
                                p3_allowed += 1
                                continue
                            stack.append((child, next_trail))
                    elif isinstance(value, list):
                        for child in value:
                            stack.append((child, trail))
                    elif isinstance(value, str) and "whatsapp.net" in value:
                        findings.append({"url": entry.get("url"), "token": "whatsapp.net"})
        return {"scanned": scanned, "violations": findings[:20], "p3_remote_jid": p3_allowed, "missing": False}

    def scan_log(self):
        findings = []
        try:
            text = self.harness.log_path.read_text("utf-8", "replace")
        except OSError:
            return {"lines": 0, "violations": [], "present": False}
        lines = text.splitlines()
        for token in ("mmg.", "directPath", "mediaKey", "whatsapp.net"):
            if token in text:
                findings.append({"token": token})
        for name in ("POPH_TEST_S3_ACCESS_KEY", "POPH_TEST_S3_SECRET_KEY"):
            value = self.s3_values.get(name) or ""
            if value and value in text:
                findings.append({"token": name})
        for fixture in self.fixture_values.values():
            for value in (fixture.get("name"), fixture.get("caption")):
                if value and value in text:
                    findings.append({"token": "private_fixture_field"})
                    break
        return {"lines": len(lines), "violations": findings, "present": True}

    def cleanup_prefix(self):
        prefix = self.media["prefix"]
        listed = self.s3.list_prefix(prefix)
        deleted = 0
        for item in listed:
            self.s3.delete(item["key"])
            deleted += 1
        remaining = self.s3.list_prefix(prefix)
        return {
            "prefix": prefix,
            "listed": len(listed),
            "deleted": deleted,
            "remaining": len(remaining),
            "keys": [item["key"] for item in listed],
        }

    def verify_bucket(self):
        listed = self.s3.list_prefix(self.media["prefix"])
        keys = {item["key"] for item in listed}
        expected = []
        for item in self.browser_report.get("bucket_expected") or []:
            org = str(item.get("org") or "")
            sha = str(item.get("sha256") or "")
            expected.append("%sorgs/%s/attachments/%s" % (self.media["prefix"], org, sha))
        missing = sorted(set(expected) - keys)
        malformed = [
            key
            for key in keys
            if not re.fullmatch(re.escape(self.media["prefix"]) + r"orgs/[0-9a-f-]{36}/attachments/[0-9a-f]{64}", key)
        ]
        return {
            "objects": len(keys),
            "expected": len(set(expected)),
            "missing": missing,
            "malformed": malformed[:20],
            "keys": sorted(keys),
        }

    def prepare_ports(self):
        harness = pick_port(18995)
        evolution = pick_port(18996, taken={harness})
        proxy = pick_port(18997, taken={harness, evolution})
        llm = pick_port(18998, taken={harness, evolution, proxy})
        self.ports = {"harness": harness, "evolution": evolution, "proxy": proxy, "llm": llm, "preferred": {"harness": 18995, "evolution": 18996, "proxy": 18997, "llm": 18998}}
        self.base_url = "http://127.0.0.1:%d" % harness
        self.evo_url = "http://127.0.0.1:%d" % evolution
        self.llm_url = "http://127.0.0.1:%d" % llm

    def run(self):
        self.started_at = time.time()
        self.out_dir.mkdir(parents=True, exist_ok=True)
        (self.out_dir / "screenshots").mkdir(parents=True, exist_ok=True)
        for stale in (self.out_dir / "screenshots").glob("simulated-*.png"):
            stale.unlink()
        self.binary_sha256 = hashlib.sha256(self.binary.read_bytes()).hexdigest()
        self.head_commit = self.git_value("rev-parse", "HEAD")
        self.base_commit = self.git_value("rev-parse", "origin/main")
        self.git_branch = self.git_value("rev-parse", "--abbrev-ref", "HEAD")
        fatal = ""
        bucket_verification = {"objects": 0, "expected": 0, "missing": [], "malformed": [], "keys": []}
        cleanup = {"listed": 0, "deleted": 0, "remaining": 0, "prefix": "", "keys": []}
        api_scan = {"scanned": 0, "violations": [], "p3_remote_jid": 0, "missing": True}
        log_scan = {"lines": 0, "violations": [], "present": False}
        processes_stopped = False
        temp_removed = False
        try:
            self.s3_values = load_s3_environment(self.s3_env_file)
            endpoint = self.s3_values["POPH_TEST_S3_ENDPOINT"]
            parsed = urllib.parse.urlsplit(endpoint)
            if parsed.hostname not in ("127.0.0.1", "localhost", "::1"):
                raise RuntimeError("the MinIO test endpoint is not loopback")
            if self.s3_values["POPH_TEST_S3_BUCKET"] != TEST_BUCKET:
                raise RuntimeError("the configured test bucket is not " + TEST_BUCKET)
            run_id = "%s-%d-%s" % (time.strftime("%Y%m%d%H%M%S"), os.getpid(), secrets.token_hex(3))
            prefix = "sim-%s/" % run_id
            self.media = {
                "max_file_bytes": DEFAULT_LIMIT,
                "endpoint": "",
                "region": self.s3_values["POPH_TEST_S3_REGION"],
                "bucket": self.s3_values["POPH_TEST_S3_BUCKET"],
                "prefix": prefix,
            }
            self.s3 = S3Client(
                endpoint,
                self.media["region"],
                self.media["bucket"],
                self.s3_values["POPH_TEST_S3_ACCESS_KEY"],
                self.s3_values["POPH_TEST_S3_SECRET_KEY"],
            )
            initial = self.s3.list_prefix(prefix)
            if initial:
                raise RuntimeError("the run prefix is not empty")
            self.scenario("environment", "Free ports, loopback MinIO test bucket and trailing-slash run prefix", prefix.endswith("/") and len(initial) == 0, "ports checked; bucket=%s region=%s prefix ends with slash" % (self.media["bucket"], self.media["region"]))
            self.prepare_ports()
            self.media["endpoint"] = "http://127.0.0.1:%d" % self.ports["proxy"]
            proxy_socket = ToggleProxy(parsed.hostname, parsed.port or (443 if parsed.scheme == "https" else 80))
            proxy_socket.port = self.ports["proxy"]
            self.proxy = proxy_socket
            self.proxy.start()
            self.prepare_fixtures()
            self.scenario("fixtures", "Generated PNG, PDF and unaccepted fixtures only", all(item["size"] > 0 for item in self.fixture_values.values()), "%d generated fixtures; limit=%d" % (len(self.fixture_values), DEFAULT_LIMIT))
            self.evolution = Server(self.ports["evolution"], lambda: make_evolution_handler(self.counter, self.fixtures))
            self.evolution.start()
            self.llm = Server(self.ports["llm"], lambda: make_llm_handler(self.counter, self))
            self.llm.start()
            jwks_path, key_path = self.setup_identity()
            self.make_tokens(key_path)
            env = dict(os.environ)
            env["POPH_CIPHER_KEY"] = CIPHER_KEY
            env["EVOLUTION_API_KEY"] = EVOLUTION_KEY
            env["ARQ07_WEBHOOK_SECRET_A"] = WEBHOOK_SECRET_A
            env["ARQ07_WEBHOOK_SECRET_B"] = WEBHOOK_SECRET_B
            env["ARQ07_LLM_KEY"] = LLM_KEY
            env["POPH_MEDIA_S3_ACCESS_KEY"] = self.s3_values["POPH_TEST_S3_ACCESS_KEY"]
            env["POPH_MEDIA_S3_SECRET_KEY"] = self.s3_values["POPH_TEST_S3_SECRET_KEY"]
            data_dir = self.workdir / "data"
            data_dir.mkdir(parents=True, exist_ok=True)
            self.write_harness_config(1, jwks_path)
            self.harness = Harness(self.binary, None, self.workdir / "poph.toml", self.workdir, self.base_url, env)
            self.harness.start()
            self.phase1_seed()
            self.harness.stop()
            self.write_harness_config(2, jwks_path)
            self.harness.start()
            self.scenario("harness", "Temporary Harness with token+external auth and temporary data", True, "starts=%d data dir is temporary" % self.harness.starts)
            status, config = http_call("GET", self.base_url + "/admin/v1/ui-config")
            self.scenario("ui-config", "ui-config publishes max_file_bytes and the S3 backend is wired", status == 200 and config.get("max_file_bytes") == DEFAULT_LIMIT, "status=%s max_file_bytes=%s" % (status, config.get("max_file_bytes")))
            deadline = time.time() + 20
            head_ok = False
            while time.time() < deadline:
                try:
                    with urllib.request.urlopen(self.base_url + "/metrics", timeout=5) as response:
                        metrics = response.read().decode("utf-8", "replace")
                    if 'poph_media_store_ops_total{op="head_bucket",outcome="ok"}' in metrics:
                        head_ok = True
                        break
                except Exception:
                    pass
                time.sleep(0.5)
            self.scenario("media-startup", "The media store head_bucket succeeds at startup", head_ok, "S3 availability check through the toggle proxy")
            self.phase2_seed()
            self.scenario("seed", "Fictitious organizations, agents, integrations and conversations through real routes", True, "orgs, departments, memberships, internal chats, webhook seeds")
            self.wait_seed_replies()
            self.wait_outbox_idle()
            self.scenario("outbox-settled", "Seed replies and outbox items settled before the browser run", True, "pending outbox zero for three polls")
            self.run_browser()
            self.scenario("browser-process", "Browser proof process exited zero", self.browser_code == 0, "exit=%s" % self.browser_code)
            bucket_verification = self.verify_bucket()
            self.scenario("bucket-objects", "Every expected attachment object exists under the run prefix", len(bucket_verification["missing"]) == 0 and len(bucket_verification["malformed"]) == 0 and bucket_verification["objects"] > 0, "objects=%d expected=%d missing=%d malformed=%d" % (bucket_verification["objects"], bucket_verification["expected"], len(bucket_verification["missing"]), len(bucket_verification["malformed"])))
            api_scan = self.scan_api_responses()
            self.scenario("privacy-api", "API JSON carries no WhatsApp media URL, media key, direct path or bucket credential", len(api_scan["violations"]) == 0 if not api_scan["missing"] else False, "responses=%d violations=%d p3_remote_jid=%d" % (api_scan["scanned"], len(api_scan["violations"]), api_scan["p3_remote_jid"]))
            log_scan = self.scan_log()
            self.scenario("privacy-log", "Server log carries no WhatsApp media URL, media key, direct path or bucket credential", len(log_scan["violations"]) == 0 and log_scan["present"], "lines=%d violations=%d" % (log_scan["lines"], len(log_scan["violations"])))
        except Exception as error:
            fatal = traceback.format_exc()
            self.scenario("fatal", "Simulation aborted", False, str(error)[:800])
            sys.stderr.write(fatal)
        finally:
            try:
                if self.harness is not None:
                    self.harness.stop()
                if self.evolution is not None:
                    self.evolution.stop()
                if self.llm is not None:
                    self.llm.stop()
                if self.proxy is not None:
                    self.proxy.close()
                processes_stopped = True
            except Exception as error:
                self.scenario("cleanup-processes", "Processes and listeners stopped", False, str(error)[:400])
            if self.s3 is not None:
                try:
                    cleanup = self.cleanup_prefix()
                except Exception as error:
                    self.scenario("cleanup-prefix", "Run prefix deleted from the test bucket", False, str(error)[:400])
            if not any(entry["id"] == "cleanup-processes" for entry in self.scenarios):
                self.scenario("cleanup-processes", "Processes and listeners stopped", processes_stopped, "Harness, fake Evolution, fake LLM and proxy stopped")
            if self.s3 is not None and not any(entry["id"] == "cleanup-prefix" for entry in self.scenarios):
                self.scenario("cleanup-prefix", "Run prefix deleted from the test bucket", cleanup["remaining"] == 0, "listed=%d deleted=%d remaining=%d" % (cleanup["listed"], cleanup["deleted"], cleanup["remaining"]))
            try:
                if self.harness is not None and self.harness.log_path.is_file() and log_scan.get("present") and not log_scan["violations"]:
                    shutil.copyfile(self.harness.log_path, self.out_dir / "harness.log")
            except Exception:
                pass
            shutil.rmtree(self.workdir, ignore_errors=True)
            if self.staging_dir is not None:
                shutil.rmtree(self.staging_dir, ignore_errors=True)
            temp_removed = not self.workdir.exists() and (self.staging_dir is None or not self.staging_dir.exists())
            self.scenario("cleanup-temp", "Temporary config, data and fixtures removed", temp_removed, "workdir removed")
        screenshots = []
        for path in sorted((self.out_dir / "screenshots").glob("*.png")):
            screenshots.append({"path": str(path), "label": LABEL})
        all_pass = all(entry["pass"] for entry in self.scenarios) and not fatal and temp_removed and processes_stopped and cleanup.get("remaining", 0) == 0
        browser_checks = self.browser_report.get("checks") or {}
        report = {
            "label": LABEL,
            "task": "ARQ-07",
            "pass": all_pass,
            "fatal": str(fatal)[-2000:] if fatal else "",
            "base_commit": self.base_commit,
            "head_commit": self.head_commit,
            "branch": self.git_branch,
            "binary_path": str(self.binary),
            "binary_sha256": self.binary_sha256,
            "extractor_sha256": self.extractor_sha256,
            "browser_version": self.browser_report.get("browser_version"),
            "evidence": {
                "out_dir": str(self.out_dir),
                "report_path": str(self.out_dir / "report.json"),
                "harness_log": str(self.out_dir / "harness.log") if (self.out_dir / "harness.log").is_file() else None,
                "browser_log": str(self.out_dir / "browser.log"),
            },
            "browser": {
                "version": self.browser_report.get("browser_version"),
                "request_hosts": browser_checks.get("request_hosts"),
                "request_count": browser_checks.get("request_count"),
                "attachment_image_srcs": browser_checks.get("attachment_image_srcs"),
                "attachment_image_count": browser_checks.get("attachment_image_count"),
            },
            "ports": self.ports,
            "media": {
                "backend": "s3",
                "bucket": self.media.get("bucket"),
                "region": self.media.get("region"),
                "prefix": self.media.get("prefix"),
                "max_file_bytes": DEFAULT_LIMIT,
                "secrets_from_environment": ["POPH_MEDIA_S3_ACCESS_KEY", "POPH_MEDIA_S3_SECRET_KEY"],
                "test_environment": ["POPH_TEST_S3_ENDPOINT", "POPH_TEST_S3_REGION", "POPH_TEST_S3_BUCKET", "POPH_TEST_S3_ACCESS_KEY", "POPH_TEST_S3_SECRET_KEY"],
            },
            "duration_seconds": round(time.time() - self.started_at, 1),
            "scenarios": self.scenarios,
            "screenshots": screenshots,
            "counts": {
                "scenarios": len(self.scenarios),
                "scenarios_passed": sum(1 for entry in self.scenarios if entry["pass"]),
                "screenshots": len(screenshots),
                "bucket_objects": bucket_verification["objects"],
                "bucket_expected": bucket_verification["expected"],
                "api_responses_scanned": api_scan["scanned"],
                "api_violations": len(api_scan["violations"]),
                "log_lines": log_scan["lines"],
                "log_violations": len(log_scan["violations"]),
                "harness_starts": self.harness.starts if self.harness is not None else 0,
            },
            "db": self.browser_report.get("db_final") or {},
            "bucket": {
                "verification": bucket_verification,
                "cleanup": cleanup,
            },
            "privacy": {
                "api": api_scan,
                "log": log_scan,
            },
            "browser_report": self.browser_report,
            "cleanup": {
                "processes_stopped": processes_stopped,
                "temp_removed": temp_removed,
            },
        }
        report_path = self.out_dir / "report.json"
        report_path.write_text(json.dumps(report, indent=2, ensure_ascii=False), encoding="utf-8")
        print(json.dumps({
            "label": LABEL,
            "pass": all_pass,
            "scenarios_passed": report["counts"]["scenarios_passed"],
            "scenarios_total": report["counts"]["scenarios"],
            "screenshots": len(screenshots),
            "bucket_objects": bucket_verification["objects"],
            "prefix_remaining": cleanup.get("remaining", 0),
            "report": str(report_path),
        }, ensure_ascii=False))
        return 0 if all_pass else 1


def main():
    parser = argparse.ArgumentParser(description="ARQ-07 isolated media E2E proof")
    parser.add_argument("--binary", required=True, help="path to the poph binary built from this worktree")
    parser.add_argument("--out", required=True, help="output directory for report.json, logs and screenshots")
    parser.add_argument("--poph-extractor", help="path to poph-extractor when it is not next to the binary")
    parser.add_argument("--s3-env", help="file with the POPH_TEST_S3_* variables (environment variables take precedence)")
    args = parser.parse_args()
    binary = Path(args.binary).resolve()
    if not binary.is_file():
        sys.stderr.write("media-sim: the binary does not exist\n")
        return 2
    extractor = Path(args.poph_extractor).resolve() if args.poph_extractor else binary.parent / "poph-extractor"
    if not extractor.is_file():
        sys.stderr.write("media-sim: poph-extractor was not found next to the binary; pass --poph-extractor\n")
        return 2
    if args.poph_extractor and extractor.parent != binary.parent:
        staging = Path(tempfile.mkdtemp(prefix="arq07-bin-"))
        target_binary = staging / "poph"
        target_extractor = staging / "poph-extractor"
        try:
            os.link(binary, target_binary)
        except OSError:
            shutil.copy2(binary, target_binary)
        try:
            os.link(extractor, target_extractor)
        except OSError:
            shutil.copy2(extractor, target_extractor)
        binary = target_binary
        extractor = target_extractor
        os.chmod(binary, 0o755)
        os.chmod(extractor, 0o755)
    sim = Sim(binary, args.out, extractor=None, s3_env_file=args.s3_env)
    if args.poph_extractor and Path(args.poph_extractor).resolve().parent != Path(args.binary).resolve().parent:
        sim.staging_dir = binary.parent
    sim.extractor_sha256 = hashlib.sha256(extractor.read_bytes()).hexdigest()
    return sim.run()


if __name__ == "__main__":
    sys.exit(main())
