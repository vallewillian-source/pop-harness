#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"
export PATH="$HOME/.cargo/bin:$PATH"

PORT=""
BIN=""
OUTPUT=""
SAMPLES=10
INTERVAL=1
SKIP_MODEL=0

fail() { echo "error: $*" >&2; exit 1; }

while [ $# -gt 0 ]; do
    case "$1" in
        --output) OUTPUT="$2"; shift 2 ;;
        --port) PORT="$2"; shift 2 ;;
        --bin) BIN="$2"; shift 2 ;;
        --samples) SAMPLES="$2"; shift 2 ;;
        --interval) INTERVAL="$2"; shift 2 ;;
        --skip-model) SKIP_MODEL=1; shift ;;
        *) fail "unknown argument: $1" ;;
    esac
done

case "$SAMPLES" in ''|*[!0-9]*) fail "--samples must be a positive integer" ;; esac
[ "$SAMPLES" -gt 0 ] || fail "--samples must be a positive integer"

TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
[ -n "$BIN" ] || BIN="$TARGET_DIR/release/poph"

if [ ! -x "$BIN" ]; then
    echo "binary not found at $BIN: building it (cargo build --release --locked -p poph -p poph-files --bins)"
    cargo build --release --locked -p poph -p poph-files --bins
fi
[ -x "$BIN" ] || fail "$BIN does not exist after the build"
EXTRACTOR="$(dirname "$BIN")/poph-extractor"
[ -x "$EXTRACTOR" ] || fail "$EXTRACTOR does not exist: build it first with 'cargo build --release --locked -p poph -p poph-files --bins'"

for tool in curl python3 ss awk; do
    command -v "$tool" >/dev/null || fail "$tool is required but was not found"
done

if [ -z "$PORT" ]; then
    PORT="$(python3 -I -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1]); s.close()')"
fi
ss -ltn 2>/dev/null | awk '{print $4}' | grep -qE "[:.]$PORT$" && fail "port $PORT is in use (choose another with --port)"

SERVER_PID=""

stop_server() {
    [ -n "$SERVER_PID" ] || return 0
    kill -TERM "$SERVER_PID" 2>/dev/null || true
    for _ in $(seq 1 50); do
        kill -0 "$SERVER_PID" 2>/dev/null || break
        sleep 0.2
    done
    kill -KILL "$SERVER_PID" 2>/dev/null || true
    wait "$SERVER_PID" 2>/dev/null || true
    SERVER_PID=""
}
trap stop_server EXIT

rss_kb() { awk '/^VmRSS:/ {print $2}' "/proc/$1/status" 2>/dev/null || echo 0; }
peak_kb() { awk '/^VmHWM:/ {print $2}' "/proc/$1/status" 2>/dev/null || echo 0; }

json_field() {
    python3 -I -c 'import json,sys; data = json.load(sys.stdin); print(data[sys.argv[1]])' "$1" <"$2"
}

api_post() {
    curl -fsS -X POST -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
        --data "$3" "http://127.0.0.1:$PORT$1" >"$2"
}

start_case() {
    local dir="$1"
    local config="$dir/poph.toml"
    {
        echo "[server]"
        echo "address = \"127.0.0.1\""
        echo "port = $PORT"
        echo ""
        echo "[data]"
        echo "directory = \"$dir/data\""
        echo ""
        echo "[log]"
        echo "level = \"info\""
        echo "format = \"readable\""
        if [ -n "${TOKEN_BLOCK:-}" ]; then
            echo ""
            printf '%s\n' "$TOKEN_BLOCK"
        fi
    } >"$config"
    mkdir -p "$dir/data"
    POPH_CIPHER_KEY="$CIPHER_KEY" "$BIN" --config "$config" serve >"$dir/serve.log" 2>&1 &
    SERVER_PID=$!
    local start_ns end_ns
    start_ns=$(date +%s%N)
    local waited=0
    while :; do
        if curl -fsS "http://127.0.0.1:$PORT/healthz" >/dev/null 2>&1; then
            break
        fi
        kill -0 "$SERVER_PID" 2>/dev/null || fail "poph serve exited on startup; see $dir/serve.log"
        waited=$(( waited + 1 ))
        [ "$waited" -lt 600 ] || fail "poph serve did not answer on /healthz within 60 s; see $dir/serve.log"
        sleep 0.1
    done
    end_ns=$(date +%s%N)
    HEALTH_MS=$(python3 -I -c "print(round(($end_ns - $start_ns) / 1000000))")
}

sample_idle() {
    local samples=""
    local i
    for i in $(seq 1 "$SAMPLES"); do
        samples="$samples $(rss_kb "$SERVER_PID")"
        [ "$i" -lt "$SAMPLES" ] && sleep "$INTERVAL"
    done
    RSS_MEDIAN_KB=$(printf '%s\n' $samples | python3 -I -c 'import sys,statistics; print(int(statistics.median([int(x) for x in sys.stdin.read().split()])))')
    RSS_PEAK_KB=$(peak_kb "$SERVER_PID")
}

CIPHER_KEY="$(head -c 32 /dev/urandom | base64)"
TOKEN=""
TOKEN_BLOCK=""

ROW_NO_MODEL=""
ROW_WITH_MODEL=""

run_no_model() {
    local dir
    dir="$(mktemp -d)"
    WORKDIRS+=("$dir")
    start_case "$dir"
    sample_idle
    ROW_NO_MODEL="| Server without the search model | ${HEALTH_MS} ms | ${RSS_MEDIAN_KB} kB | ${RSS_PEAK_KB} kB | not installed |"
    echo "no-model: healthz ${HEALTH_MS} ms | idle RSS median ${RSS_MEDIAN_KB} kB | peak ${RSS_PEAK_KB} kB"
    stop_server
}

run_with_model() {
    local dir
    dir="$(mktemp -d)"
    WORKDIRS+=("$dir")
    local config="$dir/poph.toml"
    {
        echo "[server]"
        echo "address = \"127.0.0.1\""
        echo "port = $PORT"
        echo ""
        echo "[data]"
        echo "directory = \"$dir/data\""
        echo ""
        echo "[log]"
        echo "level = \"info\""
        echo "format = \"readable\""
    } >"$config"
    mkdir -p "$dir/data"
    echo "installing the embedding model into $dir/data/models (downloads when missing)"
    POPH_CIPHER_KEY="$CIPHER_KEY" "$BIN" --config "$config" model install >"$dir/model-install.log" 2>&1 \
        || fail "model install failed; see $dir/model-install.log"
    local token_json="$dir/token.json"
    "$BIN" token global --label measure --json >"$token_json" \
        || fail "generating the global token failed"
    TOKEN="$(python3 -I -c 'import json,sys; data = json.load(sys.stdin); print(data[[k for k in data if k.endswith("_token")][0]])' <"$token_json")"
    TOKEN_BLOCK="$(json_field config_toml "$token_json")"
    [ -n "$TOKEN" ] || fail "the generated token is empty"
    start_case "$dir"
    local org_id agent_id group_id
    api_post "/admin/v1/orgs" "$dir/org.json" '{"name":"Measure Org","slug":"measure-org"}'
    org_id="$(json_field id "$dir/org.json")"
    api_post "/admin/v1/orgs/$org_id/agents" "$dir/agent.json" '{"name":"Measure Agent"}'
    agent_id="$(json_field id "$dir/agent.json")"
    api_post "/admin/v1/orgs/$org_id/knowledge" "$dir/group.json" '{"name":"Measure"}'
    group_id="$(json_field id "$dir/group.json")"
    api_post "/admin/v1/orgs/$org_id/knowledge/$group_id/items" "$dir/item.json" '{"title":"Measure item","content":"POP Harness measures the idle server with the search model loaded."}'
    api_post "/admin/v1/orgs/$org_id/agents/$agent_id/knowledge/$group_id" "$dir/link.json" '{}'
    local waited=0
    while ! grep -q 'embedding model loaded' "$dir/serve.log" 2>/dev/null; do
        kill -0 "$SERVER_PID" 2>/dev/null || fail "poph serve exited while loading the model; see $dir/serve.log"
        waited=$(( waited + 1 ))
        [ "$waited" -lt 600 ] || fail "the embedding model was not loaded within 60 s; see $dir/serve.log"
        sleep 0.1
    done
    local load_line load_seconds load_mb
    load_line="$(grep 'embedding model loaded' "$dir/serve.log" | tail -1)"
    load_seconds="$(printf '%s' "$load_line" | grep -oE 'seconds=[0-9.]+' | cut -d= -f2)"
    load_mb="$(printf '%s' "$load_line" | grep -oE 'model_memory_mb=[0-9]+' | cut -d= -f2)"
    sample_idle
    ROW_WITH_MODEL="| Server with the search model loaded | ${HEALTH_MS} ms | ${RSS_MEDIAN_KB} kB | ${RSS_PEAK_KB} kB | ${load_seconds:-unknown} s, +${load_mb:-unknown} MB RSS |"
    echo "with-model: healthz ${HEALTH_MS} ms | model load ${load_seconds:-unknown} s (${load_mb:-unknown} MB delta) | idle RSS median ${RSS_MEDIAN_KB} kB | peak ${RSS_PEAK_KB} kB"
    stop_server
    TOKEN=""
    TOKEN_BLOCK=""
}

WORKDIRS=()
run_no_model
if [ "$SKIP_MODEL" -eq 0 ]; then
    run_with_model
fi
for d in "${WORKDIRS[@]}"; do
    rm -rf "$d"
done
trap - EXIT

CPU_MODEL="$(awk -F': ' '/^model name/ {print $2; exit}' /proc/cpuinfo 2>/dev/null || echo unknown)"
MEM_TOTAL="$(awk '/^MemTotal:/ {print $2 " kB"}' /proc/meminfo 2>/dev/null || echo unknown)"
COMMIT="$(git rev-parse HEAD 2>/dev/null || echo unknown)"
if [ -n "$(git status --porcelain -- . 2>/dev/null)" ]; then
    COMMIT="$COMMIT (with uncommitted changes)"
fi
POPH_SIZE="$(stat -c %s "$BIN")"
EXTRACTOR_SIZE="$(stat -c %s "$EXTRACTOR")"
POPH_SHA="$(sha256sum "$BIN" | cut -d' ' -f1)"
EXTRACTOR_SHA="$(sha256sum "$EXTRACTOR" | cut -d' ' -f1)"
DATE_ISO="$(date -Iseconds)"

REPORT="$(cat <<EOF
## Server footprint measurement

- Date: $DATE_ISO
- Commit: $COMMIT
- Machine: $(hostname) | $(uname -srmo) | $CPU_MODEL | $MEM_TOTAL RAM | $(nproc) cores
- Toolchain: $(rustc --version 2>/dev/null || echo unknown)
- Binary: poph $POPH_SIZE bytes (sha256 $POPH_SHA) | poph-extractor $EXTRACTOR_SIZE bytes (sha256 $EXTRACTOR_SHA)
- Method: release binary, fresh data folder per case, server on 127.0.0.1:$PORT, time from process start to the first 200 on /healthz, idle RSS sampled $SAMPLES time(s) $INTERVAL s apart (median of VmRSS; peak is VmHWM). The with-model case installs the embedding model with 'poph model install', then creates one org, agent, knowledge group and item through the admin API and links the group to the agent, which loads the model inside the server process; the load line is read from the server log.
- Command: bash scripts/measure-server.sh

| Case | Time to /healthz | Idle RSS (median) | Idle RSS (peak, VmHWM) | Model load |
|---|---|---|---|---|
$ROW_NO_MODEL
$ROW_WITH_MODEL
EOF
)"

printf '%s\n' "$REPORT"
if [ -n "$OUTPUT" ]; then
    printf '%s\n\n' "$REPORT" >>"$OUTPUT"
    echo "report appended to $OUTPUT"
fi

echo "MEASURE-SERVER: OK"
