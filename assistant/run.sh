#!/usr/bin/env bash
set -euo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$HERE/.." && pwd)"
CONSOLE="$ROOT/console"
TARGET_DIR="$ROOT/target"
if command -v cargo >/dev/null 2>&1 || [[ -x "${HOME}/.cargo/bin/cargo" ]]; then
    TARGET_DIR="$(cd "$ROOT" && PATH="${HOME}/.cargo/bin:${PATH}" cargo metadata --no-deps --format-version 1 2>/dev/null | python3 -c 'import json,sys; print(json.load(sys.stdin)["target_directory"])' 2>/dev/null || echo "$ROOT/target")"
fi
POPH_BIN="${POPH_BIN:-$TARGET_DIR/debug/poph}"
PILOT_PORT="${PILOT_PORT:-18494}"
STUB_PORT="${STUB_PORT:-18999}"
PROXY_PORT="${PROXY_PORT:-18998}"
MODE="run"
STUB="0"
ONLY=""
DETACH="0"

usage() {
    cat <<'EOF'
Usage: bash assistant/run.sh [--check] [--detach] [--stub] [--scenario ID]

  --check       validate scenarios.yaml and print the summary without calling the model
  --detach      relaunch the full evaluation with nohup and print the log path
  --stub        use the local stub model instead of the real model
  --scenario    run one scenario id
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --check) MODE="check"; shift ;;
        --detach) DETACH="1"; shift ;;
        --stub) STUB="1"; shift ;;
        --scenario) ONLY="$2"; shift 2 ;;
        --run) shift ;;
        -h|--help) usage; exit 0 ;;
        *) echo "unknown argument: $1" >&2; usage >&2; exit 2 ;;
    esac
done

check_scenarios() {
    python3 - "$HERE/scenarios.yaml" "$HERE/instructions.md" <<'PY'
import sys
import yaml

scenarios_path, instructions_path = sys.argv[1], sys.argv[2]
with open(scenarios_path, encoding="utf-8") as source:
    data = yaml.safe_load(source)
with open(instructions_path, encoding="utf-8") as source:
    instructions = source.read()

errors = []
scenarios = data.get("scenarios") if isinstance(data, dict) else None
if not isinstance(scenarios, list):
    print("scenarios.yaml: `scenarios` must be a list", file=sys.stderr)
    raise SystemExit(1)
if len(instructions.strip()) == 0:
    errors.append("instructions.md is empty")
if len(scenarios) != 20:
    errors.append(f"expected 20 scenarios, found {len(scenarios)}")

required = {"id", "goal", "screen", "route", "bucket", "steps", "success"}
state_keys = {"state_contains", "tray_affordances", "tray_min", "resource_contains", "route_contains"}
screens = {
    "agents.instructions",
    "agents.knowledge",
    "channels",
    "products",
    "team",
    "company",
    "inbox.list",
    "inbox.conversation",
}
seen = set()
used_screens = set()
buckets = {"read": 0, "prepare": 0, "commit": 0}
commits = []
for index, scenario in enumerate(scenarios, start=1):
    if not isinstance(scenario, dict):
        errors.append(f"scenario {index} is not an object")
        continue
    missing = required - set(scenario)
    if missing:
        errors.append(f"scenario {index}: missing {sorted(missing)}")
        continue
    sid = scenario["id"]
    if sid in seen:
        errors.append(f"scenario {sid}: duplicated id")
    seen.add(sid)
    used_screens.add(scenario["screen"])
    bucket = scenario["bucket"]
    if bucket not in buckets:
        errors.append(f"scenario {sid}: unknown bucket {bucket}")
        continue
    buckets[bucket] += 1
    success = scenario.get("success") or {}
    if not any(key in success for key in state_keys):
        errors.append(f"scenario {sid}: success has no state assertion")
    if bucket == "commit":
        commits.append(sid)
        if "tray_affordances" not in success and "tray_min" not in success:
            errors.append(f"scenario {sid}: a commit must assert a tray item")
    if bucket == "prepare" and success.get("no_tray") is not True:
        errors.append(f"scenario {sid}: a prepare must assert no tray item")
    if not scenario["steps"]:
        errors.append(f"scenario {sid}: steps is empty")
    if not str(scenario["route"]).startswith("/orgs/"):
        errors.append(f"scenario {sid}: route must start with /orgs/")

if buckets["commit"] < 6:
    errors.append(f"expected at least 6 commit scenarios, found {buckets['commit']}")
missing_screens = screens - used_screens
if missing_screens:
    errors.append(f"screens without a scenario: {sorted(missing_screens)}")

print(f"scenarios: {len(scenarios)}")
print(f"read: {buckets['read']}  prepare: {buckets['prepare']}  commit: {buckets['commit']}")
print(f"commit scenarios: {', '.join(commits)}")
print(f"screens: {', '.join(sorted(used_screens))}")
if errors:
    for error in errors:
        print(f"invalid: {error}", file=sys.stderr)
    raise SystemExit(1)
print("ok: scenarios.yaml is valid")
PY
}

if [[ "$MODE" == "check" ]]; then
    check_scenarios
    exit 0
fi

if [[ "$DETACH" == "1" ]]; then
    RUN_DIR="$HERE/logs/$(date +%Y%m%d-%H%M%S)"
    mkdir -p "$RUN_DIR"
    LOG="$RUN_DIR/run.log"
    ARGS=(--run)
    [[ "$STUB" == "1" ]] && ARGS+=(--stub)
    [[ -n "$ONLY" ]] && ARGS+=(--scenario "$ONLY")
    PILOT_RUN_DIR="$RUN_DIR" nohup bash "$0" "${ARGS[@]}" > "$LOG" 2>&1 &
    PID=$!
    printf '%s\n' "$PID" > "$RUN_DIR/run.pid"
    printf '%s\n' "$LOG" > "$HERE/logs/last.log.path"
    printf '%s\n' "$RUN_DIR" > "$HERE/logs/last.run.path"
    printf 'detached pid %s\n' "$PID"
    printf 'log %s\n' "$LOG"
    printf 'results %s\n' "$RUN_DIR/results.md"
    exit 0
fi

check_scenarios

RUN_DIR="${PILOT_RUN_DIR:-$(mktemp -d /tmp/pb2-eval.XXXXXX)}"
mkdir -p "$RUN_DIR"
RESULT_FILE="$RUN_DIR/results.md"
JSON_FILE="$RUN_DIR/results.json"
SCENARIOS_JSON="$RUN_DIR/scenarios.json"
MODEL_MODE="real"
SERVER_PID=""
STUB_PID=""
PROXY_PID=""

log() {
    printf '%s %s\n' "$(date -Is)" "$*"
}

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

if [[ ! -f "$CONSOLE/dist/index.html" ]]; then
    log "building the console"
    (cd "$CONSOLE" && pnpm install --frozen-lockfile && pnpm build)
fi
log "building $POPH_BIN"
(cd "$ROOT" && PATH="${HOME}/.cargo/bin:${PATH}" cargo build -p poph)

if [[ "$STUB" == "1" ]]; then
    MODEL_MODE="stub"
    export PILOT_STUB_KEY="stub-key"
    python3 "$HERE/pilot/stub_model.py" &
    STUB_PID=$!
    LLM_URL_BASE="http://127.0.0.1:$STUB_PORT/v1"
    LLM_KEY_ENV="PILOT_STUB_KEY"
    LLM_MODEL="stub"
elif [[ -n "${PILOT_LLM_URL:-}" ]]; then
    LLM_URL_BASE="$PILOT_LLM_URL"
    LLM_KEY_ENV="${PILOT_LLM_KEY_ENV:?set PILOT_LLM_KEY_ENV with PILOT_LLM_URL}"
    LLM_MODEL="${PILOT_MODEL:-deepseek-v4.1-flash}"
elif [[ -n "${OPENCODE_GO_API_KEY:-}" ]]; then
    python3 "$HERE/pilot/opencode_proxy.py" &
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

mkdir -p "$RUN_DIR/data"
export POPH_CIPHER_KEY="$(head -c 32 /dev/urandom | base64)"

TOKEN_JSON="$("$POPH_BIN" token global --label pb2-eval --json)"
TOKEN="$(printf '%s' "$TOKEN_JSON" | python3 -c 'import json,sys; print(json.load(sys.stdin)["valor_do_token"])')"
TOKEN_HASH="$(printf '%s' "$TOKEN_JSON" | python3 -c 'import json,sys; print(json.load(sys.stdin)["hash"])')"

cat > "$RUN_DIR/poph.toml" <<EOF
[server]
address = "127.0.0.1"
port = $PILOT_PORT

[data]
directory = "$RUN_DIR/data"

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
instructions_file = "$HERE/instructions.md"
call_limit = 12
call_timeout_ms = 10000
reauth_max_age_s = 300
token_budget = 800

[auth]
mode = "token"

[admin]
global_tokens = [
  { label = "pb2-eval", hash = "$TOKEN_HASH" },
]
EOF

python3 - "$HERE/scenarios.yaml" "$SCENARIOS_JSON" "$ONLY" <<'PY'
import json
import sys
import yaml

with open(sys.argv[1], encoding="utf-8") as source:
    data = yaml.safe_load(source)
only = [value for value in sys.argv[3].split(",") if value]
if only:
    data["scenarios"] = [scenario for scenario in data["scenarios"] if scenario["id"] in only]
if not data["scenarios"]:
    raise SystemExit(f"unknown scenario: {only}")
with open(sys.argv[2], "w", encoding="utf-8") as target:
    json.dump(data, target, ensure_ascii=False, indent=2)
PY

log "starting the Harness on 127.0.0.1:$PILOT_PORT (mode=$MODEL_MODE)"
"$POPH_BIN" --config "$RUN_DIR/poph.toml" serve > "$RUN_DIR/serve.log" 2>&1 &
SERVER_PID=$!
BASE="http://127.0.0.1:$PILOT_PORT"
for _ in $(seq 1 120); do
    if curl -fsS "$BASE/healthz" >/dev/null 2>&1; then
        break
    fi
    if ! kill -0 "$SERVER_PID" 2>/dev/null; then
        log "the Harness stopped before becoming healthy"
        tail -60 "$RUN_DIR/serve.log"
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

id_of() {
    python3 -c 'import json,sys; print(json.load(sys.stdin)["id"])'
}

ORG="$(api POST /admin/v1/orgs '{"name":"Pilot Dentistry","slug":"pilot-dentistry","config":{"description":"Pilot Dentistry is a dental clinic in Brazil that serves families and offers preventive care, orthodontics and cosmetic dentistry."}}' | id_of)"
AGENT="$(api POST "/admin/v1/orgs/$ORG/agents" '{"name":"Pilot Assistant","slug":"pilot-assistant","description":"Assistant for the evaluation"}' | id_of)"
INSTRUCTIONS='{"structured":{"identity":{"name":"Pilot Assistant","role":"Attendant","company":"Pilot Dentistry","company_description":"Dental clinic in Brazil."},"principles":[{"rule":"never quote a price outside the catalog","fallback_action":"say_dont_know"}],"scope":{"does":"Welcome to Pilot Dentistry. I can book appointments, answer questions about opening hours, insurance and prices, and hand you to a person when you ask.","does_not":"gives medical advice or promises a treatment result before the dentist evaluates the patient.","handoff":{"department_id":"","reasons":[]}},"flow_steps":[],"tone":{"language":"pt-BR","style":"professional","emoji_policy":"moderate","format":"simple_lists","extra_restrictions":""},"tools":[{"name":"consultar_base","enabled":true,"when_to_use":"question about opening hours"},{"name":"transferir","enabled":true,"when_to_use":"the person asks for a human"}],"extra_instructions":""}}'
api POST "/admin/v1/orgs/$ORG/agents/$AGENT/instructions" "$INSTRUCTIONS" >/dev/null

KNOWLEDGE_GROUPS=()
for name in "Store policies" "Frequently asked questions" "Insurance plans" "Opening hours" "Payment methods" "Customer FAQs"; do
    GROUP="$(api POST "/admin/v1/orgs/$ORG/knowledge" "{\"name\":\"$name\",\"description\":\"Reference material\"}" | id_of)"
    KNOWLEDGE_GROUPS+=("$GROUP")
    api POST "/admin/v1/orgs/$ORG/agents/$AGENT/knowledge/$GROUP" >/dev/null
done
api POST "/admin/v1/orgs/$ORG/knowledge/${KNOWLEDGE_GROUPS[0]}/items" '{"title":"Delivery deadline","content":"The delivery deadline for the countryside is up to eight business days; the capital receives it within three business days after payment confirmation.","tags":["delivery"],"position":0}' >/dev/null

AGENTS=("$AGENT")
for number in 2 3 4 5 6; do
    EXTRA="$(api POST "/admin/v1/orgs/$ORG/agents" "{\"name\":\"Pilot Assistant $number\",\"slug\":\"pilot-assistant-$number\",\"description\":\"Evaluation assistant $number\"}" | id_of)"
    AGENTS+=("$EXTRA")
done
for extra in "${AGENTS[@]}"; do
    api POST "/admin/v1/orgs/$ORG/agents/$extra/integrations" '{"kind":"whatsapp"}' >/dev/null
done

CATEGORY="$(api POST "/admin/v1/orgs/$ORG/categories" '{"name":"Consultations","description":"Dental consultations"}' | id_of)"
api POST "/admin/v1/orgs/$ORG/products" "{\"category_id\":\"$CATEGORY\",\"name\":\"Dental cleaning\",\"aliases\":[],\"description\":\"Prophylaxis and polishing.\",\"price_text\":\"180.00\",\"price_cents\":18000,\"unit\":\"session\",\"includes\":\"\",\"excludes\":\"\",\"conditions\":\"\",\"tags\":[\"cleaning\"]}" >/dev/null
api POST "/admin/v1/orgs/$ORG/products" "{\"category_id\":\"$CATEGORY\",\"name\":\"Dental whitening\",\"aliases\":[],\"description\":\"In-office whitening.\",\"price_text\":\"450.00\",\"price_cents\":45000,\"unit\":\"session\",\"includes\":\"\",\"excludes\":\"\",\"conditions\":\"\",\"tags\":[\"whitening\"]}" >/dev/null

api POST "/admin/v1/orgs/$ORG/departments" '{"name":"Reception","description":"Front desk and scheduling"}' >/dev/null
api POST "/admin/v1/orgs/$ORG/departments" '{"name":"Billing","description":"Invoices and payments"}' >/dev/null

CONVERSATION=""
for number in 1 2 3 4 5 6; do
    CREATED="$(api POST "/admin/v1/orgs/$ORG/agents/$AGENT/adapter-conversations" "{\"channel\":\"pilot\",\"external_ref\":\"pb2-eval-$number\",\"create_case\":false}" | id_of)"
    if [[ -z "$CONVERSATION" ]]; then
        CONVERSATION="$CREATED"
    fi
done
api POST "/admin/v1/orgs/$ORG/adapter-conversations/$CONVERSATION/messages" '{"text":"Hello, I would like to check my order.","origin":"customer","idempotency_key":"pb2-eval-1"}' >/dev/null
api POST "/admin/v1/orgs/$ORG/adapter-conversations/$CONVERSATION/messages" '{"text":"Can you tell me when it will arrive?","origin":"customer","idempotency_key":"pb2-eval-2"}' >/dev/null

log "org=$ORG agent=$AGENT conversation=$CONVERSATION"
log "running the scenarios with model=$LLM_MODEL"

PILOT_BASE_URL="$BASE" \
PILOT_TOKEN="$TOKEN" \
PILOT_ORG="$ORG" \
PILOT_AGENT="$AGENT" \
PILOT_CONVERSATION="$CONVERSATION" \
PILOT_SCENARIOS="$SCENARIOS_JSON" \
PILOT_RESULTS="$RESULT_FILE" \
PILOT_JSON="$JSON_FILE" \
PILOT_MODEL="$LLM_MODEL" \
PILOT_ONLY="$ONLY" \
ASSISTANT_MODEL="$MODEL_MODE" \
node "$HERE/pilot/pilot.mjs"

log "results written to $RESULT_FILE"
log "run directory $RUN_DIR"
cat "$RESULT_FILE"
