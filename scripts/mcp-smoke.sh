#!/usr/bin/env bash
set -uo pipefail

fail() {
    printf 'mcp-smoke: FAIL %s: %s\n' "$1" "$2" >&2
    exit 1
}

note() {
    printf 'mcp-smoke: ok %s\n' "$1"
}

usage() {
    printf 'usage: bash scripts/mcp-smoke.sh <base> [token-file]\n' >&2
    printf 'base is the server base URL or the /mcp endpoint; token-file holds a read-level MCP key (or set POPH_MCP_TOKEN); MCP_SMOKE_ORG_ID optionally names the organization for org-bound tools\n' >&2
}

base="${1:-}"
token_file="${2:-}"
if [[ -z "$base" ]]; then
    usage
    exit 2
fi
case "$base" in
    http://*|https://*) ;;
    *) fail "arguments" "base must be an http(s) URL" ;;
esac
base="${base%/}"
if [[ "$base" == */mcp ]]; then
    endpoint="$base"
    rest="${base%/mcp}"
else
    endpoint="$base/mcp"
    rest="$base"
fi

token=""
if [[ -n "$token_file" ]]; then
    if [[ ! -f "$token_file" ]]; then
        fail "arguments" "token file not found: $token_file"
    fi
    token="$(head -n 1 "$token_file" | tr -d '\r\n' | sed -e 's/^[[:space:]]*//' -e 's/[[:space:]]*$//')"
elif [[ -n "${POPH_MCP_TOKEN:-}" ]]; then
    token="$POPH_MCP_TOKEN"
else
    usage
    fail "arguments" "a token file path or POPH_MCP_TOKEN is required"
fi
if [[ -z "$token" ]]; then
    fail "arguments" "the token is empty"
fi

for tool_name in curl python3; do
    if ! command -v "$tool_name" >/dev/null 2>&1; then
        fail "environment" "$tool_name is required"
    fi
done

work="$(mktemp -d)" || fail "environment" "cannot create a temporary directory"
trap 'rm -rf "$work"' EXIT
chmod 700 "$work" 2>/dev/null || true
body_file="$work/body"
code_file="$work/code"
header_file="$work/headers"
printf 'header = "Authorization: Bearer %s"\n' "$token" >"$header_file"
chmod 600 "$header_file" 2>/dev/null || true

org_args="{}"
if [[ -n "${MCP_SMOKE_ORG_ID:-}" ]]; then
    org_args="$(python3 -c 'import json,os;print(json.dumps({"org_id":os.environ["MCP_SMOKE_ORG_ID"]}))')"
fi

rpc_id=0
post_mcp() {
    local step="$1"
    local payload="$2"
    shift 2
    local code
    code="$(curl -sS -o "$body_file" -w '%{http_code}' --config "$header_file" \
        -H 'Content-Type: application/json' \
        -H 'Accept: application/json, text/event-stream' \
        "$@" -X POST "$endpoint" -d "$payload" 2>"$work/curl-error")" || fail "$step" "request failed: $(head -n 1 "$work/curl-error")"
    printf '%s' "$code" >"$code_file"
}

json_field() {
    python3 - "$body_file" "$1" <<'PY'
import json, sys
path, field = sys.argv[1], sys.argv[2]
raw = open(path, encoding="utf-8").read()
value = None
try:
    value = json.loads(raw)
except Exception:
    for line in raw.splitlines():
        if line.startswith("data:"):
            try:
                value = json.loads(line[5:].strip())
            except Exception:
                pass
if not isinstance(value, dict):
    print("")
    raise SystemExit(0)
remaining = field
while remaining:
    if not isinstance(value, dict):
        value = ""
        break
    key = None
    for candidate in sorted(value.keys(), key=len, reverse=True):
        if remaining == candidate or remaining.startswith(candidate + "."):
            key = candidate
            break
    if key is None:
        value = ""
        break
    value = value[key]
    remaining = remaining[len(key):].lstrip(".")
print(json.dumps(value) if not isinstance(value, str) else value)
PY
}

expect_code() {
    local step="$1"
    local expected="$2"
    local actual
    actual="$(cat "$code_file")"
    if [[ "$actual" != "$expected" ]]; then
        fail "$step" "expected HTTP $expected, got HTTP $actual"
    fi
}

expect_field() {
    local step="$1"
    local field="$2"
    local expected="$3"
    local actual
    actual="$(json_field "$field")"
    if [[ "$actual" != "$expected" ]]; then
        fail "$step" "expected $field to be $expected"
    fi
}

rpc_id=$((rpc_id + 1))
post_mcp "discover" "{\"jsonrpc\":\"2.0\",\"id\":$rpc_id,\"method\":\"server/discover\",\"params\":{\"_meta\":{\"io.modelcontextprotocol/protocolVersion\":\"2026-07-28\",\"io.modelcontextprotocol/clientInfo\":{\"name\":\"mcp-smoke\",\"version\":\"1\"},\"io.modelcontextprotocol/clientCapabilities\":{}}}}" \
    -H 'MCP-Protocol-Version: 2026-07-28' -H 'Mcp-Method: server/discover'
expect_code "discover" 200
expect_field "discover" "result._meta.io.modelcontextprotocol/serverInfo.name" "pop-harness"
versions="$(json_field "result.supportedVersions")"
case "$versions" in
    *2026-07-28*2025-11-25*) ;;
    *) fail "discover" "supportedVersions does not list both protocol versions" ;;
esac
note "discover"

rpc_id=$((rpc_id + 1))
post_mcp "tools/list" "{\"jsonrpc\":\"2.0\",\"id\":$rpc_id,\"method\":\"tools/list\",\"params\":{\"_meta\":{\"io.modelcontextprotocol/protocolVersion\":\"2026-07-28\",\"io.modelcontextprotocol/clientInfo\":{\"name\":\"mcp-smoke\",\"version\":\"1\"},\"io.modelcontextprotocol/clientCapabilities\":{}}}}" \
    -H 'MCP-Protocol-Version: 2026-07-28' -H 'Mcp-Method: tools/list'
expect_code "tools/list" 200
tool_names="$(python3 - "$body_file" <<'PY'
import json, sys
raw = open(sys.argv[1], encoding="utf-8").read()
value = None
try:
    value = json.loads(raw)
except Exception:
    for line in raw.splitlines():
        if line.startswith("data:"):
            try:
                value = json.loads(line[5:].strip())
            except Exception:
                pass
names = []
if isinstance(value, dict):
    for tool in value.get("result", {}).get("tools", []):
        names.append(tool.get("name", ""))
print(" ".join(names))
PY
)"
for wanted in instance_status org_get conversations_list agents_list knowledge_groups_list flows_list analytics_sla events_poll; do
    case " $tool_names " in
        *" $wanted "*) ;;
        *) fail "tools/list" "missing tool $wanted" ;;
    esac
done
note "tools/list"

for tool_name in instance_status org_get conversations_list agents_list knowledge_groups_list flows_list analytics_sla events_poll; do
    if [[ "$tool_name" == "instance_status" ]]; then
        arguments="{}"
    elif [[ "$tool_name" == "analytics_sla" ]]; then
        arguments="$(MCP_SMOKE_ORG_ARGS="$org_args" python3 -c 'import json,os,time; d=json.loads(os.environ["MCP_SMOKE_ORG_ARGS"]); d["to"]=int(time.time()*1000); print(json.dumps(d))')"
    else
        arguments="$org_args"
    fi
    rpc_id=$((rpc_id + 1))
    post_mcp "tools/call $tool_name" "{\"jsonrpc\":\"2.0\",\"id\":$rpc_id,\"method\":\"tools/call\",\"params\":{\"_meta\":{\"io.modelcontextprotocol/protocolVersion\":\"2026-07-28\",\"io.modelcontextprotocol/clientInfo\":{\"name\":\"mcp-smoke\",\"version\":\"1\"},\"io.modelcontextprotocol/clientCapabilities\":{}},\"name\":\"$tool_name\",\"arguments\":$arguments}}" \
        -H 'MCP-Protocol-Version: 2026-07-28' -H 'Mcp-Method: tools/call' -H "Mcp-Name: $tool_name"
    expect_code "tools/call $tool_name" 200
    is_error="$(json_field "result.isError")"
    if [[ "$is_error" != "false" ]]; then
        fail "tools/call $tool_name" "tool result is an error"
    fi
    note "tools/call $tool_name"
done

rpc_id=$((rpc_id + 1))
post_mcp "legacy initialize" "{\"jsonrpc\":\"2.0\",\"id\":$rpc_id,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-11-25\",\"capabilities\":{},\"clientInfo\":{\"name\":\"mcp-smoke\",\"version\":\"1\"}}}" \
    -H 'MCP-Protocol-Version: 2025-11-25'
expect_code "legacy initialize" 200
expect_field "legacy initialize" "result.protocolVersion" "2025-11-25"
note "legacy initialize"

code="$(curl -sS -o "$body_file" -w '%{http_code}' -H 'Content-Type: application/json' \
    -H 'Accept: application/json, text/event-stream' -X POST "$endpoint" \
    -d '{"jsonrpc":"2.0","id":99,"method":"tools/list","params":{}}' 2>"$work/curl-error")" || fail "no token" "request failed"
if [[ "$code" != "401" ]]; then
    fail "no token" "expected HTTP 401, got HTTP $code"
fi
note "no token -> 401"

code="$(curl -sS -o "$body_file" -w '%{http_code}' --config "$header_file" \
    -H 'Content-Type: application/json' \
    -H 'Accept: application/json, text/event-stream' \
    -H 'Origin: https://untrusted.example.test' \
    -X POST "$endpoint" -d '{"jsonrpc":"2.0","id":99,"method":"tools/list","params":{}}' 2>"$work/curl-error")" || fail "bad Origin" "request failed"
if [[ "$code" != "403" ]]; then
    fail "bad Origin" "expected HTTP 403, got HTTP $code"
fi
note "bad Origin -> 403"

rpc_id=$((rpc_id + 1))
post_mcp "read key on write tool" "{\"jsonrpc\":\"2.0\",\"id\":$rpc_id,\"method\":\"tools/call\",\"params\":{\"_meta\":{\"io.modelcontextprotocol/protocolVersion\":\"2026-07-28\",\"io.modelcontextprotocol/clientInfo\":{\"name\":\"mcp-smoke\",\"version\":\"1\"},\"io.modelcontextprotocol/clientCapabilities\":{}},\"name\":\"org_update\",\"arguments\":{}}}" \
    -H 'MCP-Protocol-Version: 2026-07-28' -H 'Mcp-Method: tools/call' -H 'Mcp-Name: org_update'
expect_code "read key on write tool" 403
scope_error="$(json_field "error.data.error")"
if [[ "$scope_error" != "insufficient_scope" ]]; then
    fail "read key on write tool" "expected insufficient_scope error"
fi
note "read key on write tool -> 403"

code="$(curl -sS -o "$body_file" -w '%{http_code}' --config "$header_file" \
    -X GET "$rest/admin/v1/orgs" 2>"$work/curl-error")" || fail "MCP key on REST" "request failed"
if [[ "$code" != "401" ]]; then
    fail "MCP key on REST" "expected HTTP 401, got HTTP $code"
fi
note "MCP key on REST -> 401"

printf 'mcp-smoke: OK endpoint=%s\n' "$endpoint"
