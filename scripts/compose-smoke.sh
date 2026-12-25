#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"
export NO_PROXY="${NO_PROXY:+${NO_PROXY},}127.0.0.1,localhost"
export no_proxy="${no_proxy:+${no_proxy},}127.0.0.1,localhost"

USAGE='Usage: bash scripts/compose-smoke.sh [--keep] [--image IMAGE]

Builds the POP Harness image and exercises deploy/compose.yaml end to end:
  - init-env.sh refuses to overwrite and writes deploy/.env with mode 0600
  - compose config fails without .env with a message pointing to init-env.sh
  - harness-only stack: health, login, persistent data, restart and recreate
  - whatsapp profile: Evolution API and Postgres with no published ports,
    telemetry and global webhook off, persistent instance across restarts
  - local-model and own-Evolution configurations are valid
  - only 127.0.0.1:<chosen port> is published, and image layers/config/history
    carry no generated secret or token
  - temporary containers, volumes and the built image are removed unless --keep

Approximate time: 10-25 minutes on the first run (full Rust release build,
Console build and embedding model download); later runs reuse the Docker build
cache and usually finish in about 5 minutes. Requires Docker with Compose v2+,
curl and python3.'

KEEP=0
REQUESTED_IMAGE=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --keep)
      KEEP=1
      shift
      ;;
    --image)
      if [[ $# -lt 2 || -z "$2" ]]; then
        printf 'compose-smoke: --image needs a value\n' >&2
        exit 2
      fi
      REQUESTED_IMAGE="$2"
      shift 2
      ;;
    -h|--help)
      printf '%s\n' "$USAGE"
      exit 0
      ;;
    *)
      printf 'compose-smoke: unknown argument: %s\n' "$1" >&2
      printf '%s\n' "$USAGE" >&2
      exit 2
      ;;
  esac
done

for tool in docker curl python3 sed stat tar mktemp; do
  command -v "$tool" >/dev/null || { printf 'compose-smoke: missing tool: %s\n' "$tool" >&2; exit 127; }
done
docker compose version >/dev/null 2>&1 || { printf 'compose-smoke: docker compose is not available\n' >&2; exit 127; }

umask 077
WORK="$(mktemp -d "${TMPDIR:-/tmp}/poph-compose-smoke.XXXXXX")"
STAMP="$(date +%s)"
BASE_PROJECT="poph-launch-base-${STAMP}-$$"
WA_PROJECT="poph-launch-wa-${STAMP}-$$"
BASE_ENV_FILE=""
WA_ENV_FILE=""
IMAGE="$REQUESTED_IMAGE"
OWN_IMAGE=0

cleanup() {
  local rc="$1"
  set +e
  if [[ -n "$BASE_ENV_FILE" && -f "$BASE_ENV_FILE" ]]; then
    clean_env docker compose -p "$BASE_PROJECT" -f "$ROOT/deploy/compose.yaml" \
      --env-file "$BASE_ENV_FILE" --profile whatsapp --profile local-model \
      down -v --remove-orphans >/dev/null 2>&1
  fi
  if [[ -n "$WA_ENV_FILE" && -f "$WA_ENV_FILE" ]]; then
    clean_env docker compose -p "$WA_PROJECT" -f "$ROOT/deploy/compose.yaml" \
      --env-file "$WA_ENV_FILE" --profile whatsapp --profile local-model \
      down -v --remove-orphans >/dev/null 2>&1
  fi
  if [[ "$KEEP" -eq 0 ]]; then
    if [[ "$OWN_IMAGE" -eq 1 && -n "$IMAGE" ]]; then
      docker image rm -f "$IMAGE" >/dev/null 2>&1
    fi
    rm -rf "$WORK"
  else
    printf 'compose-smoke: kept projects %s and %s, image %s and files in %s\n' \
      "$BASE_PROJECT" "$WA_PROJECT" "$IMAGE" "$WORK"
  fi
  exit "$rc"
}
trap 'cleanup $?' EXIT

clean_env() {
  env \
    -u EVOLUTION_API_KEY \
    -u POSTGRES_PASSWORD \
    -u POPH_EVOLUTION_URL_BASE \
    -u POPH_EVOLUTION_WEBHOOK_BASE_URL \
    -u POPH_EVOLUTION_INBOUND \
    -u POPH_PORT \
    -u POPH_IMAGE \
    -u POPH_VERSION \
    -u POPH_REVISION \
    -u POPH_NETWORK \
    -u POPH_LLM_URL_BASE \
    -u POPH_LLM_MODEL \
    -u LLM_API_KEY \
    -u OLLAMA_CONTEXT_LENGTH \
    "$@"
}

fail() {
  printf 'compose-smoke: FAIL: %s\n' "$*" >&2
  exit 1
}

pass() {
  printf 'PASS %s\n' "$*"
}

read_env_value() {
  local file="$1" key="$2"
  sed -n "s/^${key}=//p" "$file" | tail -n 1
}

pick_port() {
  local port
  while :; do
    port="$(python3 - <<'PY'
import socket
s = socket.socket()
s.bind(("127.0.0.1", 0))
print(s.getsockname()[1])
s.close()
PY
)"
    case "$port" in
      18491|18498|18493|8110)
        continue
        ;;
    esac
    if python3 - "$port" <<'PY'
import socket, sys
s = socket.socket()
try:
    s.bind(("127.0.0.1", int(sys.argv[1])))
finally:
    s.close()
PY
    then
      printf '%s\n' "$port"
      return 0
    fi
  done
}

prepare_env_dir() {
  local dir="$1" project="$2" port="$3"
  mkdir -p "$dir"
  cp "$ROOT/deploy/init-env.sh" "$ROOT/deploy/.env.example" "$dir/"
  bash -n "$dir/init-env.sh"
  bash "$dir/init-env.sh" >/dev/null
  local env="$dir/.env"
  [[ -f "$env" ]] || fail "init-env did not create $env"
  [[ "$(stat -c '%a' "$env")" == "600" ]] || fail "expected mode 0600 on $env"
  sed -i "s|^POPH_PORT=.*|POPH_PORT=$port|" "$env"
  {
    printf 'POPH_NETWORK=%s\n' "${project}-net"
    printf 'POPH_IMAGE=%s\n' "$IMAGE"
    printf 'POPH_VERSION=%s\n' "$VERSION"
    printf 'POPH_REVISION=%s\n' "$REVISION"
  } >> "$env"
  printf '%s\n' "$env"
}

wait_health() {
  local project="$1" env_file="$2" port="$3"
  local deadline=$((SECONDS + 180))
  while :; do
    if curl --noproxy '*' -fsS "http://127.0.0.1:${port}/healthz" > "$WORK/health.json" 2>/dev/null; then
      if python3 - "$WORK/health.json" "$VERSION" 2>/dev/null <<'PY'
import json, sys
body = json.load(open(sys.argv[1]))
version = sys.argv[2]
assert body.get("status") == "ok", body
assert body.get("version") == version, (body.get("version"), version)
assert body.get("databases", {}).get("harness", 0) > 0, body
PY
      then
        return 0
      fi
    fi
    if (( SECONDS >= deadline )); then
      clean_env docker compose -p "$project" -f "$ROOT/deploy/compose.yaml" --env-file "$env_file" logs harness >&2 || true
      fail "harness at 127.0.0.1:${port} did not become healthy"
    fi
    sleep 2
  done
}

read_token() {
  local project="$1" env_file="$2"
  local token
  token="$(clean_env docker compose -p "$project" -f "$ROOT/deploy/compose.yaml" --env-file "$env_file" \
    exec -T harness cat /var/lib/poph/first-admin-token)"
  token="$(printf '%s' "$token" | tr -d '[:space:]')"
  [[ "$token" == pophg_* ]] || fail "first-admin-token did not look like a global token"
  printf '%s\n' "$token"
}

curl_auth() {
  local token="$1"
  shift
  printf 'header = "Authorization: Bearer %s"\n' "$token" | curl --noproxy '*' -fsS -K - "$@"
}

create_org() {
  local port="$1" token="$2" name="$3"
  local body
  body="$(python3 - "$name" <<'PY'
import json, sys
print(json.dumps({"name": sys.argv[1]}))
PY
)"
  curl_auth "$token" -H 'Content-Type: application/json' -d "$body" \
    "http://127.0.0.1:${port}/admin/v1/orgs"
}

org_exists() {
  local port="$1" token="$2" org_id="$3"
  curl_auth "$token" "http://127.0.0.1:${port}/admin/v1/orgs" | \
    python3 -c '
import json, sys
body = json.load(sys.stdin)
ids = [item.get("id") for item in body.get("items", [])]
assert sys.argv[1] in ids, (sys.argv[1], ids)
' "$org_id"
}

assert_ports() {
  local project="$1" port="$2"
  shift 2
  local containers_json="$WORK/containers-${project}.json"
  python3 - "$project" "$port" "$containers_json" "$@" <<'PY'
import json, subprocess, sys
project = sys.argv[1]
expected_port = sys.argv[2]
out_path = sys.argv[3]
expected_services = sys.argv[4:]
ids = subprocess.check_output(
    ["docker", "ps", "-q", "--filter", f"label=com.docker.compose.project={project}"],
    text=True,
).split()
assert ids, f"no containers for project {project}"
containers = []
bindings = []
for cid in ids:
    info = json.loads(subprocess.check_output(["docker", "inspect", cid], text=True))[0]
    name = info["Name"].lstrip("/")
    labels = info.get("Config", {}).get("Labels") or {}
    assert labels.get("com.docker.compose.project") == project, name
    containers.append({
        "name": name,
        "service": labels.get("com.docker.compose.service"),
        "networks": sorted((info.get("NetworkSettings", {}).get("Networks") or {}).keys()),
        "ports": info.get("NetworkSettings", {}).get("Ports"),
    })
    ports = info.get("NetworkSettings", {}).get("Ports") or {}
    for container_port, entries in ports.items():
        if entries:
            for entry in entries:
                bindings.append((name, container_port, entry.get("HostIp"), entry.get("HostPort")))
services = {item["service"] for item in containers}
for service in expected_services:
    assert service in services, (service, services)
assert len(containers) == len(expected_services), (services, expected_services)
assert bindings, "no published port found"
for name, container_port, host_ip, host_port in bindings:
    assert host_ip == "127.0.0.1", (name, host_ip)
    assert host_port == expected_port, (name, host_port, expected_port)
    assert container_port == "7480/tcp", (name, container_port)
    assert "harness" in name, name
expected_network = f"{project}-net"
for item in containers:
    assert expected_network in item["networks"], (item["name"], item["networks"])
json.dump(containers, open(out_path, "w"), indent=2)
PY
}

assert_image_metadata() {
  local inspect_json="$WORK/image-inspect.json"
  docker image inspect "$IMAGE" > "$inspect_json"
  python3 - "$inspect_json" "$VERSION" "$REVISION" "$OWN_IMAGE" <<'PY'
import json, sys
data = json.load(open(sys.argv[1]))[0]
version, revision, own = sys.argv[2], sys.argv[3], sys.argv[4] == "1"
cfg = data["Config"]
labels = cfg.get("Labels") or {}
errors = []
if cfg.get("User") != "10001:10001":
    errors.append(f"User={cfg.get('User')!r}")
if cfg.get("Entrypoint") != ["/opt/poph/bin/poph"]:
    errors.append(f"Entrypoint={cfg.get('Entrypoint')!r}")
if cfg.get("Cmd") != ["serve", "--managed"]:
    errors.append(f"Cmd={cfg.get('Cmd')!r}")
if cfg.get("WorkingDir") != "/var/lib/poph":
    errors.append(f"WorkingDir={cfg.get('WorkingDir')!r}")
if "7480/tcp" not in (cfg.get("ExposedPorts") or {}):
    errors.append("7480/tcp not exposed")
env = dict(item.split("=", 1) for item in (cfg.get("Env") or []) if "=" in item)
for key, value in {
    "POPH_SERVER_ADDRESS": "0.0.0.0",
    "POPH_SERVER_PORT": "7480",
    "POPH_DATA_DIRECTORY": "/var/lib/poph",
    "POPH_DATA_MODELS": "/opt/poph/models",
}.items():
    if env.get(key) != value:
        errors.append(f"{key}={env.get(key)!r}")
for key, expected in {
    "org.opencontainers.image.title": "POP Harness",
    "org.opencontainers.image.source": "https://github.com/vallewillian-source/pop-harness",
    "org.opencontainers.image.version": version,
    "org.opencontainers.image.licenses": "AGPL-3.0-or-later",
}.items():
    if labels.get(key) != expected:
        errors.append(f"label {key}={labels.get(key)!r}")
if own and labels.get("org.opencontainers.image.revision") != revision:
    errors.append(f"label revision={labels.get('org.opencontainers.image.revision')!r}")
if not labels.get("org.opencontainers.image.description"):
    errors.append("missing description label")
health = cfg.get("Healthcheck") or {}
test = health.get("Test") or []
if not any("127.0.0.1:7480/healthz" in str(part) for part in test):
    errors.append(f"Healthcheck={test!r}")
assert not errors, errors
PY
  pass "image metadata (user 10001, OCI labels, entrypoint serve --managed, healthcheck)"
}

wait_evolution() {
  local project="$1" env_file="$2"
  local deadline=$((SECONDS + 240))
  while :; do
    if clean_env docker compose -p "$project" -f "$ROOT/deploy/compose.yaml" --env-file "$env_file" \
      --profile whatsapp exec -T harness curl --noproxy '*' -fsS http://evolution:8080/ >/dev/null 2>&1; then
      return 0
    fi
    if (( SECONDS >= deadline )); then
      clean_env docker compose -p "$project" -f "$ROOT/deploy/compose.yaml" --env-file "$env_file" \
        --profile whatsapp logs evolution >&2 || true
      fail "Evolution API did not become reachable at http://evolution:8080"
    fi
    sleep 2
  done
}

evolution_create_instance() {
  local project="$1" env_file="$2" key="$3" name="$4"
  local body
  body="$(python3 - "$name" <<'PY'
import json, sys
print(json.dumps({"instanceName": sys.argv[1], "integration": "WHATSAPP-BAILEYS", "qrcode": True}))
PY
)"
  printf 'header = "apikey: %s"\n' "$key" | \
    clean_env docker compose -p "$project" -f "$ROOT/deploy/compose.yaml" --env-file "$env_file" \
      --profile whatsapp exec -T harness \
      curl --noproxy '*' --max-time 90 -fsS -K - -H 'Content-Type: application/json' -d "$body" \
      http://evolution:8080/instance/create
}

evolution_has_instance() {
  local project="$1" env_file="$2" key="$3" name="$4"
  local output
  output="$(printf 'header = "apikey: %s"\n' "$key" | \
    clean_env docker compose -p "$project" -f "$ROOT/deploy/compose.yaml" --env-file "$env_file" \
      --profile whatsapp exec -T harness \
      curl --noproxy '*' --max-time 30 -fsS -K - http://evolution:8080/instance/fetchInstances)"
  printf '%s' "$output" | python3 -c '
import json, sys
items = json.load(sys.stdin)
names = [item.get("name") for item in items]
assert sys.argv[1] in names, (sys.argv[1], names)
' "$name"
}

check_container_env() {
  local project="$1" env_file="$2" service="$3"
  local inspect_json="$WORK/inspect-${project}-${service}.json"
  local cid
  cid="$(clean_env docker compose -p "$project" -f "$ROOT/deploy/compose.yaml" --env-file "$env_file" ps -q "$service")"
  [[ -n "$cid" ]] || fail "no container for service $service in $project"
  docker inspect "$cid" > "$inspect_json"
  printf '%s\n' "$inspect_json"
}

assert_harness_container_env() {
  local project="$1" env_file="$2"
  local inspect_json
  inspect_json="$(check_container_env "$project" "$env_file" harness)"
  python3 - "$inspect_json" "$env_file" <<'PY'
import json, sys
info = json.load(open(sys.argv[1]))[0]
env = dict(item.split("=", 1) for item in info["Config"]["Env"] if "=" in item)
file_values = {}
for line in open(sys.argv[2]):
    line = line.strip()
    if not line or line.startswith("#") or "=" not in line:
        continue
    key, value = line.split("=", 1)
    file_values[key] = value
expected = {
    "POPH_SERVER_ADDRESS": "0.0.0.0",
    "POPH_SERVER_PORT": "7480",
    "POPH_DATA_DIRECTORY": "/var/lib/poph",
    "POPH_DATA_MODELS": "/opt/poph/models",
    "POPH_EVOLUTION_URL_BASE": "http://evolution:8080",
    "POPH_EVOLUTION_WEBHOOK_BASE_URL": "http://harness:7480",
}
for key, value in expected.items():
    assert env.get(key) == value, (key, env.get(key))
assert env.get("EVOLUTION_API_KEY") == file_values.get("EVOLUTION_API_KEY")
assert env.get("EVOLUTION_API_KEY"), "EVOLUTION_API_KEY is empty"
PY
  pass "harness container environment matches .env and Compose wiring"
}

assert_evolution_env() {
  local project="$1" env_file="$2"
  local inspect_json
  inspect_json="$(check_container_env "$project" "$env_file" evolution)"
  python3 - "$inspect_json" "$env_file" <<'PY'
import json, sys
info = json.load(open(sys.argv[1]))[0]
image = info["Config"]["Image"]
assert image == "evoapicloud/evolution-api:v2.3.8@sha256:b2712c06caf333c7a7ade3bbbdd25f70c32abb74537ec75f786c24c99675deb3", image
env = dict(item.split("=", 1) for item in info["Config"]["Env"] if "=" in item)
file_values = {}
for line in open(sys.argv[2]):
    line = line.strip()
    if not line or line.startswith("#") or "=" not in line:
        continue
    key, value = line.split("=", 1)
    file_values[key] = value
expected = {
    "TELEMETRY_ENABLED": "false",
    "WEBHOOK_GLOBAL_ENABLED": "false",
    "CACHE_LOCAL_ENABLED": "true",
    "CACHE_REDIS_ENABLED": "false",
    "DATABASE_SAVE_DATA_NEW_MESSAGE": "true",
    "DATABASE_SAVE_DATA_INSTANCE": "true",
    "DATABASE_PROVIDER": "postgresql",
    "AUTHENTICATION_API_KEY": file_values.get("EVOLUTION_API_KEY"),
    "CONFIG_SESSION_PHONE_CLIENT": "Evolution API",
}
for key, value in expected.items():
    assert env.get(key) == value, (key, env.get(key))
uri = env.get("DATABASE_CONNECTION_URI", "")
assert uri == f"postgresql://evolution:{file_values.get('POSTGRES_PASSWORD')}@postgres:5432/evolution?schema=public", uri
PY
  pass "Evolution image, telemetry/webhook off, local cache on, Postgres database wiring"
}

assert_postgres_env() {
  local project="$1" env_file="$2"
  local inspect_json
  inspect_json="$(check_container_env "$project" "$env_file" postgres)"
  python3 - "$inspect_json" "$env_file" <<'PY'
import json, sys
info = json.load(open(sys.argv[1]))[0]
image = info["Config"]["Image"]
assert image == "postgres:17.12-alpine@sha256:84962f84a57fd2e6333de040999ad81cb6497e10bbf428579955fec06c5db325", image
env = dict(item.split("=", 1) for item in info["Config"]["Env"] if "=" in item)
file_values = {}
for line in open(sys.argv[2]):
    line = line.strip()
    if not line or line.startswith("#") or "=" not in line:
        continue
    key, value = line.split("=", 1)
    file_values[key] = value
assert env.get("POSTGRES_USER") == "evolution"
assert env.get("POSTGRES_DB") == "evolution"
assert env.get("POSTGRES_PASSWORD") == file_values.get("POSTGRES_PASSWORD")
assert env.get("POSTGRES_PASSWORD"), "POSTGRES_PASSWORD is empty"
PY
  pass "Postgres image pinned with digest and generated password"
}

assert_harness_runtime() {
  local project="$1" env_file="$2"
  local compose=(clean_env docker compose -p "$project" -f "$ROOT/deploy/compose.yaml" --env-file "$env_file")
  "${compose[@]}" exec -T harness id -u | grep -qx '10001' || fail "harness container is not running as uid 10001"
  "${compose[@]}" exec -T harness test -x /opt/poph/bin/poph || fail "poph binary missing"
  "${compose[@]}" exec -T harness test -x /opt/poph/bin/poph-extractor || fail "poph-extractor binary missing"
  "${compose[@]}" exec -T harness test -f /opt/poph/LICENSE || fail "LICENSE missing in image"
  "${compose[@]}" exec -T harness test -f /opt/poph/THIRD_PARTY_NOTICES.md || fail "THIRD_PARTY_NOTICES.md missing in image"
  "${compose[@]}" exec -T harness sh -c \
    'test "$(stat -c %a /var/lib/poph/secrets)" = 700 && test "$(stat -c %a /var/lib/poph/secrets/cipher.key)" = 600 && test "$(stat -c %a /var/lib/poph/first-admin-token)" = 600 && test "$(stat -c %a /var/lib/poph/managed.json)" = 600' \
    || fail "managed files do not have the expected permissions"
  "${compose[@]}" exec -T harness /opt/poph/bin/poph --version | grep -q "$VERSION" || fail "poph --version does not report $VERSION"
  local expected_model_sha expected_tokenizer_sha actual_model_sha actual_tokenizer_sha
  local installation_source="$ROOT/crates/poph-rag/src/installation.rs"
  expected_model_sha="$(python3 -c 'import re, sys; m = re.search(r"pub const " + sys.argv[2] + r": &str\s*=\s*\"([0-9a-f]+)\"", open(sys.argv[1]).read()); assert m, sys.argv[2]; print(m.group(1))' "$installation_source" MODEL_SHA256)"
  expected_tokenizer_sha="$(python3 -c 'import re, sys; m = re.search(r"pub const " + sys.argv[2] + r": &str\s*=\s*\"([0-9a-f]+)\"", open(sys.argv[1]).read()); assert m, sys.argv[2]; print(m.group(1))' "$installation_source" TOKENIZER_SHA256)"
  [[ -n "$expected_model_sha" && -n "$expected_tokenizer_sha" ]] || fail "could not read pinned model checksums from source"
  actual_model_sha="$("${compose[@]}" exec -T harness sha256sum /opt/poph/models/model_int8.onnx | awk '{print $1}')"
  actual_tokenizer_sha="$("${compose[@]}" exec -T harness sha256sum /opt/poph/models/tokenizer.json | awk '{print $1}')"
  [[ "$actual_model_sha" == "$expected_model_sha" ]] || fail "model_int8.onnx checksum mismatch"
  [[ "$actual_tokenizer_sha" == "$expected_tokenizer_sha" ]] || fail "tokenizer.json checksum mismatch"
  pass "runtime uid 10001, binaries, notices, managed permissions and embedding model checksums"
}

assert_console_served() {
  local port="$1"
  local body
  body="$(curl --noproxy '*' -fsS "http://127.0.0.1:${port}/")"
  printf '%s' "$body" | grep -qi '<!doctype html\|<html' || fail "Console HTML is not served at /"
  curl --noproxy '*' -fsS "http://127.0.0.1:${port}/admin/v1/ui-config" >/dev/null || fail "ui-config is not public"
  local code
  code="$(curl --noproxy '*' -sS -o /dev/null -w '%{http_code}' "http://127.0.0.1:${port}/admin/v1/orgs")"
  [[ "$code" == "401" ]] || fail "expected 401 without a token, got $code"
  pass "Console HTML and public ui-config served; admin API refuses requests without a token"
}

assert_config_default() {
  local project="$1" env_file="$2" port="$3"
  local config_json="$WORK/config-default.json"
  local compose_config
  compose_config="$(clean_env docker compose -p "$project" -f "$ROOT/deploy/compose.yaml" --env-file "$env_file" config --format json)"
  printf '%s\n' "$compose_config" > "$config_json"
  python3 - "$config_json" "$port" "$env_file" <<'PY'
import json, sys
config = json.load(open(sys.argv[1]))
port = sys.argv[2]
services = config.get("services", {})
assert set(services) == {"harness"}, list(services)
harness = services["harness"]
ports = harness.get("ports") or []
assert len(ports) == 1, ports
entry = ports[0]
assert entry.get("host_ip") == "127.0.0.1", entry
assert str(entry.get("published")) == port, entry
assert entry.get("target") == 7480, entry
assert str(entry.get("protocol", "tcp")) == "tcp", entry
assert harness.get("restart") == "unless-stopped", harness.get("restart")
grace = harness.get("stop_grace_period")
assert grace, "missing stop_grace_period"
if isinstance(grace, str) and grace.endswith("s") and grace[:-1].isdigit():
    assert int(grace[:-1]) >= 30, grace
env = harness["environment"]
assert env["POPH_DATA_DIRECTORY"] == "/var/lib/poph"
assert env["POPH_DATA_MODELS"] == "/opt/poph/models"
assert env["POPH_SERVER_ADDRESS"] == "0.0.0.0"
assert str(env["POPH_SERVER_PORT"]) == "7480"
volumes = harness.get("volumes") or []
assert any(v.get("source") == "poph-data" and v.get("target") == "/var/lib/poph" for v in volumes), volumes
PY
  pass "compose config (default profile): only harness, port 127.0.0.1:${port}->7480, restart and volume"
}

assert_config_whatsapp() {
  local project="$1" env_file="$2" port="$3"
  local config_json="$WORK/config-whatsapp.json"
  local compose_config
  compose_config="$(clean_env docker compose -p "$project" -f "$ROOT/deploy/compose.yaml" --env-file "$env_file" --profile whatsapp config --format json)"
  printf '%s\n' "$compose_config" > "$config_json"
  python3 - "$config_json" "$port" "$env_file" <<'PY'
import json, sys
config = json.load(open(sys.argv[1]))
port = sys.argv[2]
services = config.get("services", {})
assert set(services) == {"harness", "evolution", "postgres"}, set(services)
for name in ("evolution", "postgres"):
    assert not (services[name].get("ports") or []), (name, services[name].get("ports"))
assert not services["evolution"].get("ports")
assert services["evolution"]["image"] == "evoapicloud/evolution-api:v2.3.8@sha256:b2712c06caf333c7a7ade3bbbdd25f70c32abb74537ec75f786c24c99675deb3"
assert services["postgres"]["image"] == "postgres:17.12-alpine@sha256:84962f84a57fd2e6333de040999ad81cb6497e10bbf428579955fec06c5db325"
env = services["evolution"]["environment"]
for key, value in {
    "TELEMETRY_ENABLED": "false",
    "WEBHOOK_GLOBAL_ENABLED": "false",
    "CACHE_LOCAL_ENABLED": "true",
    "CACHE_REDIS_ENABLED": "false",
    "DATABASE_SAVE_DATA_NEW_MESSAGE": "true",
    "DATABASE_PROVIDER": "postgresql",
}.items():
    assert str(env.get(key)) == value, (key, env.get(key))
harness_ports = services["harness"].get("ports") or []
assert len(harness_ports) == 1
assert harness_ports[0].get("host_ip") == "127.0.0.1"
assert str(harness_ports[0].get("published")) == port
assert harness_ports[0].get("target") == 7480
PY
  pass "compose config (whatsapp profile): Evolution and Postgres pinned, no published ports"
}

assert_config_local_model() {
  local project="$1" env_file="$2"
  local config_json="$WORK/config-local-model.json"
  local compose_config
  compose_config="$(clean_env docker compose -p "$project" -f "$ROOT/deploy/compose.yaml" --env-file "$env_file" --profile whatsapp --profile local-model config --format json)"
  printf '%s\n' "$compose_config" > "$config_json"
  python3 - "$config_json" <<'PY'
import json, sys
config = json.load(open(sys.argv[1]))
services = config.get("services", {})
ollama = services.get("ollama")
assert ollama, "ollama service missing"
assert ollama["image"] == "ollama/ollama:0.40.26@sha256:668c3d617fb5909328accbb74eb435e2fde5573a6b8227636c6d90fa0abf52b5"
assert not (ollama.get("ports") or []), ollama.get("ports")
assert str(ollama["environment"].get("OLLAMA_CONTEXT_LENGTH")) == "32768"
volumes = ollama.get("volumes") or []
assert any(v.get("source") == "ollama-data" and v.get("target") == "/root/.ollama" for v in volumes), volumes
PY
  pass "compose config (local-model profile): Ollama pinned, own volume, no published port, context 32768"
}

assert_config_own_evolution() {
  local own_env="$WORK/own-evolution.env"
  printf '%s\n' \
    'POPH_EVOLUTION_URL_BASE=http://evolution-api:8080' \
    'POPH_EVOLUTION_WEBHOOK_BASE_URL=http://harness:7480' \
    'EVOLUTION_API_KEY=own-evolution-test-key' > "$own_env"
  local config_json="$WORK/config-own.json"
  local compose_config
  compose_config="$(clean_env docker compose -p "${BASE_PROJECT}-own" -f "$ROOT/deploy/compose.yaml" --env-file "$own_env" config --format json)"
  printf '%s\n' "$compose_config" > "$config_json"
  python3 - "$config_json" <<'PY'
import json, sys
config = json.load(open(sys.argv[1]))
services = config.get("services", {})
assert set(services) == {"harness"}, list(services)
env = services["harness"]["environment"]
assert env["POPH_EVOLUTION_URL_BASE"] == "http://evolution-api:8080", env
assert env["POPH_EVOLUTION_WEBHOOK_BASE_URL"] == "http://harness:7480", env
assert env["EVOLUTION_API_KEY"] == "own-evolution-test-key", env
PY
  pass "compose config (own Evolution): only the three integration variables are required"
}

assert_no_secret_in_image() {
  local secrets_file="$1"
  local history_file="$WORK/image-history.txt"
  local config_file="$WORK/image-inspect.json"
  docker history --no-trunc --format '{{.CreatedBy}}' "$IMAGE" > "$history_file"
  python3 - "$config_file" "$history_file" "$WORK/docker-build.log" "$secrets_file" <<'PY'
import json, sys
config_path, history_path, build_log_path = sys.argv[1], sys.argv[2], sys.argv[3]
secrets = [line.rstrip("\n") for line in open(sys.argv[4]) if line.strip()]
assert secrets, "no secret values to scan"
config = json.load(open(config_path))[0]["Config"]
haystacks = []
for item in (config.get("Env") or []):
    key, value = item.split("=", 1) if "=" in item else (item, "")
    haystacks.append(("image env " + key, value))
for key, value in (config.get("Labels") or {}).items():
    haystacks.append(("image label " + key, value))
for line in open(history_path, errors="replace"):
    haystacks.append(("image history", line))
try:
    for line in open(build_log_path, errors="replace"):
        haystacks.append(("build log", line))
except FileNotFoundError:
    pass
for where, text in haystacks:
    for index, secret in enumerate(secrets):
        assert secret not in text, f"secret #{index} found in {where}"
PY
  local cid
  cid="$(docker create "$IMAGE")"
  docker export "$cid" > "$WORK/image.tar"
  docker rm -f "$cid" >/dev/null
  mkdir -p "$WORK/rootfs"
  tar -xf "$WORK/image.tar" -C "$WORK/rootfs"
  python3 - "$WORK/rootfs" "$secrets_file" <<'PY'
import os, sys
root = sys.argv[1]
secrets = [line.rstrip("\n").encode() for line in open(sys.argv[2]) if line.strip()]
assert secrets, "no secret values to scan"
max_len = max(len(item) for item in secrets)
forbidden_names = {".env", "cipher.key", "first-admin-token", "managed.json", "poph.toml"}
found_names = []
for directory, dirs, files in os.walk(root):
    for name in files:
        if name in forbidden_names:
            found_names.append(os.path.join(directory, name))
assert not found_names, found_names
for directory, dirs, files in os.walk(root):
    for name in files:
        path = os.path.join(directory, name)
        if os.path.islink(path) or not os.path.isfile(path):
            continue
        with open(path, "rb") as handle:
            tail = b""
            while True:
                block = handle.read(1024 * 1024)
                if not block:
                    break
                data = tail + block
                for index, secret in enumerate(secrets):
                    assert secret not in data, f"secret #{index} found in image file {os.path.relpath(path, root)}"
                tail = data[-max_len:]
PY
  rm -rf "$WORK/rootfs" "$WORK/image.tar"
  pass "image secret scan: no .env value, generated key or token in config, history, build log or layers"
}

printf '%s\n' "compose-smoke: starting (first image build is heavy: allow 10-25 minutes; later runs reuse the Docker build cache)"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -n 1)"
[[ -n "$VERSION" ]] || fail "could not read workspace version from Cargo.toml"
REVISION="$(git -C "$ROOT" rev-parse HEAD 2>/dev/null || printf 'unknown')"
if [[ -z "$IMAGE" ]]; then
  IMAGE="poph-launch-image:${STAMP}-$$"
  OWN_IMAGE=1
fi

BASELINE_INIT_DIR="$WORK/init-check"
mkdir -p "$BASELINE_INIT_DIR"
cp "$ROOT/deploy/init-env.sh" "$ROOT/deploy/.env.example" "$BASELINE_INIT_DIR/"
bash -n "$ROOT/deploy/init-env.sh"
bash "$BASELINE_INIT_DIR/init-env.sh" >/dev/null
[[ "$(stat -c '%a' "$BASELINE_INIT_DIR/.env")" == "600" ]] || fail "init-env did not write mode 0600"
grep -Eq '^EVOLUTION_API_KEY=[0-9a-f]{32,}$' "$BASELINE_INIT_DIR/.env" || fail "init-env did not generate EVOLUTION_API_KEY"
grep -Eq '^POSTGRES_PASSWORD=[0-9a-f]{32,}$' "$BASELINE_INIT_DIR/.env" || fail "init-env did not generate POSTGRES_PASSWORD"
if grep -q '__' "$BASELINE_INIT_DIR/.env"; then
  fail "init-env left placeholders in .env"
fi
sha_before="$(sha256sum "$BASELINE_INIT_DIR/.env" | awk '{print $1}')"
if bash "$BASELINE_INIT_DIR/init-env.sh" >"$WORK/init-second.out" 2>"$WORK/init-second.err"; then
  fail "init-env overwrote an existing .env"
fi
grep -qi 'refusing to overwrite' "$WORK/init-second.err" || fail "init-env refusal message missing"
sha_after="$(sha256sum "$BASELINE_INIT_DIR/.env" | awk '{print $1}')"
[[ "$sha_before" == "$sha_after" ]] || fail "init-env changed an existing .env"
pass "init-env: generated secrets, mode 0600, refuses to overwrite"

EMPTY_ENV="$WORK/empty.env"
: > "$EMPTY_ENV"
if clean_env docker compose -p "${BASE_PROJECT}-noenv" -f "$ROOT/deploy/compose.yaml" \
  --env-file "$EMPTY_ENV" config >"$WORK/noenv.out" 2>"$WORK/noenv.err"; then
  fail "compose config succeeded without .env"
fi
if ! grep -q 'init-env.sh' "$WORK/noenv.err"; then
  cat "$WORK/noenv.err" >&2
  fail "compose config without .env did not point to init-env.sh"
fi
pass "compose without .env stops with a message pointing to deploy/init-env.sh"

if [[ "$OWN_IMAGE" -eq 1 ]]; then
  printf 'compose-smoke: building %s (Rust release, Console, embedding model)\n' "$IMAGE"
  if ! docker build -f "$ROOT/deploy/Dockerfile" \
    --build-arg "VERSION=$VERSION" --build-arg "REVISION=$REVISION" \
    -t "$IMAGE" "$ROOT" > "$WORK/docker-build.log" 2>&1; then
    tail -n 120 "$WORK/docker-build.log" >&2
    fail "docker build failed"
  fi
  pass "image built: $IMAGE"
fi
assert_image_metadata

BASE_PORT="${POPH_SMOKE_BASE_PORT:-$(pick_port)}"
WA_PORT="${POPH_SMOKE_WA_PORT:-$(pick_port)}"
[[ "$BASE_PORT" != "$WA_PORT" ]] || WA_PORT="$(pick_port)"
BASE_ENV_FILE="$(prepare_env_dir "$WORK/base-deploy" "$BASE_PROJECT" "$BASE_PORT")"
WA_ENV_FILE="$(prepare_env_dir "$WORK/wa-deploy" "$WA_PROJECT" "$WA_PORT")"

compose_base() {
  clean_env docker compose -p "$BASE_PROJECT" -f "$ROOT/deploy/compose.yaml" --env-file "$BASE_ENV_FILE" "$@"
}
compose_wa() {
  clean_env docker compose -p "$WA_PROJECT" -f "$ROOT/deploy/compose.yaml" --env-file "$WA_ENV_FILE" "$@"
}

assert_config_default "$BASE_PROJECT" "$BASE_ENV_FILE" "$BASE_PORT"
assert_config_whatsapp "$WA_PROJECT" "$WA_ENV_FILE" "$WA_PORT"
assert_config_local_model "$WA_PROJECT" "$WA_ENV_FILE"
assert_config_own_evolution

compose_base up -d --no-build >/dev/null 2>&1
wait_health "$BASE_PROJECT" "$BASE_ENV_FILE" "$BASE_PORT"
assert_ports "$BASE_PROJECT" "$BASE_PORT" harness
pass "default stack up from scratch: only harness, published only on 127.0.0.1:${BASE_PORT}"
assert_harness_runtime "$BASE_PROJECT" "$BASE_ENV_FILE"
assert_harness_container_env "$BASE_PROJECT" "$BASE_ENV_FILE"

base_token="$(read_token "$BASE_PROJECT" "$BASE_ENV_FILE")"
if compose_base logs harness 2>&1 | grep -Fq -- "$base_token"; then
  fail "first-admin token value appeared in the harness logs"
fi
pass "managed startup: token readable only from first-admin-token, never logged"
assert_console_served "$BASE_PORT"

base_org_name="Smoke Org ${STAMP}"
base_org_response="$(create_org "$BASE_PORT" "$base_token" "$base_org_name")"
base_org_id="$(python3 -c 'import json,sys; body=json.load(sys.stdin); assert body.get("id"); print(body["id"])' <<<"$base_org_response")"
org_exists "$BASE_PORT" "$base_token" "$base_org_id"
pass "login with first-admin-token and persistent org creation"

compose_base restart harness >/dev/null 2>&1
wait_health "$BASE_PROJECT" "$BASE_ENV_FILE" "$BASE_PORT"
base_token_after_restart="$(read_token "$BASE_PROJECT" "$BASE_ENV_FILE")"
[[ "$base_token_after_restart" == "$base_token" ]] || fail "token changed across restart"
org_exists "$BASE_PORT" "$base_token" "$base_org_id"
pass "default stack restart keeps token and org data"

compose_base down >/dev/null 2>&1
compose_base up -d --no-build >/dev/null 2>&1
wait_health "$BASE_PROJECT" "$BASE_ENV_FILE" "$BASE_PORT"
base_token_after_recreate="$(read_token "$BASE_PROJECT" "$BASE_ENV_FILE")"
[[ "$base_token_after_recreate" == "$base_token" ]] || fail "token changed across recreate"
org_exists "$BASE_PORT" "$base_token" "$base_org_id"
pass "default stack recreate (down + up preserving volume) keeps token, key and org data"

compose_wa --profile whatsapp up -d --no-build >/dev/null 2>&1
wait_health "$WA_PROJECT" "$WA_ENV_FILE" "$WA_PORT"
wait_evolution "$WA_PROJECT" "$WA_ENV_FILE"
assert_ports "$WA_PROJECT" "$WA_PORT" harness evolution postgres
pass "whatsapp stack up from scratch: only harness port on 127.0.0.1:${WA_PORT}; Evolution and Postgres private"
assert_harness_container_env "$WA_PROJECT" "$WA_ENV_FILE"
assert_evolution_env "$WA_PROJECT" "$WA_ENV_FILE"
assert_postgres_env "$WA_PROJECT" "$WA_ENV_FILE"
WA_ENV_KEY="$(read_env_value "$WA_ENV_FILE" EVOLUTION_API_KEY)"
evolution_create_instance "$WA_PROJECT" "$WA_ENV_FILE" "$WA_ENV_KEY" "pophsmoke" >/dev/null
evolution_has_instance "$WA_PROJECT" "$WA_ENV_FILE" "$WA_ENV_KEY" "pophsmoke"
pass "Evolution API reachable from harness over the Compose network; instance created"

wa_token="$(read_token "$WA_PROJECT" "$WA_ENV_FILE")"
wa_org_response="$(create_org "$WA_PORT" "$wa_token" "Smoke WA ${STAMP}")"
wa_org_id="$(python3 -c 'import json,sys; body=json.load(sys.stdin); assert body.get("id"); print(body["id"])' <<<"$wa_org_response")"
org_exists "$WA_PORT" "$wa_token" "$wa_org_id"
compose_wa --profile whatsapp restart harness >/dev/null 2>&1
wait_health "$WA_PROJECT" "$WA_ENV_FILE" "$WA_PORT"
[[ "$(read_token "$WA_PROJECT" "$WA_ENV_FILE")" == "$wa_token" ]] || fail "token changed across harness restart"
org_exists "$WA_PORT" "$wa_token" "$wa_org_id"
compose_wa --profile whatsapp restart evolution >/dev/null 2>&1
wait_evolution "$WA_PROJECT" "$WA_ENV_FILE"
evolution_has_instance "$WA_PROJECT" "$WA_ENV_FILE" "$WA_ENV_KEY" "pophsmoke"
pass "whatsapp stack restart keeps harness data and the Evolution instance in local cache/Postgres"
compose_wa --profile whatsapp down >/dev/null 2>&1
compose_wa --profile whatsapp up -d --no-build >/dev/null 2>&1
wait_health "$WA_PROJECT" "$WA_ENV_FILE" "$WA_PORT"
wait_evolution "$WA_PROJECT" "$WA_ENV_FILE"
[[ "$(read_token "$WA_PROJECT" "$WA_ENV_FILE")" == "$wa_token" ]] || fail "token changed across whatsapp recreate"
org_exists "$WA_PORT" "$wa_token" "$wa_org_id"
evolution_has_instance "$WA_PROJECT" "$WA_ENV_FILE" "$WA_ENV_KEY" "pophsmoke"
assert_ports "$WA_PROJECT" "$WA_PORT" harness evolution postgres
pass "whatsapp stack recreate keeps harness data and the Evolution instance (no Redis needed)"

base_cipher_key="$(compose_base exec -T harness cat /var/lib/poph/secrets/cipher.key | tr -d '[:space:]')"
[[ -n "$base_cipher_key" ]] || fail "could not read generated cipher key"
wa_cipher_key="$(compose_wa exec -T harness cat /var/lib/poph/secrets/cipher.key | tr -d '[:space:]')"
[[ -n "$wa_cipher_key" ]] || fail "could not read generated cipher key for whatsapp project"
secrets_file="$WORK/secrets.txt"
: > "$secrets_file"
chmod 600 "$secrets_file"
for value in "$base_token" "$base_cipher_key" "$wa_token" "$wa_cipher_key" \
  "$(read_env_value "$BASE_ENV_FILE" EVOLUTION_API_KEY)" \
  "$(read_env_value "$BASE_ENV_FILE" POSTGRES_PASSWORD)" \
  "$(read_env_value "$BASE_ENV_FILE" LLM_API_KEY)" \
  "$(read_env_value "$WA_ENV_FILE" EVOLUTION_API_KEY)" \
  "$(read_env_value "$WA_ENV_FILE" POSTGRES_PASSWORD)" \
  "$(read_env_value "$WA_ENV_FILE" LLM_API_KEY)"; do
  if [[ -n "$value" && ${#value} -ge 12 ]]; then
    printf '%s\n' "$value" >> "$secrets_file"
  fi
done
assert_no_secret_in_image "$secrets_file"

printf '\ncompose-smoke: OK (base project %s, whatsapp project %s, image %s)\n' \
  "$BASE_PROJECT" "$WA_PROJECT" "$IMAGE"
