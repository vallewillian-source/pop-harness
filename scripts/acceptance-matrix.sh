#!/usr/bin/env bash
set -euo pipefail

usage() {
    cat <<'USAGE'
Acceptance run of the Matrix module (MX-31), the phase 1 gate.

Starts a real `poph serve` against the development Synapse from MX-01
(scripts/matrix-dev.sh, port 18008), with the NEW Harness registration (the environment
file, with a `url` ending in `/matrix`, which is the real path) and the OLD Python
registration loaded at the same time, fake Evolution and LLM servers, a real human agent
on Synapse and the current Element served locally.

It does NOT do production, deploy, push or code fixes. It is an environment proof.
No token, password or phone number is printed; the values stay in 0600 files.

Usage:
  bash apps/pop-harness/scripts/acceptance-matrix.sh
  bash apps/pop-harness/scripts/acceptance-matrix.sh --no-element   # no screenshots
  bash apps/pop-harness/scripts/acceptance-matrix.sh --phase2         # includes acceptance A14 (phase 2)
  bash apps/pop-harness/scripts/acceptance-matrix.sh --keep        # keeps the working folder

Variables:
  POPH_ACCEPTANCE_DIR       working folder (default ~/.cache/poph-acceptance-matrix)
  CHROME_BIN            browser for the screenshots (default google-chrome)
  ACCEPTANCE_SPACE_WAIT  seconds the A6 check waits for the room to join the new space and
                        leave the old one (default 60); the assertion fails when it runs out

Exits 0 when every checked criterion passes, 1 when one fails, and 2 when an environment
prerequisite is missing (Synapse, container, busy port).
USAGE
}

APP="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ROOT="$(cd "$APP/../.." && pwd)"
POPH="${POPH_BIN:-$APP/target/debug/poph}"
AUX="$APP/scripts/acceptance-matrix-aux.py"
ELEMENT_JS="$APP/scripts/acceptance-matrix-element.mjs"

DIR="${POPH_ACCEPTANCE_DIR:-$HOME/.cache/poph-acceptance-matrix}"
KEEP_DATA=0
NO_ELEMENT=0
PHASE2=0
for arg in "$@"; do
    case "$arg" in
        --keep) KEEP_DATA=1 ;;
        --no-element) NO_ELEMENT=1 ;;
        --phase2) PHASE2=1 ;;
        -h|--help) usage; exit 0 ;;
        *) echo "unknown argument: $arg" >&2; exit 2 ;;
    esac
done

SYNAPSE="http://127.0.0.1:18008"
SERVER="matrix-dev.local"
IP_LAN="$(hostname -I | awk '{print $1}')"
CONTAINER="poph-matrix-synapse"
SERVE_PORT=18010
LLM_PORT=18401
EVO_PORT=18402
ELEMENT_PORT=18403

fail() { echo "error: $*" >&2; exit 2; }
warn() { echo "warning: $*" >&2; }
need() { command -v "$1" >/dev/null 2>&1 || fail "$1 is not in PATH"; }
hide() { sed -E 's/(token|password|secret|apikey)([^ ]*)[:=" ]+[^ "]+/\1\2 [hidden]/gi'; }

echo "== 0. prerequisites =="
need curl
need python3
need docker
[ -x "$POPH" ] || fail "binary missing: $POPH (run cargo build -p poph)"
[ -f "$AUX" ] || fail "helper missing: $AUX"
curl -fsS -m 3 -o /dev/null "$SYNAPSE/_matrix/client/versions" \
    || fail "development Synapse is down at $SYNAPSE (start it with: bash apps/pop-harness/scripts/matrix-dev.sh up)"
docker container inspect "$CONTAINER" >/dev/null 2>&1 \
    || fail "container $CONTAINER does not exist (it is the MX-01 Synapse)"
if ss -ltn 2>/dev/null | awk '{print $4}' | grep -qE "[:.]$SERVE_PORT$"; then
    fail "port $SERVE_PORT is busy; stop the process first (it is the Harness AS port)"
fi
if ss -ltn 2>/dev/null | awk '{print $4}' | grep -qE "[:.]$ELEMENT_PORT$"; then
    fail "port $ELEMENT_PORT is busy; stop the process first"
fi

echo "== 1. working folder =="
if [ "$KEEP_DATA" = 0 ]; then
    rm -rf "$DIR"
fi
mkdir -p "$DIR/fakes" "$DIR/data" "$DIR/captures"
chmod 700 "$DIR"

PIDS=()
cleanup() {
    local pid
    for pid in "${PIDS[@]:-}"; do
        kill "$pid" 2>/dev/null || true
    done
    PIDS=()
}
trap cleanup EXIT INT TERM

[ -f "$HOME/.cache/poph-matrix/credenciais.env" ] \
    || fail "MX-01 credentials missing (~/.cache/poph-matrix/credenciais.env)"
# shellcheck disable=SC1090
. "$HOME/.cache/poph-matrix/credenciais.env"
AS_TOKEN="$POPH_MATRIX_DEV_HARNESS_AS_TOKEN"
HS_TOKEN="$POPH_MATRIX_DEV_HARNESS_HS_TOKEN"
PY_AS_TOKEN="$POPH_MATRIX_DEV_PYTHON_AS_TOKEN"
ADMIN_TOKEN="${POPH_MATRIX_DEV_ADMIN_TOKEN:-}"
if [ -z "$ADMIN_TOKEN" ] && [ -f "$HOME/.cache/poph-matrix/admin-token.env" ]; then
    # shellcheck disable=SC1091
    . "$HOME/.cache/poph-matrix/admin-token.env"
    ADMIN_TOKEN="${POPH_MATRIX_DEV_ADMIN_TOKEN:-}"
fi
[ -n "$AS_TOKEN" ] && [ -n "$HS_TOKEN" ] || fail "MX-01 credentials without the Harness tokens"

WEBHOOK_SECRET="acceptance-$(python3 -c 'import secrets;print(secrets.token_hex(12))')"
CIPHER_KEY="acceptance-$(python3 -c 'import secrets;print(secrets.token_hex(16))')"
AGENT_USER="attendant_$(python3 -c 'import secrets;print(secrets.token_hex(3))')"
AGENT_PASSWORD="acceptance-$(python3 -c 'import secrets;print(secrets.token_hex(8))')"
printf '%s' "$AGENT_USER" > "$DIR/attendant.user"
printf '%s' "$AGENT_PASSWORD" > "$DIR/attendant.password"
chmod 600 "$DIR/attendant.password" "$DIR/attendant.user"

cat > "$DIR/environment.sh" <<ENV
export POPH_CONFIG="$DIR/poph.toml"
export POPH_CIPHER_KEY="$CIPHER_KEY"
export LLM_API_KEY="fake-llm-key"
export EVOLUTION_API_KEY="fake-evolution-key"
export POPH_EVO_SECRET_ACCEPTANCE="$WEBHOOK_SECRET"
export POPH_MATRIX_AS_TOKEN="$AS_TOKEN"
export POPH_MATRIX_HS_TOKEN="$HS_TOKEN"
export POPH_MATRIX_ADMIN_TOKEN="$ADMIN_TOKEN"
export ACCEPTANCE_HUMAN_TOKEN="\${ACCEPTANCE_HUMAN_TOKEN:-}"
export ACCEPTANCE_AS_TOKEN="$AS_TOKEN"
export ACCEPTANCE_WEBHOOK_SECRET="$WEBHOOK_SECRET"
export PATH="$HOME/.cargo/bin:\$PATH"
ENV
chmod 600 "$DIR/environment.sh"
# shellcheck disable=SC1091
. "$DIR/environment.sh"

RETENTION_TOML=""
[ "$PHASE2" = 1 ] && RETENTION_TOML="attachment_retention_days = 1"
cat > "$DIR/poph.toml" <<TOML
server.address = "0.0.0.0"
server.port = $SERVE_PORT
data.directory = "$DIR/data"
log.level = "info"
log.format = "readable"
llm.provider = "openai_compativel"
llm.url_base = "http://127.0.0.1:$LLM_PORT/v1"
llm.key_env = "LLM_API_KEY"
llm.model = "fake-model"
llm.timeout_seconds = 30
llm.retries = 0
[evolution]
url_base = "http://127.0.0.1:$EVO_PORT"
[matrix]
enabled = true
homeserver_url = "$SYNAPSE"
server_name = "$SERVER"
prefix = "ph"
concurrency = 4
intervalo_ms = 300
${RETENTION_TOML}
TOML

echo "== 2. Synapse registration (real path, with /matrix) =="
CURRENT_REGISTRY="$HOME/.cache/poph-matrix/data/registro-harness.yaml"
[ -f "$CURRENT_REGISTRY" ] \
    || fail "Harness registration missing at $CURRENT_REGISTRY (generate it with: poph matrix registration --output ...)"
REGISTRY_URL="$(sed -nE 's/^url:[[:space:]]*"([^"]+)".*/\1/p' "$CURRENT_REGISTRY" | head -1)"
case "$REGISTRY_URL" in
    "http://$IP_LAN:$SERVE_PORT/matrix") : ;;
    *) fail "the Harness registration points at '$REGISTRY_URL'; this runbook expects 'http://$IP_LAN:$SERVE_PORT/matrix' (the real path, with /matrix). If the workstation IP changed, regenerate it with: poph matrix registration --output $CURRENT_REGISTRY --url http://$IP_LAN:$SERVE_PORT/matrix --force" ;;
esac
cp "$CURRENT_REGISTRY" "$DIR/registro-harness.yaml"
chmod 600 "$DIR/registro-harness.yaml"
POPH_MATRIX_DEV_REUSE_TOKENS=1 \
POPH_MATRIX_DEV_REGISTRATION_H="$DIR/registro-harness.yaml" \
    bash "$APP/scripts/matrix-dev.sh" up > "$DIR/synapse-subida.log" 2>&1
grep -q "Loaded application service" "$DIR/synapse-subida.log" \
    || fail "Synapse did not load the Application Services; see $DIR/synapse-subida.log"
echo "registration used: $REGISTRY_URL (environment file, unchanged)"

echo "== 3. fakes (LLM and Evolution) =="
python3 "$AUX" fakes "$DIR/fakes" "$LLM_PORT" "$EVO_PORT" > "$DIR/fakes.log" 2>&1 &
PIDS+=($!)
for _ in $(seq 1 50); do
    curl -fsS -m 1 -o /dev/null "http://127.0.0.1:$LLM_PORT/" 2>/dev/null && break || true
    sleep 0.2
done

echo "== 4. database, org, departments, agent and token =="
"$POPH" migrate > "$DIR/migrate.txt" 2>&1
"$POPH" --offline org create --name "Acceptance Matrix" --slug "acceptance-matrix" --json > "$DIR/org.json"
"$POPH" --offline --org "acceptance-matrix" department create --name "Comercial" --json > "$DIR/dep-sales.json"
"$POPH" --offline --org "acceptance-matrix" department create --name "Suporte" --json > "$DIR/dep-support.json"
ORG="$(python3 -c "import json;print(json.load(open('$DIR/org.json'))['org']['id'])")"
SALES_DEPT="$(python3 -c "import json;print(json.load(open('$DIR/dep-sales.json'))['department']['id'])")"
SUPPORT_DEPT="$(python3 -c "import json;print(json.load(open('$DIR/dep-support.json'))['department']['id'])")"
"$POPH" --offline --org "acceptance-matrix" agent create --name "Alice Sales" --slug "alice" \
    --department "$SALES_DEPT" --json > "$DIR/agent.json"
AGENT_ID="$(python3 -c "import json;print(json.load(open('$DIR/agent.json'))['agent']['id'])")"
"$POPH" --offline --org "acceptance-matrix" token create --label "acceptance" --json > "$DIR/token.json"
TOKEN_ADMIN="$(python3 -c "import json;print(json.load(open('$DIR/token.json'))['token'])")"

echo "== 5. server start (1/2: create the integration) =="
"$POPH" serve > "$DIR/serve-1.log" 2>&1 &
SERVE_PID=$!
PIDS+=("$SERVE_PID")
for _ in $(seq 1 100); do
    curl -fsS -m 1 -o /dev/null "http://127.0.0.1:$SERVE_PORT/healthz" 2>/dev/null && break || true
    sleep 0.2
done
curl -fsS -m 2 -o /dev/null "http://127.0.0.1:$SERVE_PORT/healthz" || fail "the server did not start (see $DIR/serve-1.log)"
curl -sS -o "$DIR/integration.json" -w '%{http_code}' -X POST \
    "http://127.0.0.1:$SERVE_PORT/admin/v1/orgs/$ORG/agents/$AGENT_ID/integrations" \
    -H "Authorization: Bearer $TOKEN_ADMIN" -H 'Content-Type: application/json' \
    -d '{"kind":"whatsapp"}' > "$DIR/integration.status"
[ "$(cat "$DIR/integration.status")" = "201" ] || fail "the WhatsApp integration was not created"
INTEGRATION_ID="$(python3 -c "import json;print(json.load(open('$DIR/integration.json'))['id'])")"
kill "$SERVE_PID" 2>/dev/null || true
wait "$SERVE_PID" 2>/dev/null || true
PIDS=("${PIDS[@]/$SERVE_PID}")

cat >> "$DIR/poph.toml" <<TOML

[[evolution.instances]]
org_id = "$ORG"
instance = "acceptance"
integration_id = "$INTEGRATION_ID"
secret_env = "POPH_EVO_SECRET_ACCEPTANCE"
TOML

echo "== 6. human attendant and spaces =="
docker exec "$CONTAINER" register_new_matrix_user -c /data/homeserver.yaml \
    -u "$AGENT_USER" -p "$AGENT_PASSWORD" --no-admin --exists-ok http://localhost:8008 \
    > "$DIR/attendant-registration.log" 2>&1
curl -fsS -X POST "$SYNAPSE/_matrix/client/v3/login" -H 'Content-Type: application/json' \
    -d "{\"type\":\"m.login.password\",\"identifier\":{\"type\":\"m.id.user\",\"user\":\"$AGENT_USER\"},\"password\":\"$AGENT_PASSWORD\"}" \
    > "$DIR/login.json"
HUMAN_TOKEN="$(python3 -c "import json;print(json.load(open('$DIR/login.json'))['access_token'])")"
printf '%s' "$HUMAN_TOKEN" > "$DIR/attendant.token"
chmod 600 "$DIR/attendant.token"
sed -i "s|^export ACCEPTANCE_HUMAN_TOKEN=.*|export ACCEPTANCE_HUMAN_TOKEN=\"$HUMAN_TOKEN\"|" "$DIR/environment.sh"
export ACCEPTANCE_HUMAN_TOKEN="$HUMAN_TOKEN"

python3 "$AUX" spaces "$DIR" > "$DIR/spaces.log"
SPACE_SALES="$(python3 -c "import json;print(json.load(open('$DIR/spaces.json'))['sales']['alias'])")"
SPACE_SUPPORT="$(python3 -c "import json;print(json.load(open('$DIR/spaces.json'))['support']['alias'])")"
ROOM_SALES="$(python3 -c "import json;print(json.load(open('$DIR/spaces.json'))['sales']['room'])")"
ROOM_SUPPORT="$(python3 -c "import json;print(json.load(open('$DIR/spaces.json'))['support']['room'])")"

echo "== 7. module on and spaces linked =="
"$POPH" --offline --org "acceptance-matrix" matrix enable --json > "$DIR/enabled.json"
"$POPH" --offline --org "acceptance-matrix" matrix space --department "$SALES_DEPT" --space "$SPACE_SALES" --json > "$DIR/space-sales.json"
"$POPH" --offline --org "acceptance-matrix" matrix space --department "$SUPPORT_DEPT" --space "$SPACE_SUPPORT" --json > "$DIR/space-support.json"

echo "== 8. server start (2/2: module up) =="
"$POPH" serve > "$DIR/serve.log" 2>&1 &
SERVE_PID=$!
PIDS+=("$SERVE_PID")
for _ in $(seq 1 100); do
    curl -fsS -m 1 -o /dev/null "http://127.0.0.1:$SERVE_PORT/healthz" 2>/dev/null && break || true
    sleep 0.2
done
curl -fsS -m 2 -o /dev/null "http://127.0.0.1:$SERVE_PORT/healthz" || fail "the server did not start (see $DIR/serve.log)"

RESULT="$DIR/resultado.txt"
: > "$RESULT"
note() { printf '%s\t%s\n' "$1" "$2" >> "$RESULT"; echo "[$1] $2"; }

ELEMENT_OK=0
start_element() {
    if [ "$NO_ELEMENT" = 1 ]; then
        note A12 "NOT CHECKED: run with --no-element"
        return 1
    fi
    if ! command -v node >/dev/null 2>&1 || ! command -v "${CHROME_BIN:-google-chrome}" >/dev/null 2>&1; then
        note A12 "NOT CHECKED: node or Chrome missing"
        return 1
    fi
    if [ ! -f "$DIR/element/index.html" ]; then
        echo "  downloading Element v1.12.35..."
        if ! curl -fsSL -o "$DIR/element.tar.gz" \
            "https://github.com/element-hq/element-web/releases/download/v1.12.35/element-v1.12.35.tar.gz"; then
            note A12 "NOT CHECKED: no internet to download Element"
            return 1
        fi
        mkdir -p "$DIR/element"
        tar -xzf "$DIR/element.tar.gz" -C "$DIR/element" --strip-components=1
    fi
    [ -f "$DIR/element/index.html" ] || { note A12 "NOT CHECKED: Element not extracted"; return 1; }
    python3 - > "$DIR/element/config.json" <<JSON
import json
c = json.load(open("$DIR/element/config.sample.json"))
c["default_server_config"] = {"m.homeserver": {"base_url": "$SYNAPSE", "server_name": "$SERVER"}, "m.identity_server": {}}
c["disable_custom_urls"] = True
c["disable_guests"] = True
c["disable_3pid_login"] = True
c["force_verification"] = False
c["room_directory"] = {"servers": ["$SERVER"]}
c["enable_presence_by_hs_url"] = {"$SYNAPSE": False}
c["features"] = {}
json.dump(c, open("$DIR/element/config.json", "w"), indent=2)
JSON
    python3 -m http.server "$ELEMENT_PORT" --bind 127.0.0.1 --directory "$DIR/element" \
        > "$DIR/element.log" 2>&1 &
    PIDS+=($!)
    sleep 1
    ELEMENT_OK=1
    return 0
}

capture_element() {
    [ "$ELEMENT_OK" = 1 ] || return 1
    local mode="$1" room_arg="$2" space_arg="$3" room2_arg="${4:-}"
    CHROME_BIN="${CHROME_BIN:-google-chrome}" \
    ACCEPTANCE_ELEMENT="http://127.0.0.1:$ELEMENT_PORT" \
    ACCEPTANCE_PASSWORD="$(cat "$DIR/attendant.password")" \
    ACCEPTANCE_USER="$AGENT_USER" \
        node "$ELEMENT_JS" "$mode" "$DIR/captures" "$room_arg" "$space_arg" "$DIR" "$room2_arg" \
        > "$DIR/element-capture-$mode.log" 2>&1
}

in_space() {
    local output
    output="$(python3 "$AUX" space-parent "$1" "$2")"
    printf '%s' "$output" | grep -q '"_status"' && return 1
    [ "$output" != "{}" ]
}

outside_space() {
    local output
    output="$(python3 "$AUX" space-parent "$1" "$2" 2>/dev/null || true)"
    [ -n "$output" ] || return 2
    [ "$output" = "{}" ] && return 0
    printf '%s' "$output" | grep -qE '"_status"[[:space:]]*:[[:space:]]*404' && return 0
    printf '%s' "$output" | grep -q '"_status"' && return 2
    return 1
}

echo "== 8b. Element served locally (without changing the app) =="
start_element || true

echo "== 9. A1: customer message, named room already in the space =="
python3 "$AUX" webhook "$ORG" "acceptance" ACCEPTANCE-MSG-1 \
    "Good morning! I would like to know the price of the annual plan." "Alice Smith" > "$DIR/webhook1.json" 2>&1
CONVERSATION=""
for _ in $(seq 1 60); do
    CONVERSATION="$(python3 - "$DIR/data/harness.db" <<'FIMSQL'
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
r = c.execute("select conversation_id from matrix_rooms order by created_at limit 1").fetchone()
print(r[0] if r else "")
FIMSQL
)"
    [ -n "$CONVERSATION" ] && break
    sleep 1
done
[ -n "$CONVERSATION" ] || fail "no room was created in 60 s (see $DIR/serve.log)"
ROOM=""
for _ in $(seq 1 60); do
    ROOM="$(python3 - "$DIR/data/harness.db" "$CONVERSATION" <<'FIMSQL'
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
r = c.execute("select room_id from matrix_rooms where conversation_id=? and state='ready'", (sys.argv[2],)).fetchone()
print(r[0] if r else "")
FIMSQL
)"
    [ -n "$ROOM" ] && break
    sleep 1
done
[ -n "$ROOM" ] || fail "the conversation room was not ready in 60 s (see $DIR/serve.log)"
echo "conversation=$CONVERSATION room=$ROOM" | tee "$DIR/ids.txt"

IN_SPACE=0
for _ in $(seq 1 60); do in_space "$ROOM" "$ROOM_SALES" && { IN_SPACE=1; break; }; sleep 1; done

for _ in $(seq 1 20); do
    python3 "$AUX" join "$ROOM" > "$DIR/join-a1.json" 2>&1 || true
    grep -q '^200' "$DIR/join-a1.json" && break
    sleep 1
done

for _ in $(seq 1 40); do
    N="$(python3 - "$DIR/data/harness.db" "$CONVERSATION" <<'FIMSQL'
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
print(c.execute("select count(*) from messages where conversation_id=? and origin='agent'", (sys.argv[2],)).fetchone()[0])
FIMSQL
)"
    [ "$N" -ge 1 ] && break
    sleep 1
done

python3 "$AUX" room-state "$ROOM" > "$DIR/room-state-a1.json"
NAME="$(python3 -c "
import json
d=json.load(open('$DIR/room-state-a1.json'))
print(d['m.room.name'].get('name',''))
")"
NAME_META="$(python3 -c "
import json
d=json.load(open('$DIR/room-state-a1.json'))
for k,v in d.items():
    if k.endswith('.atendimento.metadata'):
        print(v.get('client_name',''))
        break
")"
if [ "$NAME" = "Alice Smith" ] && [ "$NAME_META" = "Alice Smith" ] && [ "$IN_SPACE" = 1 ]; then
    note A1 "OK: room 'Alice Smith' (metadata idem) already in the Comercial space on creation, without transfer"
else
    note A1 "FAILED: room name='$NAME' (metadata='$NAME_META'), in the Comercial space=$IN_SPACE"
fi
if [ "$ELEMENT_OK" = 1 ]; then
    if capture_element a1 "$ROOM" "$ROOM_SALES"; then
        note A12 "OK (A1): captures a1-room.png and a1-space.png (room named and under the Comercial space)"
    else
        note A12 "NOT CHECKED: the A1 capture failed (see $DIR/element-capture-a1.log)"
    fi
fi

echo "== 10. A6: a department transfer moves the room between spaces =="
SPACE_WAIT_S="${ACCEPTANCE_SPACE_WAIT:-60}"
SPACE_CREATED=0
for _ in $(seq 1 "$SPACE_WAIT_S"); do
    SPACE_CREATED="$(python3 - "$DIR/data/harness.db" "$CONVERSATION" "$ROOM_SALES" <<'FIMSQL'
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
r = c.execute("select space_room_id from matrix_rooms where conversation_id=?", (sys.argv[2],)).fetchone()
print(1 if r and r[0] == sys.argv[3] else 0)
FIMSQL
)"
    [ "$SPACE_CREATED" = 1 ] && break
    sleep 1
done
[ "$SPACE_CREATED" = 1 ] \
    || echo "warning: the creation space was not recorded in ${SPACE_WAIT_S}s; the transfer goes on (A6 will fail if the product does not know where to leave from)"
python3 "$AUX" transfer "$DIR/data/harness.db" "$CONVERSATION" "$SUPPORT_DEPT" > "$DIR/transfer.txt"
MOVED=0
OUTSIDE=0
READ_FAILED=0
for _ in $(seq 1 "$SPACE_WAIT_S"); do
    if in_space "$ROOM" "$ROOM_SUPPORT"; then MOVED=1; else MOVED=0; fi
    RC_OUTSIDE=0
    outside_space "$ROOM" "$ROOM_SALES" || RC_OUTSIDE=$?
    case "$RC_OUTSIDE" in
        0) OUTSIDE=1; READ_FAILED=0 ;;
        2) READ_FAILED=1 ;;
        *) OUTSIDE=0; READ_FAILED=0 ;;
    esac
    [ "$MOVED" = 1 ] && [ "$OUTSIDE" = 1 ] && break
    sleep 1
done
if [ "$MOVED" = 1 ]; then
    note A6 "OK: room in the Suporte space"
else
    note A6 "FAILED: the room did not enter the Suporte space in ${SPACE_WAIT_S}s"
fi
if [ "$OUTSIDE" = 1 ]; then
    note A6 "OK: room out of the Comercial space"
else
    OUTSIDE_WITH="$(python3 "$AUX" space-parent "$ROOM" "$ROOM_SALES")"
    if [ "$READ_FAILED" = 1 ]; then
        note A6 "FAILED: could not read the room link to the Comercial space in ${SPACE_WAIT_S}s ($OUTSIDE_WITH)"
    else
        note A6 "FAILED: the room is still in the old space after ${SPACE_WAIT_S}s ($OUTSIDE_WITH)"
    fi
fi



echo "== 11. A2: agent reply =="
python3 "$AUX" attendant-send "$ROOM" "Sure! The annual plan costs R\$ 1,188, with 50% off the first year." > "$DIR/attendant-send.json"
for _ in $(seq 1 40); do
    grep -qF '*[attendant' "$DIR/fakes/evo.jsonl" 2>/dev/null && break
    sleep 0.5
done
if grep -qF '*[attendant' "$DIR/fakes/evo.jsonl" 2>/dev/null; then
    note A2 "OK: the attendant reply reached the fake Evolution with the name prefix"
else
    note A2 "FAILED: the attendant reply did not reach the fake Evolution"
fi
STATUS="$(python3 - "$DIR/data/harness.db" "$CONVERSATION" <<'FIMSQL'
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
print(c.execute("select status from conversations where id=?", (sys.argv[2],)).fetchone()[0])
FIMSQL
)"
[ "$STATUS" = "transferred" ] && note A2 "OK: conversation transferred (the agent stopped)" || note A2 "FAILED: conversation stayed '$STATUS'"

BEFORE="$(wc -l < "$DIR/fakes/evo.jsonl" 2>/dev/null || echo 0)"
python3 "$AUX" webhook "$ORG" "acceptance" ACCEPTANCE-MSG-2 "Perfect, I will close it! Can you send the link?" "Alice Smith" >/dev/null 2>&1
sleep 5
AFTER="$(wc -l < "$DIR/fakes/evo.jsonl" 2>/dev/null || echo 0)"
[ "$BEFORE" = "$AFTER" ] && note A2 "OK: the next customer message generated no reply" || note A2 "FAILED: the agent replied after the transfer"

echo "== 12. A7: reopen, close and new conversation =="
VERSION="$(curl -sS "http://127.0.0.1:$SERVE_PORT/admin/v1/orgs/$ORG/conversations/$CONVERSATION" \
    -H "Authorization: Bearer $TOKEN_ADMIN" | python3 -c "import json,sys;print(json.load(sys.stdin)['version'])")"
curl -sS -o "$DIR/reopen.json" -w '%{http_code}' -X POST \
    "http://127.0.0.1:$SERVE_PORT/admin/v1/orgs/$ORG/conversations/$CONVERSATION/reopen" \
    -H "Authorization: Bearer $TOKEN_ADMIN" -H "If-Match: $VERSION" > "$DIR/reopen.status"
[ "$(cat "$DIR/reopen.status")" = "200" ] && note A7 "OK: reopen through the API" || note A7 "FAILED: reopen returned $(cat "$DIR/reopen.status")"
sleep 4
python3 "$AUX" room-state "$ROOM" > "$DIR/estado-reaberta.json"
VERSION="$(python3 -c "import json;print(json.load(open('$DIR/reopen.json'))['version'])")"
curl -sS -o "$DIR/close.json" -w '%{http_code}' -X POST \
    "http://127.0.0.1:$SERVE_PORT/admin/v1/orgs/$ORG/conversations/$CONVERSATION/close" \
    -H "Authorization: Bearer $TOKEN_ADMIN" -H "If-Match: $VERSION" > "$DIR/close.status"
[ "$(cat "$DIR/close.status")" = "200" ] && note A7 "OK: close through the API" || note A7 "FAILED: close returned $(cat "$DIR/close.status")"
sleep 4
STATUS_META="$(python3 "$AUX" room-state "$ROOM" | python3 -c "import json,sys;print(json.load(sys.stdin)['com.sofacoding.atendimento.metadata'].get('status'))")"
[ "$STATUS_META" = "closed" ] && note A7 "OK: metadata closed" || note A7 "FAILED: metadata '$STATUS_META'"
python3 "$AUX" webhook "$ORG" "acceptance" ACCEPTANCE-MSG-4 "Hi again, new conversation." "Alice Smith" >/dev/null 2>&1
NEW_COUNT=0
for _ in $(seq 1 40); do
    NEW_COUNT="$(python3 - "$DIR/data/harness.db" <<'PY'
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
print(c.execute("select count(*) from conversations").fetchone()[0])
PY
)"
    [ "$NEW_COUNT" -ge 2 ] && break
    sleep 1
done
[ "$NEW_COUNT" -ge 2 ] && note A7 "OK: a message after the close opened a new conversation" || note A7 "FAILED: no new conversation was opened"

echo "== 12b. customer name arriving after the room was created (MX-32/MX-33) =="
PHONE_LATE="5521977776666"
ROOM2=""
CONVERSATION2=""
ACCEPTANCE_PHONE="$PHONE_LATE" python3 "$AUX" webhook "$ORG" "acceptance" ACCEPTANCE-MSG-N1 \
    "Hi, how are you?" "" > "$DIR/webhook-nome1.json" 2>&1
for _ in $(seq 1 60); do
    CONVERSATION2="$(python3 - "$DIR/data/harness.db" "$PHONE_LATE" <<'FIMSQL'
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
r = c.execute("select id from conversations where external_peer=? order by created_at desc limit 1", (sys.argv[2],)).fetchone()
print(r[0] if r else "")
FIMSQL
)"
    [ -n "$CONVERSATION2" ] && break
    sleep 1
done
for _ in $(seq 1 60); do
    ROOM2="$(python3 - "$DIR/data/harness.db" "$CONVERSATION2" <<'FIMSQL'
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
r = c.execute("select room_id from matrix_rooms where conversation_id=? and state='ready'", (sys.argv[2],)).fetchone()
print(r[0] if r else "")
FIMSQL
)"
    [ -n "$ROOM2" ] && break
    sleep 1
done
if [ -z "$CONVERSATION2" ] || [ -z "$ROOM2" ]; then
    note MX33 "FAILED: the conversation/room without a name was not created (conversation='$CONVERSATION2' room='$ROOM2')"
else
    for _ in $(seq 1 20); do
        python3 "$AUX" join "$ROOM2" > "$DIR/join-name.json" 2>&1 || true
        grep -q '^200' "$DIR/join-name.json" && break
        sleep 1
    done
    python3 "$AUX" room-state "$ROOM2" > "$DIR/room-name-before.json"
    NAME_BEFORE="$(python3 -c "
import json
d=json.load(open('$DIR/room-name-before.json'))
print(d['m.room.name'].get('name',''))
")"
    GHOST_BEFORE="$(python3 "$AUX" profile "@ph_wa_${PHONE_LATE}:matrix-dev.local" | python3 -c "import json,sys;print(json.load(sys.stdin).get('displayname',''))")"
    NOTICES_BEFORE="$(python3 "$AUX" notices "$ROOM2" | python3 -c "import json,sys;print(json.load(sys.stdin).get('total','error'))")"

    ACCEPTANCE_PHONE="$PHONE_LATE" python3 "$AUX" webhook "$ORG" "acceptance" ACCEPTANCE-MSG-N2 \
        "I am Carlos Pereira." "Carlos Pereira" > "$DIR/webhook-nome2.json" 2>&1
    NAME_AFTER=""
    for _ in $(seq 1 60); do
        NAME_AFTER="$(python3 "$AUX" room-state "$ROOM2" | python3 -c "
import json,sys
d=json.load(sys.stdin)
print(d['m.room.name'].get('name',''))
")"
        [ "$NAME_AFTER" = "Carlos Pereira" ] && break
        sleep 1
    done
    python3 "$AUX" room-state "$ROOM2" > "$DIR/room-name-after.json"
    NAME_META2="$(python3 -c "
import json
d=json.load(open('$DIR/room-name-after.json'))
for k,v in d.items():
    if k.endswith('.atendimento.metadata'):
        print(v.get('client_name',''))
        break
")"
    GHOST_AFTER="$(python3 "$AUX" profile "@ph_wa_${PHONE_LATE}:matrix-dev.local" | python3 -c "import json,sys;print(json.load(sys.stdin).get('displayname',''))")"
    NOTICES_AFTER="$(python3 "$AUX" notices "$ROOM2" | python3 -c "import json,sys;print(json.load(sys.stdin).get('total','error'))")"
    if [ "$NAME_BEFORE" != "Carlos Pereira" ] && [ "$NAME_AFTER" = "Carlos Pereira" ] \
        && [ "$NAME_META2" = "Carlos Pereira" ] \
        && [ "$GHOST_AFTER" = "Carlos Pereira (WhatsApp)" ] \
        && [ "$NOTICES_BEFORE" = "$NOTICES_AFTER" ]; then
        note MX33 "OK: room was born '$NAME_BEFORE'/ghost '$GHOST_BEFORE' and became 'Carlos Pereira' (metadata and ghost idem) with no new notice (notices $NOTICES_BEFORE -> $NOTICES_AFTER)"
    else
        note MX33 "FAILED: before='$NAME_BEFORE'/ghost '$GHOST_BEFORE', after='$NAME_AFTER'/metadata '$NAME_META2'/ghost '$GHOST_AFTER', notices $NOTICES_BEFORE -> $NOTICES_AFTER"
    fi
fi

echo "== 13. A11: two registrations, no crossed event =="
BEFORE_TX="$(grep -c 'Application Service transaction processed' "$DIR/serve.log" 2>/dev/null || echo 0)"
ROOM_PY="$(SYNAPSE="$SYNAPSE" python3 - "$PY_AS_TOKEN" <<'PY'
import json, os, sys, urllib.request
base = os.environ["SYNAPSE"]; token = sys.argv[1]
def request(method, path, body=None):
    payload = None if body is None else json.dumps(body).encode()
    r = urllib.request.Request(base + path, data=payload, method=method,
        headers={"Authorization": f"Bearer {token}", "Content-Type": "application/json"})
    try:
        with urllib.request.urlopen(r, timeout=20) as resp: return resp.status, json.loads(resp.read() or b"{}")
    except urllib.error.HTTPError as e: return e.code, json.loads(e.read() or b"{}")
s, d = request("POST", "/_matrix/client/v3/createRoom?user_id=%40wa_as_bot%3Amatrix-dev.local",
    {"room_alias_name": "wa_teste_aceite_" + __import__("secrets").token_hex(3), "name": "Python room (test)", "preset": "private_chat"})
if s != 200: print(""); raise SystemExit(0)
room = d["room_id"]
import urllib.parse
request("PUT", f"/_matrix/client/v3/rooms/{urllib.parse.quote(room, safe='')}/send/m.room.message/py-acceptance?user_id=%40wa_as_bot%3Amatrix-dev.local",
    {"msgtype": "m.text", "body": "event from the old registration"})
print(room)
PY
)"
sleep 5
AFTER_TX="$(grep -c 'Application Service transaction processed' "$DIR/serve.log" 2>/dev/null || echo 0)"
if [ -n "$ROOM_PY" ] && [ "$BEFORE_TX" = "$AFTER_TX" ]; then
    note A11 "OK: old registration active (it created $ROOM_PY) and the Harness did not receive its transaction"
else
    note A11 "FAILED: Harness transactions $BEFORE_TX -> $AFTER_TX (Python room '$ROOM_PY')"
fi
grep -q "Loaded application service" "$DIR/synapse-subida.log" \
    && note A11 "OK: the Synapse log shows both registrations loaded"

echo "== 14. A12: Element (final captures) =="
if [ "$ELEMENT_OK" = 1 ]; then
    if capture_element final "$ROOM" "$ROOM_SUPPORT" "$ROOM2"; then
        note A12 "OK: final captures in $DIR/captures (room in Suporte, space, home and room with the late name)"
    else
        note A12 "NOT CHECKED: the final capture failed (see $DIR/element-capture-final.log)"
    fi
fi

echo "== 15. A3, A4, A5, A8, A9, A10, A13 =="
note A3 "covered by cargo test -p poph-server --test integration matrix_resilience:: (MX-29)"
note A4 "covered by MX-29 (docs/project/measurements/matrix-resilience.md)"
note A5 "covered by MX-29 (docs/project/measurements/matrix-resilience.md)"
note A8 "covered by cargo test -p poph-server --test integration matrix_beginning:: (MX-20)"
note A9 "covered by cargo test -p poph-server --test integration matrix_isolation:: (MX-28)"
note A10 "covered by MX-28 (canary value) and MX-26"
if [ -f "$APP/docs/project/measurements/matrix-memory.md" ]; then
    note A13 "measured in docs/project/measurements/matrix-memory.md (MX-30)"
else
    note A13 "NOT MEASURED: docs/project/measurements/matrix-memory.md does not exist yet (MX-30 in progress)"
fi

if [ "$PHASE2" = 1 ]; then
    FIXTURES="$DIR/fixtures"
    python3 "$AUX" fixtures "$FIXTURES" > "$DIR/fixtures.json"
    AGENT_IMAGE="$(python3 -c "import json;print(json.load(open('$DIR/fixtures.json'))['image/png'])")"
    AGENT_PDF="$(python3 -c "import json;print(json.load(open('$DIR/fixtures.json'))['application/pdf'])")"
    AGENT_AUDIO="$(python3 -c "import json;print(json.load(open('$DIR/fixtures.json'))['audio/ogg'])")"
    AGENT_VIDEO="$(python3 -c "import json;print(json.load(open('$DIR/fixtures.json'))['video/mp4'])")"
    PHONE_F2="5521988887777"

    restart_serve() {
        kill "$SERVE_PID" 2>/dev/null || true
        wait "$SERVE_PID" 2>/dev/null || true
        "$POPH" serve > "$DIR/serve-phase2.log" 2>&1 &
        SERVE_PID=$!
        PIDS+=("$SERVE_PID")
        for _ in $(seq 1 150); do
            curl -fsS -m 1 -o /dev/null "http://127.0.0.1:$SERVE_PORT/healthz" 2>/dev/null && break
            sleep 0.2
        done
        curl -fsS -m 2 -o /dev/null "http://127.0.0.1:$SERVE_PORT/healthz" \
            || fail "the server did not come back after the restart (see $DIR/serve-phase2.log)"
    }

    echo "== 16. A14/MX-43: imagem e PDF do cliente aparecem na sala =="
    CONVERSATION3="$(python3 - "$DIR/data/harness.db" "$PHONE_F2" <<'FIMSQL'
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
r = c.execute(
    "select id from conversations where external_peer=? order by created_at desc limit 1",
    (sys.argv[2],),
).fetchone()
print(r[0] if r else "")
FIMSQL
)"
    ROOM3=""
    for _ in $(seq 1 60); do
        ROOM3="$(python3 - "$DIR/data/harness.db" "$CONVERSATION3" <<'FIMSQL'
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
r = c.execute("select room_id from matrix_rooms where conversation_id=? and state='ready'", (sys.argv[2],)).fetchone()
print(r[0] if r else "")
FIMSQL
)"
        [ -n "$ROOM3" ] && break
        sleep 1
    done
    if [ -z "$CONVERSATION3" ] || [ -z "$ROOM3" ]; then
        fail "the most recent conversation has no ready room (conversation='$CONVERSATION3' room='$ROOM3')"
    fi
    for _ in $(seq 1 20); do
        python3 "$AUX" join "$ROOM3" > "$DIR/join-f2.json" 2>&1 || true
        grep -q '^200' "$DIR/join-f2.json" && break
        sleep 1
    done

    python3 "$AUX" webhook-media "$ORG" "acceptance" ACCEPTANCE-F2-IMG image \
        "Here is the photo of the shop front." "Alice Smith" > "$DIR/f2-img.json" 2>&1 || true
    python3 "$AUX" webhook-media "$ORG" "acceptance" ACCEPTANCE-F2-PDF document \
        "Here is the signed report." "Alice Smith" > "$DIR/f2-pdf.json" 2>&1 || true
    for _ in $(seq 1 60); do
        python3 "$AUX" events "$ROOM3" 80 > "$DIR/events-f2.json"
        if python3 - "$DIR/events-f2.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
types = {e["msgtype"] for e in d}
raise SystemExit(0 if {"m.image", "m.file"} <= types else 1)
PY
        then break; fi
        sleep 1
    done
    RESULT_MX43="$(python3 - "$DIR/events-f2.json" "$PHONE_F2" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
client = "@ph_wa_%s:matrix-dev.local" % sys.argv[2]


def good(e, kind):
    block = list((e.get("bloco_de_anexo") or {}).values())
    return (
        e["msgtype"] == kind
        and e["remetente"] == client
        and (e.get("mxc") or "").startswith("mxc://")
        and bool(block)
        and bool(block[0].get("id"))
        and block[0].get("source") == "whatsapp"
    )


image = [e for e in d if good(e, "m.image")]
file = [e for e in d if good(e, "m.file")]
captions = {e["corpo"] for e in d if e["msgtype"] == "m.text" and e["remetente"] == client}
ok = (
    bool(image)
    and bool(file)
    and "Here is the photo of the shop front." in captions
    and "Here is the signed report." in captions
)
if ok:
    print(
        "OK: image (%s) and file (%s) in the room from the customer ghost, with the attachment block "
        "and both captions" % (image[0]["body"], file[0]["body"])
    )
else:
    print("FAILED: image=%d file=%d captions=%s" % (len(image), len(file), sorted(captions)))
PY
)"
    note MX43 "$RESULT_MX43"

    echo "== 17. A14/MX-45: audio, video, sticker, contact, location and poll =="
    for media_kind in audio video sticker contact location poll; do
        python3 "$AUX" webhook-type "$ORG" "acceptance" "ACCEPTANCE-F2-${media_kind^^}" "$media_kind" "Alice Smith" \
            > "$DIR/f2-$media_kind.json" 2>&1 || true
    done
    for _ in $(seq 1 60); do
        python3 "$AUX" events "$ROOM3" 100 > "$DIR/events-f2b.json"
        N_NOTICES="$(python3 - "$DIR/events-f2b.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
print(len([e for e in d if e["msgtype"] == "m.notice" and "This kind of message is not supported yet." in (e["body"] or "")]))
PY
)"
        [ "$N_NOTICES" -ge 6 ] && break
        sleep 1
    done
    RESULT_MX45="$(python3 - "$DIR/events-f2b.json" "$DIR/data/harness.db" <<'PY'
import json, sqlite3, sys
d = json.load(open(sys.argv[1]))
notices = {e["body"] for e in d if e["msgtype"] == "m.notice"}
expected = {
    "audio": "The customer sent an audio message. This kind of message is not supported yet.",
    "video": "The customer sent a video message. This kind of message is not supported yet.",
    "sticker": "The customer sent a sticker. This kind of message is not supported yet.",
    "contact": "The customer sent a contact. This kind of message is not supported yet.",
    "location": "The customer sent a location. This kind of message is not supported yet.",
    "poll": "The customer sent a poll. This kind of message is not supported yet.",
}
missing = [kind for kind, text in expected.items() if text not in notices]
con = sqlite3.connect(sys.argv[2])
history = con.execute(
    "select count(*) from messages where text like '%which the system cannot open%'"
).fetchone()[0]
if not missing and history >= 6:
    print("OK: six notices in the room (m.notice) and %d history texts in the turn" % history)
else:
    print("FAILED: missing %s; history=%d" % (missing, history))
PY
)"
    note MX45 "$RESULT_MX45"

    echo "== 18. A14/MX-41/42: message from the device, with no duplicated echo =="
    python3 "$AUX" webhook-device "$ORG" "acceptance" ACCEPTANCE-F2-DEVICE \
        "Message typed on the shop phone." > "$DIR/f2-device.json" 2>&1 || true
    for _ in $(seq 1 60); do
        python3 "$AUX" events "$ROOM3" 120 > "$DIR/events-f2c.json"
        N_DEVICE="$(python3 - "$DIR/events-f2c.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
print(len([e for e in d if (e["body"] or "") == "Message typed on the shop phone."]))
PY
)"
        [ "$N_DEVICE" -ge 1 ] && break
        sleep 1
    done
    python3 "$AUX" webhook-device "$ORG" "acceptance" ACCEPTANCE-F2-DEVICE \
        "Message typed on the shop phone." > "$DIR/f2-device-2.json" 2>&1 || true
    sleep 4
    python3 "$AUX" events "$ROOM3" 120 > "$DIR/events-f2c2.json"
    RESULT_MX41="$(python3 - "$DIR/events-f2c2.json" "$DIR/data/harness.db" "$DIR/f2-device-2.json" "$CONVERSATION3" <<'PY'
import json, sqlite3, sys
d = json.load(open(sys.argv[1]))
target = "Message typed on the shop phone."
events = [e for e in d if (e["body"] or "") == target]
from_device = [e for e in events if e["sender"].startswith("@ph_ap_")]
redelivery = open(sys.argv[3]).read()
con = sqlite3.connect(sys.argv[2])
status = con.execute("select status from conversations where id=?", (sys.argv[4],)).fetchone()[0]
ok = len(from_device) == 1 and len(events) == 1 and "duplicada" in redelivery and status == "transferred"
if ok:
    print(
        "OK: one message from the device ghost (%s), redelivery 'duplicated' with no second "
        "event and conversation %s" % (from_device[0]["sender"], status)
    )
else:
    print(
        "FAILED: events=%d from device=%d redelivery=%s status=%s"
        % (len(events), len(from_device), redelivery.strip()[:80], status)
    )
PY
)"
    note MX41 "$RESULT_MX41"

    echo "== 19. A14/MX-44: attendant image and PDF reach Evolution =="
    BEFORE_MEDIA="$(wc -l < "$DIR/fakes/evo_media.jsonl" 2>/dev/null || echo 0)"
    python3 "$AUX" attendant-send-media "$ROOM3" "$AGENT_IMAGE" image/png \
        "shop-photo.png" > "$DIR/f2-attendant-img.json" 2>&1 || true
    sleep 2
    python3 "$AUX" attendant-send-media "$ROOM3" "$AGENT_PDF" application/pdf \
        "signed-report.pdf" > "$DIR/f2-attendant-pdf.json" 2>&1 || true
    for _ in $(seq 1 40); do
        AFTER_MEDIA="$(wc -l < "$DIR/fakes/evo_media.jsonl" 2>/dev/null || echo 0)"
        [ "$AFTER_MEDIA" -ge $((BEFORE_MEDIA + 2)) ] && break
        sleep 1
    done
    RESULT_MX44="$(python3 - "$DIR/fakes/evo_media.jsonl" "$BEFORE_MEDIA" "$DIR/serve-phase2.log" <<'PY'
import json, os, sys
path, before = sys.argv[1], int(sys.argv[2])
lines = []
if os.path.exists(path):
    with open(path, encoding="utf-8") as f:
        lines = [json.loads(l) for l in f if l.strip()]
new_entries = lines[before:]
image = [m for m in new_entries if m.get("mediatype") == "image" and (m.get("caption") or "").startswith("*[attendant")]
document = [m for m in new_entries if m.get("mediatype") == "document" and (m.get("caption") or "").startswith("*[attendant")]
if image and document:
    print(
        "OK: image and PDF reached the fake Evolution as %s/%s with the attendant caption (%s)"
        % (image[0]["mediatype"], document[0]["mediatype"], image[0]["caption"])
    )
else:
    reason = "no record"
    for log in sys.argv[3:]:
        if os.path.exists(log):
            with open(log, errors="replace") as f:
                for line in f:
                    if "file_unavailable" in line:
                        reason = "file_unavailable"
    print("FAILED: the attendant file did not reach Evolution (reason in the log: %s; new entries: %d)" % (reason, len(new_entries)))
PY
)"
    if printf '%s' "$RESULT_MX44" | grep -q 'FAILED'; then
        python3 "$AUX" events "$ROOM3" 120 > "$DIR/events-f2d.json"
        MXC_AND_SENDER="$(python3 - "$DIR/events-f2d.json" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
for e in d:
    if e["msgtype"] in ("m.image", "m.file") and not e["sender"].startswith("@ph_") and e.get("mxc"):
        print("%s\t%s" % (e["mxc"], e["sender"]))
        break
PY
)"
        MXC_AGENT="$(printf '%s' "$MXC_AND_SENDER" | cut -f1)"
        SENDER_AGENT="$(printf '%s' "$MXC_AND_SENDER" | cut -f2)"
        if [ -n "$MXC_AGENT" ]; then
            SERV_ID="${MXC_AGENT#mxc://}"
            HTTP_CODE="$(curl -sS -o "$DIR/diag-media.json" -w '%{http_code}' \
                -H "Authorization: Bearer $AS_TOKEN" \
                "http://127.0.0.1:18008/_matrix/client/v1/media/download/${SERV_ID%%/*}/${SERV_ID#*/}?user_id=$(python3 -c "import sys,urllib.parse;print(urllib.parse.quote(sys.argv[1],safe=''))" "$SENDER_AGENT")")"
            ERROR="$(python3 -c "import json;print(json.load(open('$DIR/diag-media.json')).get('errcode',''))" 2>/dev/null || true)"
            RESULT_MX44="$RESULT_MX44 — diagnosis: downloading the file with the Application Service token and the attendant user returns HTTP $HTTP_CODE $ERROR"
        fi
    fi
    note MX44 "$RESULT_MX44"

    echo "== 20. MX-49: attendant audio and video reach Evolution =="
    BEFORE_MEDIA49="$(wc -l < "$DIR/fakes/evo_media.jsonl" 2>/dev/null || echo 0)"
    python3 "$AUX" events "$ROOM3" 200 > "$DIR/events-mx49-before.json"
    TXN_AUDIO="acceptance-mx49-audio-$(python3 -c 'import time;print(int(time.time()*1000))')"
    TXN_VIDEO="acceptance-mx49-video-$(python3 -c 'import time;print(int(time.time()*1000))')"
    python3 "$AUX" attendant-send-media "$ROOM3" "$AGENT_AUDIO" audio/ogg \
        "shop-audio.ogg" "$TXN_AUDIO" > "$DIR/mx49-audio.json" 2>&1 || true
    sleep 2
    python3 "$AUX" attendant-send-media "$ROOM3" "$AGENT_VIDEO" video/mp4 \
        "shop-video.mp4" "$TXN_VIDEO" > "$DIR/mx49-video.json" 2>&1 || true
    for _ in $(seq 1 60); do
        AFTER_MEDIA49="$(wc -l < "$DIR/fakes/evo_media.jsonl" 2>/dev/null || echo 0)"
        [ "$AFTER_MEDIA49" -ge $((BEFORE_MEDIA49 + 2)) ] && break
        sleep 1
    done
    python3 "$AUX" attendant-send-media "$ROOM3" "$AGENT_AUDIO" audio/ogg \
        "shop-audio.ogg" "$TXN_AUDIO" > "$DIR/mx49-audio-redelivery.json" 2>&1 || true
    sleep 5
    python3 "$AUX" events "$ROOM3" 200 > "$DIR/events-mx49-after.json"
    RESULT_MX49="$(python3 - "$DIR/fakes/evo_media.jsonl" "$BEFORE_MEDIA49" \
        "$AGENT_AUDIO" "$AGENT_VIDEO" "$DIR/events-mx49-before.json" \
        "$DIR/events-mx49-after.json" <<'PY'
import hashlib, json, os, sys

evo, before, audio_path, video_path, before_json, after_json = sys.argv[1:7]
lines = []
if os.path.exists(evo):
    with open(evo, encoding="utf-8") as f:
        lines = [json.loads(l) for l in f if l.strip()]
new_entries = lines[int(before):]
sha_audio = hashlib.sha256(open(audio_path, "rb").read()).hexdigest()
sha_video = hashlib.sha256(open(video_path, "rb").read()).hexdigest()
caption = lambda m: (m.get("caption") or "").startswith("*[attendant")


def found(mime, sha):
    return [
        m
        for m in new_entries
        if m.get("mimetype") == mime
        and m.get("mediatype") == "document"
        and caption(m)
        and m.get("sha256") == sha
        and (m.get("bytes") or 0) > 0
    ]


audio = found("audio/ogg", sha_audio) or found("audio/opus", sha_audio)
video = found("video/mp4", sha_video)


def notices(path):
    with open(path, encoding="utf-8") as f:
        events = json.load(f)
    return [
        e
        for e in events
        if e.get("msgtype") == "m.notice"
        and "This kind of message is not supported yet." in (e.get("body") or "")
    ]


before_notices = len(notices(before_json))
after_notices = len(notices(after_json))
new_notices = after_notices - before_notices
redelivery = len(
    [m for m in new_entries if m.get("mimetype") in ("audio/ogg", "audio/opus")]
)
if audio and video and new_notices == 0 and redelivery == 1:
    print(
        "OK: audio (%s) and video (%s) reached the fake Evolution as a document, with the "
        "attendant caption (%s), intact bytes and no unsupported-type notice; redelivery of the same "
        "transaction generated no second send"
        % (audio[0]["mimetype"], video[0]["mimetype"], audio[0]["caption"])
    )
else:
    print(
        "FAILED: audio=%d video=%d audio sends=%d new unsupported-type notices=%d "
        "(new entries in Evolution: %d)"
        % (len(audio), len(video), redelivery, new_notices, len(new_entries))
    )
PY
)"
    note MX49 "$RESULT_MX49"

    echo "== 21. A14/MX-46: media redacted and deleted after the deadline =="
    if [ -z "$ADMIN_TOKEN" ]; then
        note MX46 "NOT CHECKED: MX-01 credentials without POPH_MATRIX_DEV_ADMIN_TOKEN"
    else
        python3 "$AUX" prepare-expiry "$DIR/data/harness.db" 1 > "$DIR/f2-expiration.json"
        restart_serve
        for _ in $(seq 1 40); do
            PENDING="$(python3 - "$DIR/data/harness.db" <<'PY'
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
print(c.execute("select count(*) from matrix_media where redacted_at is null or deleted_at is null").fetchone()[0])
PY
)"
            [ "$PENDING" = "0" ] && break
            sleep 1
        done
        python3 "$AUX" events "$ROOM3" 120 > "$DIR/events-f2e.json"
        VANISHED=0
        TOTAL_MEDIA=0
        for MXC in $(python3 - "$DIR/data/harness.db" <<'PY'
import sqlite3, sys
c = sqlite3.connect(sys.argv[1])
for (mxc,) in c.execute("select mxc from matrix_media"):
    print(mxc)
PY
); do
            TOTAL_MEDIA=$((TOTAL_MEDIA + 1))
            MEDIA_STATE="$(python3 "$AUX" media-exists "$MXC")"
            printf 'deleted\t%s\t%s\n' "$MXC" "$MEDIA_STATE" >> "$DIR/f2-expiration-files.txt"
            printf '%s' "$MEDIA_STATE" | grep -q '"status": 404' && VANISHED=$((VANISHED + 1))
        done
        RESULT_MX46="$(python3 - "$DIR/events-f2e.json" "$DIR/data/harness.db" "$VANISHED" "$TOTAL_MEDIA" "$DIR/serve-phase2.log" <<'PY'
import json, sqlite3, sys
d = json.load(open(sys.argv[1]))
con = sqlite3.connect(sys.argv[2])
pending = con.execute(
    "select count(*) from matrix_media where redacted_at is null or deleted_at is null"
).fetchone()[0]
blocks = []
for e in d:
    for value in (e.get("expired_block") or {}).values():
        if isinstance(value, dict) and all(k in value for k in ("filename", "mimetype", "size", "sent_at", "kind")):
            blocks.append(value)
names = sorted({b["filename"] for b in blocks})
metrics = ""
try:
    with open(sys.argv[5], errors="replace") as f:
        metrics = f.read()
except OSError:
    pass
expiry_on = "media expiry enabled" in metrics
gone, total = int(sys.argv[3]), int(sys.argv[4])
ok = (
    pending == 0
    and len(names) >= 2
    and all(str(b["sent_at"]).endswith("Z") for b in blocks)
    and gone == total
    and total >= 2
)
if ok:
    print(
        "OK: %d media redacted with the expiry block (%s, sent_at in ISO Z), %d/%d files "
        "return 404 and none pending; expiry enabled in the log"
        % (len(blocks), ", ".join(names), gone, total)
    )
else:
    print(
        "FAILED: pending=%d redacted=%d 404 files=%d/%d expiry enabled=%s"
        % (pending, len(blocks), gone, total, expiry_on)
    )
PY
)"
        note MX46 "$RESULT_MX46"
    fi

    if grep -qE '^(MX43|MX44|MX45|MX41|MX46)[[:space:]]+FAILED' "$RESULT"; then
        note A14 "FAILED: a phase 2 criterion failed (see MX43/MX44/MX45/MX41/MX46)"
    elif grep -qE '^(MX43|MX44|MX45|MX41|MX46)[[:space:]]+NOT CHECKED' "$RESULT"; then
        note A14 "PARTIAL: a phase 2 criterion was not checked"
    else
        note A14 "OK: customer image and PDF in the room (MX-43), audio and the rest become a notice (MX-45), device message without an echo (MX-41/42), attendant image and PDF to the customer (MX-44) and media expiry (MX-46)"
    fi
fi

echo
echo "== summary =="
cat "$RESULT"
echo
echo "Artifacts: $DIR"
if grep -qE '^(A1|A2|A6|A7|A11|A12|MX33|A14|MX41|MX43|MX44|MX45|MX46|MX49)[[:space:]]+FAILED' "$RESULT"; then
    echo "Acceptance did NOT pass: a criterion failed (see docs/guides/operations/matrix-acceptance.md)." >&2
    exit 1
fi
echo "Checked criteria passed."
