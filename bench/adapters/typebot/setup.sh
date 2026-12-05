#!/usr/bin/env bash
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
cd "$here"

base_url=${TYPEBOT_BASE_URL:-http://localhost:18810}
viewer_url=${TYPEBOT_VIEWER_URL:-http://127.0.0.1:18811}
model=${BENCH_MODEL:-deepseek-v4.1-flash}
model_base_url=${BENCH_MODEL_BASE_URL:-https://opencode.ai/inference/go/openai/v1}
key_file=${OPENCODE_GO_BENCH_KEY_FILE:-$HOME/.secrets/opencode-go-bench}
state_dir="$here/.state"
compose=(docker compose -f "$here/docker-compose.yml")

mkdir -p "$state_dir/mock"
chmod 700 "$state_dir"

if [[ -n "${OPENCODE_GO_BENCH_KEY:-}" ]]; then
  bench_key=$OPENCODE_GO_BENCH_KEY
else
  if [[ ! -r "$key_file" ]]; then
    echo "setup: cannot read the model key from $key_file" >&2
    echo "setup: put the key there or export OPENCODE_GO_BENCH_KEY" >&2
    exit 1
  fi
  bench_key=$(tr -d '[:space:]' < "$key_file")
fi

if [[ -z "$bench_key" ]]; then
  echo "setup: the model key is empty" >&2
  exit 1
fi
export BENCH_KEY="$bench_key"
export BENCH_BASE_URL="$base_url"
export BENCH_MODEL="$model"
export BENCH_MODEL_BASE_URL="$model_base_url"
export BENCH_STATE_DIR="$state_dir"
export BENCH_VIEWER_URL="$viewer_url"
export BENCH_COMPOSE_FILE="$here/docker-compose.yml"

echo "setup: starting the pinned Typebot stack"
"${compose[@]}" up -d

echo "setup: waiting for the builder on $base_url"
ready=0
for _ in $(seq 1 150); do
  if curl -fsS "$base_url/api/auth/csrf" >/dev/null 2>&1; then
    ready=1
    break
  fi
  sleep 2
done
if [[ "$ready" -ne 1 ]]; then
  echo "setup: the builder did not become healthy" >&2
  "${compose[@]}" ps >&2
  exit 1
fi

api_token=$(openssl rand -hex 32)
token_hash=$(printf '%s' "$api_token" | sha256sum | cut -d' ' -f1)
export BENCH_API_TOKEN="$api_token"

echo "setup: seeding the local admin user and API token"
"${compose[@]}" exec -T typebot-db psql -U postgres -d typebot -v ON_ERROR_STOP=1 -q <<SQL
INSERT INTO "User" (id, email, name, "onboardingCategories", "createdAt", "updatedAt", "lastActivityAt", "emailVerified")
VALUES ('bench08user', 'bench08@example.com', 'BENCH-08', '[]'::jsonb, now(), now(), now(), now())
ON CONFLICT (id) DO UPDATE SET email = EXCLUDED.email, name = EXCLUDED.name, "updatedAt" = now();
INSERT INTO "ApiToken" (id, token, name, "ownerId")
VALUES ('bench08token', '$token_hash', 'BENCH-08', 'bench08user')
ON CONFLICT (id) DO UPDATE SET token = EXCLUDED.token;
SQL

echo "setup: creating the workspace, the encrypted credential and the bot"
python3 - "$here" <<'PY'
import json
import os
import subprocess
import sys
import urllib.error
import urllib.request

adapter_dir = sys.argv[1]
base_url = os.environ["BENCH_BASE_URL"]
state_dir = os.environ["BENCH_STATE_DIR"]
compose_file = os.environ["BENCH_COMPOSE_FILE"]
token = os.environ["BENCH_API_TOKEN"]
workspace_name = "BENCH-08 Typebot"
bot_name = "BENCH-08 store support"
credential_id = "bench08openai"
credential_name = "bench-openai"
model = os.environ["BENCH_MODEL"]
model_base_url = os.environ["BENCH_MODEL_BASE_URL"]


def request(method, path, body=None):
    data = None if body is None else json.dumps(body).encode("utf-8")
    headers = {"Accept": "application/json", "Authorization": f"Bearer {token}"}
    if data is not None:
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(base_url + path, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=300) as response:
            raw = response.read()
    except urllib.error.HTTPError as error:
        detail = error.read().decode("utf-8", "replace")
        raise SystemExit(f"{method} {path} failed with {error.code}: {detail[:2000]}")
    if not raw:
        return None
    return json.loads(raw)


def compose(*arguments, stdin=None):
    command = ["docker", "compose", "-f", compose_file, *arguments]
    result = subprocess.run(command, input=stdin, capture_output=True, text=True, check=False)
    if result.returncode != 0:
        raise SystemExit(
            f"setup: {' '.join(command)} failed: {result.stderr.strip()[:2000]}"
        )
    return result.stdout


def encrypted_credential(data):
    script = """
let input = "";
process.stdin.on("data", (chunk) => { input += chunk; });
process.stdin.on("end", () => {
  const crypto = require("node:crypto");
  const key = Buffer.from(process.env.ENCRYPTION_SECRET, "utf8");
  const iv = crypto.randomBytes(12);
  const cipher = crypto.createCipheriv("aes-256-gcm", key, iv);
  const encrypted = Buffer.concat([
    cipher.update(JSON.stringify(JSON.parse(input)), "utf8"),
    cipher.final(),
    cipher.getAuthTag(),
  ]);
  process.stdout.write(JSON.stringify({
    encryptedData: encrypted.toString("base64"),
    iv: iv.toString("hex"),
  }));
});
"""
    output = compose("exec", "-T", "typebot-builder", "node", "-e", script, stdin=json.dumps(data))
    return json.loads(output)


workspaces = request("GET", "/api/v1/workspaces")["workspaces"]
workspace = next((item for item in workspaces if item["name"] == workspace_name), None)
if workspace is None:
    workspace = request("POST", "/api/v1/workspaces", {"name": workspace_name})["workspace"]
workspace_id = workspace["id"]

credential = encrypted_credential({"apiKey": os.environ["BENCH_KEY"], "baseUrl": model_base_url})
sql = f"""
INSERT INTO "Credentials" (id, "workspaceId", data, name, type, iv)
VALUES ('{credential_id}', '{workspace_id}', '{credential["encryptedData"]}', '{credential_name}', 'openai', '{credential["iv"]}')
ON CONFLICT (id) DO UPDATE SET "workspaceId" = EXCLUDED."workspaceId", data = EXCLUDED.data, iv = EXCLUDED.iv, name = EXCLUDED.name, type = EXCLUDED.type;
"""
compose("exec", "-T", "typebot-db", "psql", "-U", "postgres", "-d", "typebot", "-v", "ON_ERROR_STOP=1", "-q", stdin=sql)

with open(os.path.join(adapter_dir, "bot.json"), encoding="utf-8") as handle:
    bot = json.load(handle)

found = False
for group in bot["groups"]:
    for block in group["blocks"]:
        if block.get("type") == "openai":
            block["options"]["credentialsId"] = credential_id
            block["options"]["model"] = model
            found = True
if not found:
    raise SystemExit("setup: bot.json has no openai block")
bot["name"] = bot_name

config_path = os.path.join(state_dir, "config.json")
listing = request("GET", "/api/v1/typebots?workspaceId=" + workspace_id)["typebots"]
for existing in listing:
    if existing.get("name") == bot_name:
        try:
            request("DELETE", f"/api/v1/typebots/{existing['id']}")
        except SystemExit:
            pass

imported = request(
    "POST",
    "/api/v1/typebots/import",
    {"workspaceId": workspace_id, "typebot": bot},
)
typebot_id = imported["typebot"]["id"]
request("POST", f"/api/v1/typebots/{typebot_id}/publish")

exported = request("GET", f"/api/v1/typebots/{typebot_id}")["typebot"]
with open(os.path.join(adapter_dir, "bot.json"), "w", encoding="utf-8") as handle:
    json.dump(exported, handle, ensure_ascii=False, indent=2)
    handle.write("\n")

token_path = os.path.join(state_dir, "api-token")
with open(token_path, "w", encoding="utf-8") as handle:
    handle.write(token)
os.chmod(token_path, 0o600)

with open(config_path, "w", encoding="utf-8") as handle:
    json.dump(
        {
            "base_url": base_url,
            "viewer_url": os.environ["BENCH_VIEWER_URL"],
            "workspace_id": workspace_id,
            "typebot_id": typebot_id,
            "model": model,
            "model_base_url": model_base_url,
            "tools_endpoint": "http://bench-mock:18779",
        },
        handle,
        indent=2,
    )
    handle.write("\n")

print(f"setup: workspace {workspace_id}")
print(f"setup: bot {typebot_id}")
print("setup: credential and API token stored under .state (not versioned)")
PY

python3 - "$here" <<'PY'
import os
import sys

adapter_dir = sys.argv[1]
key = os.environ["BENCH_KEY"]
with open(os.path.join(adapter_dir, "bot.json"), encoding="utf-8") as handle:
    text = handle.read()
if key in text:
    raise SystemExit("setup: the model key leaked into bot.json")
PY

echo "setup: done"
