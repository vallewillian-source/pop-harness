#!/usr/bin/env python3
import importlib.util
import json
import socket
import sys
import threading
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
MODULE_PATH = ROOT / "scripts" / "reply-sim.py"


def load_module():
    spec = importlib.util.spec_from_file_location("reply_harness", MODULE_PATH)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


reply_harness = load_module()


def free_port():
    sock = socket.socket()
    sock.bind(("127.0.0.1", 0))
    port = sock.getsockname()[1]
    sock.close()
    return port


def call(method, url, body=None, raw=None, content_type=None):
    headers = {"Accept": "application/json"}
    data = None
    if raw is not None:
        data = raw
        headers["Content-Type"] = content_type
    elif body is not None:
        data = json.dumps(body).encode()
        headers["Content-Type"] = "application/json"
    request = urllib.request.Request(url, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(request, timeout=10) as response:
            payload = response.read()
            return response.status, json.loads(payload) if payload else {}
    except urllib.error.HTTPError as error:
        payload = error.read()
        try:
            parsed = json.loads(payload) if payload else {}
        except ValueError:
            parsed = {}
        return error.code, parsed


def post_multipart(base, fields, filename="photo.jpg", content=b"\xff\xd8\xff\xe0abc"):
    boundary = "rpl16-test-boundary"
    raw = reply_harness.multipart_body(
        boundary, fields, ("file", filename, "image/jpeg", content))
    return call(
        "POST",
        base + "/message/sendMedia/" + reply_harness.INSTANCE_A,
        raw=raw,
        content_type="multipart/form-data; boundary=" + boundary,
    )


def state(base):
    status, payload = call("GET", base + "/__reply_evolution/state")
    assert status == 200, status
    return payload


def test_multipart_rejections(base):
    status, _ = post_multipart(base, [
        ("number", reply_harness.CONTACT_PHONE),
        ("mediatype", "image"),
        ("quoted", '{"key":{"id":"QUOTED-AS-TEXT"}}'),
    ])
    assert status == 500, status
    for bad_name in ("fromMe", "quoted[fromMe]", "quoted[key][fromMe]"):
        status, _ = post_multipart(base, [
            ("number", reply_harness.CONTACT_PHONE),
            ("mediatype", "image"),
            ("quoted[key][id]", "QUOTED-ID"),
            (bad_name, "false"),
        ])
        assert status == 400, (bad_name, status)
    status, _ = post_multipart(base, [
        ("number", reply_harness.CONTACT_PHONE),
        ("mediatype", "image"),
        ("quoted[key][id]", "INCOMPLETE"),
        ("quoted[key][remoteJid]", reply_harness.CONTACT_JID),
    ])
    assert status == 400, status


def test_multipart_only_identifier_has_no_quote(base):
    before = len(state(base)["records"])
    status, _ = post_multipart(base, [
        ("number", reply_harness.CONTACT_PHONE),
        ("mediatype", "image"),
        ("quoted[key][id]", "ONLY-IDENTIFIER"),
    ])
    assert status == 200, status
    records = state(base)["records"]
    assert len(records) == before + 1
    record = records[-1]
    assert record["quote_applied"] is False
    assert record["quoted"] is None
    assert record["fields"]["quoted[key][id]"] == "ONLY-IDENTIFIER"
    assert record["fields"]["number"] == reply_harness.CONTACT_PHONE
    assert record["file"]["filename"] == "photo.jpg"


def test_multipart_valid_nested_quote_is_recorded(base):
    before = len(state(base)["records"])
    status, _ = post_multipart(base, [
        ("number", reply_harness.CONTACT_PHONE),
        ("mediatype", "image"),
        ("mimetype", "image/jpeg"),
        ("fileName", "reply.jpg"),
        ("caption", "valid caption"),
        ("quoted[key][id]", "VALID-ID"),
        ("quoted[key][remoteJid]", reply_harness.CONTACT_JID),
        ("quoted[key][participant]", reply_harness.CONTACT_JID),
        ("quoted[message][conversation]", "Valid quoted text"),
    ])
    assert status == 200, status
    records = state(base)["records"]
    assert len(records) == before + 1
    record = records[-1]
    assert record["quote_applied"] is True
    assert record["quoted"] == {
        "key": {
            "id": "VALID-ID",
            "remoteJid": reply_harness.CONTACT_JID,
            "participant": reply_harness.CONTACT_JID,
        },
        "message": {"conversation": "Valid quoted text"},
    }
    assert "fromMe" not in record["quoted"]
    assert "fromMe" not in record["quoted"]["key"]
    assert record["fields"]["caption"] == "valid caption"
    assert record["fields"]["fileName"] == "reply.jpg"
    assert record["file"]["filename"] == "photo.jpg"
    assert record["status"] == 200


def test_json_quote_rules(base):
    endpoint = base + "/message/sendText/" + reply_harness.INSTANCE_A
    before = len(state(base)["records"])
    status, _ = call("POST", endpoint, body={
        "number": reply_harness.CONTACT_PHONE,
        "text": "only identifier",
        "quoted": {"key": {"id": "JSON-ONLY"}},
    })
    assert status == 200, status
    record = state(base)["records"][-1]
    assert len(state(base)["records"]) == before + 1
    assert record["quote_applied"] is False
    assert record["quoted"] is None
    assert record["json"]["text"] == "only identifier"
    status, _ = call("POST", endpoint, body={
        "number": reply_harness.CONTACT_PHONE,
        "text": "valid",
        "quoted": {
            "key": {"id": "JSON-VALID", "remoteJid": reply_harness.CONTACT_JID,
                    "participant": reply_harness.CONTACT_JID},
            "message": {"conversation": "JSON quoted"},
        },
    })
    assert status == 200, status
    record = state(base)["records"][-1]
    assert record["quote_applied"] is True
    assert record["quoted"]["key"]["id"] == "JSON-VALID"
    assert record["quoted"]["message"]["conversation"] == "JSON quoted"
    status, _ = call("POST", endpoint, body={
        "number": reply_harness.CONTACT_PHONE,
        "text": "fromMe",
        "quoted": {
            "key": {"id": "BAD", "remoteJid": reply_harness.CONTACT_JID,
                    "participant": reply_harness.CONTACT_JID, "fromMe": False},
            "message": {"conversation": "bad"},
        },
    })
    assert status == 400, status
    status, _ = call("POST", endpoint, body={
        "number": reply_harness.CONTACT_PHONE,
        "text": "string",
        "quoted": '{"key":{"id":"BAD"}}',
    })
    assert status == 400, status
    status, _ = call("POST", endpoint, body={
        "number": reply_harness.CONTACT_PHONE,
        "text": "no id",
        "quoted": {"key": {"remoteJid": reply_harness.CONTACT_JID}},
    })
    assert status == 400, status


def test_failure_rules(base):
    status, _ = call("POST", base + "/__reply_evolution/fail_next",
                     body={"kind": "sendText", "status": 500, "count": 1})
    assert status == 200
    endpoint = base + "/message/sendText/" + reply_harness.INSTANCE_A
    rejected_before = len(state(base)["rejected"])
    first_status, _ = call("POST", endpoint, body={"number": reply_harness.CONTACT_PHONE, "text": "retry me"})
    assert first_status == 500, first_status
    assert len(state(base)["rejected"]) == rejected_before + 1
    second_status, _ = call("POST", endpoint, body={"number": reply_harness.CONTACT_PHONE, "text": "retry me"})
    assert second_status == 200, second_status
    status, _ = call("POST", base + "/__reply_evolution/reject_text",
                     body={"marker": "fail-original", "status": 400})
    assert status == 200
    bad_status, _ = call("POST", endpoint, body={
        "number": reply_harness.CONTACT_PHONE, "text": "fail-original"})
    assert bad_status == 400, bad_status
    good_status, _ = call("POST", endpoint, body={
        "number": reply_harness.CONTACT_PHONE, "text": "still works"})
    assert good_status == 200, good_status


def main():
    port = free_port()
    store = reply_harness.EvolutionStore([reply_harness.INSTANCE_A])
    server = reply_harness.start_server(reply_harness.make_evolution_handler(store), port)
    base = "http://127.0.0.1:%d" % port
    tests = [
        test_multipart_rejections,
        test_multipart_only_identifier_has_no_quote,
        test_multipart_valid_nested_quote_is_recorded,
        test_json_quote_rules,
        test_failure_rules,
    ]
    try:
        for test in tests:
            test(base)
            print("ok", test.__name__)
    finally:
        server.shutdown()
        server.server_close()
    print("OK: reply-sim rejects 500 JSON-text quoted in multipart, 400 fromMe as field, "
          "and answers 200 without a quote for an identifier only")
    return 0


if __name__ == "__main__":
    sys.exit(main())
