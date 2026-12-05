#!/usr/bin/env bash
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/../.." && pwd)"
CONSOLE="$ROOT/console"
TARGET_DIR="$ROOT/target"
if command -v cargo >/dev/null 2>&1 || [[ -x "${HOME}/.cargo/bin/cargo" ]]; then
    TARGET_DIR="$(cd "$ROOT" && PATH="${HOME}/.cargo/bin:${PATH}" cargo metadata --no-deps --format-version 1 2>/dev/null | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])' 2>/dev/null || echo "$ROOT/target")"
fi
POPH_BIN="${POPH_BIN:-$TARGET_DIR/debug/poph}"
PILOT_PORT="${PILOT_PORT:-18494}"
STUB_PORT="${STUB_PORT:-18999}"
WORKDIR="${PILOT_WORKDIR:-$(mktemp -d /tmp/pb2-pilot.XXXXXX)}"
RESULT_FILE="$HERE/RESULTS.md"
JSON_FILE="$WORKDIR/results.json"
SCENARIOS_JSON="$WORKDIR/scenarios.json"
MODE="${ASSISTANT_MODEL:-real}"
PROXY_PORT="${PROXY_PORT:-18998}"
SERVER_PID=""
STUB_PID=""
PROXY_PID=""

cleanup() {
    if [[ -n "$SERVER_PID" ]] && kill -0 "$SERVER_PID" 2>/dev/null; then
        kill "$SERVER_PID" 2>/dev/null || true
        wait "$SERVER_PID" 2>/dev/null || true
    fi
    if [[ -n "$STUB_PID" ]] && kill -0 "$STUB_PID" 2>/dev/null; then
        kill "$STUB_PID" 2>/dev/null || true
        wait "$STUB_PID" 2>/dev/null || true
    fi
    if [[ -n "$PROXY_PID" ]] && kill -0 "$PROXY_PID" 2>/dev/null; then
        kill "$PROXY_PID" 2>/dev/null || true
        wait "$PROXY_PID" 2>/dev/null || true
    fi
}
trap cleanup EXIT

log() {
    printf '%s %s\n' "$(date -Is)" "$*"
}

if [[ ! -x "$POPH_BIN" ]]; then
    log "building $POPH_BIN"
    (cd "$ROOT" && PATH="${HOME}/.cargo/bin:${PATH}" cargo build -p poph)
fi
if [[ ! -f "$CONSOLE/dist/index.html" ]]; then
    log "building the console"
    (cd "$CONSOLE" && pnpm install --frozen-lockfile && pnpm build)
fi

if [[ "$MODE" == "stub" ]]; then
    export PILOT_STUB_KEY="stub-key"
    python3 "$HERE/stub_model.py" &
    STUB_PID=$!
    LLM_URL_BASE="http://127.0.0.1:$STUB_PORT/v1"
    LLM_KEY_ENV="PILOT_STUB_KEY"
    LLM_MODEL="stub"
elif [[ -n "${PILOT_LLM_URL:-}" ]]; then
    LLM_URL_BASE="$PILOT_LLM_URL"
    LLM_KEY_ENV="${PILOT_LLM_KEY_ENV:?set PILOT_LLM_KEY_ENV with PILOT_LLM_URL}"
    LLM_MODEL="${PILOT_MODEL:-deepseek-v4.1-flash}"
elif [[ -n "${OPENCODE_GO_API_KEY:-}" ]]; then
    python3 "$HERE/opencode_proxy.py" &
    PROXY_PID=$!
    for _ in $(seq 1 40); do
        if curl -fsS "http://127.0.0.1:$PROXY_PORT/healthz" >/dev/null 2>&1; then
            break
        fi
        sleep 0.25
    done
    LLM_URL_BASE="http://127.0.0.1:$PROXY_PORT/v1"
    LLM_KEY_ENV="OPENCODE_GO_API_KEY"
    LLM_MODEL="deepseek-v4.1-flash"
elif [[ -n "${DEEPSEEK_API_KEY:-}" ]]; then
    LLM_URL_BASE="${DEEPSEEK_URL_BASE:-https://api.deepseek.com/v1}"
    LLM_KEY_ENV="DEEPSEEK_API_KEY"
    LLM_MODEL="deepseek-v4.1-flash"
else
    log "missing model key: set DEEPSEEK_API_KEY, OPENCODE_GO_API_KEY or PILOT_LLM_URL/PILOT_LLM_KEY_ENV"
    exit 2
fi

mkdir -p "$WORKDIR/data"
export POPH_CIPHER_KEY="$(head -c 32 /dev/urandom | base64)"

TOKEN_JSON="$("$POPH_BIN" token global --label pb2-pilot --json)"
TOKEN="$(printf '%s' "$TOKEN_JSON" | python3 -c 'import json,sys; print(json.load(sys.stdin)["valor_do_token"])')"
TOKEN_HASH="$(printf '%s' "$TOKEN_JSON" | python3 -c 'import json,sys; print(json.load(sys.stdin)["hash"])')"

cat > "$WORKDIR/assistant.md" <<'EOF'
You operate the console together with the person. Treat the portrait as the only source of ids and labels.
Use one compact ui_act batch per request. Never invent a field or a button. Every commit waits for the tray.
Answer in the language of the person.
EOF

cat > "$WORKDIR/poph.toml" <<EOF
[server]
address = "127.0.0.1"
port = $PILOT_PORT

[data]
directory = "$WORKDIR/data"

[log]
level = "info"
format = "readable"

[retention]
days = 30

[llm]
provider = "openai_compativel"
url_base = "$LLM_URL_BASE"
key_env = "$LLM_KEY_ENV"
model = "$LLM_MODEL"
model_turn_refusal = false

[assistant]
enabled = true
model = "$LLM_MODEL"
instructions_file = "$WORKDIR/assistant.md"
call_limit = 1
call_timeout_ms = 4000
reauth_max_age_s = 300
token_budget = 800

[auth]
mode = "token"

[admin]
global_tokens = [
  { label = "pb2-pilot", hash = "$TOKEN_HASH" },
]
EOF

python3 - <<'PY' "$HERE/scenarios.yaml" "$SCENARIOS_JSON"
import json
import sys
import yaml

with open(sys.argv[1], encoding="utf-8") as source:
    data = yaml.safe_load(source)
with open(sys.argv[2], "w", encoding="utf-8") as target:
    json.dump(data, target, ensure_ascii=False, indent=2)
PY

log "starting the Harness on 127.0.0.1:$PILOT_PORT (mode=$MODE)"
"$POPH_BIN" --config "$WORKDIR/poph.toml" serve > "$WORKDIR/serve.log" 2>&1 &
SERVER_PID=$!
BASE="http://127.0.0.1:$PILOT_PORT"
for _ in $(seq 1 120); do
    if curl -fsS "$BASE/healthz" >/dev/null 2>&1; then
        break
    fi
    if ! kill -0 "$SERVER_PID" 2>/dev/null; then
        log "the Harness stopped before becoming healthy"
        tail -60 "$WORKDIR/serve.log"
        exit 1
    fi
    sleep 0.5
done
curl -fsS "$BASE/healthz" >/dev/null

api() {
    local method="$1" path="$2" body="${3:-}"
    if [[ -n "$body" ]]; then
        curl -fsS -X "$method" -H "authorization: Bearer $TOKEN" -H "content-type: application/json" -d "$body" "$BASE$path"
    else
        curl -fsS -X "$method" -H "authorization: Bearer $TOKEN" "$BASE$path"
    fi
}

ORG="$(api POST /admin/v1/orgs '{"name":"Pilot Dentistry","slug":"pilot-dentistry"}' | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])')"
AGENT="$(api POST "/admin/v1/orgs/$ORG/agents" '{"name":"Pilot Assistant","slug":"pilot-assistant","description":"Pilot assistant for PB2-08"}' | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])')"
INSTRUCTIONS='{"structured":{"identity":{"name":"Pilot Assistant","role":"Attendant","company":"Pilot Dentistry","company_description":"Dental clinic in Sao Paulo."},"principles":[{"rule":"never quote a price outside the catalog","fallback_action":"say_dont_know"}],"scope":{"does":"books appointments and answers questions about opening hours, insurance and prices","does_not":"gives medical advice","handoff":{"department_id":"","reasons":[]}},"flow_steps":[],"tone":{"language":"pt-BR","style":"professional","emoji_policy":"moderate","format":"simple_lists","extra_restrictions":""},"tools":[{"name":"consultar_base","enabled":true,"when_to_use":"question about opening hours"},{"name":"transferir","enabled":true,"when_to_use":"the person asks for a human"}],"extra_instructions":""}}'
api POST "/admin/v1/orgs/$ORG/agents/$AGENT/instructions" "$INSTRUCTIONS" >/dev/null
GROUP="$(api POST "/admin/v1/orgs/$ORG/knowledge" '{"name":"Store policies","description":"Delivery and shipping"}' | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])')"
api POST "/admin/v1/orgs/$ORG/knowledge/$GROUP/items" '{"title":"Delivery deadline","content":"The delivery deadline for the countryside is up to 8 business days.","tags":["delivery"],"position":0}' >/dev/null
api POST "/admin/v1/orgs/$ORG/agents/$AGENT/knowledge/$GROUP" >/dev/null
CONVERSATION="$(api POST "/admin/v1/orgs/$ORG/agents/$AGENT/adapter-conversations" '{"channel":"pilot","external_ref":"pb2-pilot","create_case":false}' | python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])')"

log "org=$ORG agent=$AGENT conversation=$CONVERSATION"
log "running the 10 pilot scenarios"

PILOT_BASE_URL="$BASE" \
PILOT_TOKEN="$TOKEN" \
PILOT_ORG="$ORG" \
PILOT_AGENT="$AGENT" \
PILOT_CONVERSATION="$CONVERSATION" \
PILOT_SCENARIOS="$SCENARIOS_JSON" \
PILOT_RESULTS="$RESULT_FILE" \
PILOT_JSON="$JSON_FILE" \
PILOT_MODEL="$LLM_MODEL" \
ASSISTANT_MODEL="$MODE" \
node "$HERE/pilot.mjs"

log "results written to $RESULT_FILE"
cat "$RESULT_FILE"
