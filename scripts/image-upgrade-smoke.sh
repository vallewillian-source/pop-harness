#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export NO_PROXY="${NO_PROXY:+${NO_PROXY},}127.0.0.1,localhost"
export no_proxy="${no_proxy:+${no_proxy},}127.0.0.1,localhost"
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"

OLD_COMMIT_DEFAULT="c85c31dd6495bade31a7b56cdaa5247a746b296b"

USAGE='Usage: bash scripts/image-upgrade-smoke.sh --new-image IMAGE [--old-commit SHA] [--old-image IMAGE] [--keep]

Proves that a new POP Harness image opens and migrates a data folder created by
an older commit. The older commit is built with the current deploy/Dockerfile,
its offline CLI creates a database at the older schema version and an org, the
cipher key is placed where managed mode expects it, and the new image starts
on the same volume. The proof checks:
  - the database schema moved from the older version to the new target
  - managed mode wrote a backup of the older database under backups/<old>-*
    and the backup still has the older schema version
  - the backup log lines are present and the first admin token, cipher key and
    org created at the older schema version survive the upgrade
  - neither the token nor the cipher key value appears in the server logs
  - a new org can be created through the API after the upgrade

Default older commit: c85c31dd6495bade31a7b56cdaa5247a746b296b (schema 44,
before deploy/Dockerfile existed; the current recipe builds its tree). The old
snapshot Rust inputs are touched so a shared BuildKit Cargo cache mount cannot
reuse newer artifacts from the head build when the old image builds second.'

NEW_IMAGE=""
OLD_COMMIT="$OLD_COMMIT_DEFAULT"
OLD_IMAGE=""
KEEP=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --new-image)
      [[ $# -ge 2 && -n "$2" ]] || { printf 'image-upgrade-smoke: --new-image needs a value\n' >&2; exit 2; }
      NEW_IMAGE="$2"
      shift 2
      ;;
    --old-commit)
      [[ $# -ge 2 && -n "$2" ]] || { printf 'image-upgrade-smoke: --old-commit needs a value\n' >&2; exit 2; }
      OLD_COMMIT="$2"
      shift 2
      ;;
    --old-image)
      [[ $# -ge 2 && -n "$2" ]] || { printf 'image-upgrade-smoke: --old-image needs a value\n' >&2; exit 2; }
      OLD_IMAGE="$2"
      shift 2
      ;;
    --keep)
      KEEP=1
      shift
      ;;
    -h|--help)
      printf '%s\n' "$USAGE"
      exit 0
      ;;
    *)
      printf 'image-upgrade-smoke: unknown argument: %s\n' "$1" >&2
      printf '%s\n' "$USAGE" >&2
      exit 2
      ;;
  esac
done

if [[ -z "$NEW_IMAGE" ]]; then
  printf 'image-upgrade-smoke: --new-image is required\n' >&2
  printf '%s\n' "$USAGE" >&2
  exit 2
fi

for tool in docker curl python3 git tar sha256sum stat mktemp sed awk find; do
  command -v "$tool" >/dev/null || { printf 'image-upgrade-smoke: missing tool: %s\n' "$tool" >&2; exit 127; }
done

if ! git -C "$ROOT" rev-parse --verify "${OLD_COMMIT}^{commit}" >/dev/null 2>&1; then
  printf 'image-upgrade-smoke: old commit %s is not in this clone; fetch it with: git fetch origin %s\n' \
    "$OLD_COMMIT" "$OLD_COMMIT" >&2
  exit 2
fi
OLD_COMMIT="$(git -C "$ROOT" rev-parse --verify "${OLD_COMMIT}^{commit}")"
OLD_SHORT="${OLD_COMMIT:0:12}"

umask 077
WORK="$(mktemp -d "${TMPDIR:-/tmp}/poph-image-upgrade.XXXXXX")"
STAMP="$(date +%s)"
TAG="poph-launch-upgrade-${STAMP}-$$"
VOLUME="${TAG}-data"
NEW_CONTAINER=""
OWN_OLD_IMAGE=0
if [[ -z "$OLD_IMAGE" ]]; then
  OLD_IMAGE="${TAG}-old-image:local"
  OWN_OLD_IMAGE=1
fi

fail() {
  printf 'image-upgrade-smoke: FAIL: %s\n' "$*" >&2
  exit 1
}

pass() {
  printf 'PASS %s\n' "$*"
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

cleanup() {
  local rc="$1"
  set +e
  if [[ -n "$NEW_CONTAINER" ]]; then
    docker rm -f "$NEW_CONTAINER" >/dev/null 2>&1
  fi
  docker volume rm -f "$VOLUME" >/dev/null 2>&1
  if [[ "$OWN_OLD_IMAGE" -eq 1 && "$KEEP" -eq 0 ]]; then
    docker image rm -f "$OLD_IMAGE" >/dev/null 2>&1
  fi
  if [[ "$KEEP" -eq 1 ]]; then
    printf 'image-upgrade-smoke: kept volume %s, old image %s, new image %s and files in %s\n' \
      "$VOLUME" "$OLD_IMAGE" "$NEW_IMAGE" "$WORK" >&2
  else
    rm -rf "$WORK"
  fi
  exit "$rc"
}
trap 'cleanup $?' EXIT

docker image inspect "$NEW_IMAGE" >/dev/null 2>&1 \
  || docker pull "$NEW_IMAGE" >/dev/null 2>&1 \
  || fail "new image not found: $NEW_IMAGE"

NEW_VERSION="$(docker image inspect --format '{{index .Config.Labels "org.opencontainers.image.version"}}' "$NEW_IMAGE")"
NEW_REVISION="$(docker image inspect --format '{{index .Config.Labels "org.opencontainers.image.revision"}}' "$NEW_IMAGE")"
[[ -n "$NEW_VERSION" && "$NEW_VERSION" != "<no value>" ]] || fail "new image has no version label"
NEW_TARGET="$(python3 - "$ROOT/crates/poph-store/src/migrations.rs" <<'PY'
import re, sys
text = open(sys.argv[1], encoding="utf-8").read()
block = text.split("HARNESS_MIGRATIONS", 1)[1].split("];", 1)[0]
versions = [int(value) for value in re.findall(r"version:\s*(\d+),", block)]
assert versions, "no harness migrations in source"
print(max(versions))
PY
)" || fail "could not read the new harness schema target"

if [[ "$OWN_OLD_IMAGE" -eq 1 ]]; then
  OLD_VERSION="$(git -C "$ROOT" show "${OLD_COMMIT}:Cargo.toml" | sed -n 's/^version = "\(.*\)"/\1/p' | head -n 1)"
  [[ -n "$OLD_VERSION" ]] || fail "could not read the old workspace version"
  mkdir -p "$WORK/snapshot/deploy"
  git -C "$ROOT" archive "$OLD_COMMIT" | tar -x -C "$WORK/snapshot" \
    || fail "could not export old commit tree"
  find "$WORK/snapshot/crates" -type f -exec touch {} +
  touch "$WORK/snapshot/Cargo.toml" "$WORK/snapshot/Cargo.lock"
  cp "$ROOT/deploy/Dockerfile" "$WORK/snapshot/deploy/Dockerfile"
  cp "$ROOT/.dockerignore" "$WORK/snapshot/.dockerignore"
  printf 'image-upgrade-smoke: building old image from %s with deploy/Dockerfile (Cargo version %s)\n' \
    "$OLD_SHORT" "$OLD_VERSION"
  if ! docker build --provenance=false --sbom=false \
    --file "$WORK/snapshot/deploy/Dockerfile" \
    --build-arg "VERSION=${OLD_VERSION}" \
    --build-arg "REVISION=${OLD_COMMIT}" \
    --tag "$OLD_IMAGE" "$WORK/snapshot" > "$WORK/old-build.log" 2>&1; then
    tail -n 120 "$WORK/old-build.log" >&2
    fail "building the old image failed"
  fi
  pass "old image built from commit $OLD_SHORT (Cargo version $OLD_VERSION)"
else
  pass "using old image $OLD_IMAGE from --old-image"
fi

CIPHER_KEY="$(od -An -N32 -tx1 /dev/urandom | tr -d ' \n')"
[[ -n "$CIPHER_KEY" ]] || fail "could not generate the cipher key"
KEY_HASH="$(printf '%s\n' "$CIPHER_KEY" | sha256sum | awk '{ print $1 }')"

docker volume create "$VOLUME" >/dev/null || fail "could not create the data volume"

POPH_CIPHER_KEY="$CIPHER_KEY" docker run --rm --name "${TAG}-migrate" \
  --label "com.docker.compose.project=${TAG}" \
  -v "$VOLUME:/var/lib/poph" \
  -e POPH_DATA_DIRECTORY=/var/lib/poph \
  -e POPH_CIPHER_KEY \
  --entrypoint /opt/poph/bin/poph \
  "$OLD_IMAGE" migrate --json > "$WORK/old-migrate.json" \
  || fail "the old image could not migrate a new database"
OLD_TARGET="$(python3 - "$WORK/old-migrate.json" <<'PY'
import json, sys
try:
    data = json.load(open(sys.argv[1], encoding="utf-8"))
    print(int(data["harness"]["version_after"]))
except Exception as error:
    raise SystemExit(f"unexpected old migrate output: {error}")
PY
)" || fail "could not read the old schema version"
if [[ "$NEW_TARGET" -le "$OLD_TARGET" ]]; then
  fail "new harness schema target $NEW_TARGET is not newer than old target $OLD_TARGET"
fi
pass "old database created at schema $OLD_TARGET (new target $NEW_TARGET)"

ORG_NAME="Upgrade Org ${STAMP}"
ORG_SLUG="upgrade-${STAMP}"
POPH_CIPHER_KEY="$CIPHER_KEY" docker run --rm --name "${TAG}-org" \
  --label "com.docker.compose.project=${TAG}" \
  -v "$VOLUME:/var/lib/poph" \
  -e POPH_DATA_DIRECTORY=/var/lib/poph \
  -e POPH_CIPHER_KEY \
  --entrypoint /opt/poph/bin/poph \
  "$OLD_IMAGE" --offline org create --name "$ORG_NAME" --slug "$ORG_SLUG" --json > "$WORK/old-org.json" \
  || fail "the old image could not create an org"
ORG_ID="$(python3 - "$WORK/old-org.json" <<'PY'
import json, sys
data = json.load(open(sys.argv[1], encoding="utf-8"))
print(data["org"]["id"])
PY
)" || fail "could not read the org id created at the old schema"
[[ -n "$ORG_ID" ]] || fail "empty org id from the old image"
pass "org $ORG_SLUG created by the old commit at schema $OLD_TARGET"

printf '%s\n' "$CIPHER_KEY" | docker run --rm -i --name "${TAG}-key" \
  --label "com.docker.compose.project=${TAG}" \
  -v "$VOLUME:/var/lib/poph" \
  --entrypoint sh "$NEW_IMAGE" -c 'umask 077; mkdir -p /var/lib/poph/secrets; chmod 700 /var/lib/poph/secrets; cat > /var/lib/poph/secrets/cipher.key' \
  || fail "could not write the cipher key into the data volume"
pass "cipher key file placed in the data volume like a managed installation (value not printed)"

NEW_PORT="$(pick_port)"
NEW_CONTAINER="${TAG}-new"
docker run -d --name "$NEW_CONTAINER" \
  --label "com.docker.compose.project=${TAG}" \
  -v "$VOLUME:/var/lib/poph" \
  -p "127.0.0.1:${NEW_PORT}:7480" \
  "$NEW_IMAGE" >/dev/null || fail "could not start the new image"

deadline=$((SECONDS + 180))
while :; do
  if curl --noproxy '*' -fsS "http://127.0.0.1:${NEW_PORT}/healthz" > "$WORK/health.json" 2>/dev/null; then
    if python3 - "$WORK/health.json" "$NEW_VERSION" "$OLD_TARGET" "$NEW_TARGET" <<'PY'
import json, sys
body = json.load(open(sys.argv[1], encoding="utf-8"))
new_version, old_target, new_target = sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
assert body.get("status") == "ok", body
assert body.get("version") == new_version, (body.get("version"), new_version)
harness = int((body.get("databases") or {}).get("harness", 0))
assert harness == new_target, (harness, new_target)
assert harness > old_target, (harness, old_target)
PY
    then
      break
    fi
  fi
  if (( SECONDS >= deadline )); then
    docker logs "$NEW_CONTAINER" >&2 || true
    fail "the new image did not become healthy on the upgraded volume"
  fi
  sleep 2
done
pass "new image healthy on the old volume: schema $OLD_TARGET -> $NEW_TARGET, version $NEW_VERSION"

LOGS="$(docker logs "$NEW_CONTAINER" 2>&1 || true)"
printf '%s\n' "$LOGS" | grep -Fq 'database backup created before migration' \
  || fail "the managed mode did not log the backup before migration"
printf '%s\n' "$LOGS" | grep -Fq 'databases migrated' \
  || fail "the managed mode did not log the migration"
pass "managed mode logged the backup before migration and the migration"

BACKUP_LIST="$(docker exec "$NEW_CONTAINER" sh -c 'ls -1 /var/lib/poph/backups 2>/dev/null || true')"
BACKUP_NAME="$(printf '%s\n' "$BACKUP_LIST" | grep -E "^${OLD_TARGET}-" | head -n 1 || true)"
[[ -n "$BACKUP_NAME" ]] || fail "no backup folder named ${OLD_TARGET}-* in /var/lib/poph/backups"
docker exec "$NEW_CONTAINER" test -f "/var/lib/poph/backups/${BACKUP_NAME}/harness.db" \
  || fail "backup ${BACKUP_NAME} has no harness.db"
docker cp "$NEW_CONTAINER:/var/lib/poph/backups/${BACKUP_NAME}/harness.db" "$WORK/backup-harness.db" >/dev/null \
  || fail "could not copy the backup out of the container"
python3 - "$WORK/backup-harness.db" "$OLD_TARGET" <<'PY'
import sqlite3, sys
connection = sqlite3.connect(sys.argv[1])
row = connection.execute("SELECT max(version) FROM schema_migrations").fetchone()
connection.close()
assert row is not None and row[0] == int(sys.argv[2]), (row, sys.argv[2])
PY
pass "backup ${BACKUP_NAME}/harness.db kept at schema $OLD_TARGET"

NEW_TOKEN="$(docker exec "$NEW_CONTAINER" cat /var/lib/poph/first-admin-token | tr -d '[:space:]')"
[[ "$NEW_TOKEN" == pophg_* ]] || fail "first-admin-token does not look like a global token"
TOKEN_MODE="$(docker exec "$NEW_CONTAINER" stat -c %a /var/lib/poph/first-admin-token)"
[[ "$TOKEN_MODE" == "600" ]] || fail "first-admin-token mode is $TOKEN_MODE, expected 600"
KEY_MODE="$(docker exec "$NEW_CONTAINER" stat -c %a /var/lib/poph/secrets/cipher.key)"
[[ "$KEY_MODE" == "600" ]] || fail "cipher.key mode is $KEY_MODE, expected 600"
ACTUAL_KEY_HASH="$(docker exec "$NEW_CONTAINER" sha256sum /var/lib/poph/secrets/cipher.key | awk '{ print $1 }')"
[[ "$ACTUAL_KEY_HASH" == "$KEY_HASH" ]] || fail "the cipher key changed across the upgrade"
if printf '%s\n' "$LOGS" | grep -Fq -- "$NEW_TOKEN"; then
  fail "the first admin token value appeared in the server log"
fi
if printf '%s\n' "$LOGS" | grep -Fq -- "$CIPHER_KEY"; then
  fail "the cipher key value appeared in the server log"
fi
pass "first-admin-token and cipher.key kept (mode 600, values never logged)"

curl_auth() {
  local token="$1"
  shift
  printf 'header = "Authorization: Bearer %s"\n' "$token" | curl --noproxy '*' -fsS -K - "$@"
}

ORG_LIST="$(curl_auth "$NEW_TOKEN" "http://127.0.0.1:${NEW_PORT}/admin/v1/orgs")" \
  || fail "the admin org list failed with the new token"
printf '%s\n' "$ORG_LIST" > "$WORK/org-list.json"
python3 - "$WORK/org-list.json" "$ORG_ID" "$ORG_NAME" <<'PY'
import json, sys
body = json.load(open(sys.argv[1], encoding="utf-8"))
items = body.get("items", [])
wanted = sys.argv[2]
name = sys.argv[3]
match = [item for item in items if item.get("id") == wanted]
assert match, (wanted, [item.get("id") for item in items])
assert match[0].get("name") == name, (match[0].get("name"), name)
PY
pass "org from schema $OLD_TARGET is listed after the upgrade with the same name"

NEW_ORG_NAME="After Upgrade ${STAMP}"
CREATE_BODY="$(python3 - "$NEW_ORG_NAME" <<'PY'
import json, sys
print(json.dumps({"name": sys.argv[1]}))
PY
)"
CREATE_RESPONSE="$(curl_auth "$NEW_TOKEN" -H 'Content-Type: application/json' -d "$CREATE_BODY" \
  "http://127.0.0.1:${NEW_PORT}/admin/v1/orgs")" \
  || fail "creating an org after the upgrade failed"
printf '%s\n' "$CREATE_RESPONSE" > "$WORK/create-org.json"
NEW_ORG_ID="$(python3 - "$WORK/create-org.json" <<'PY'
import json, sys
body = json.load(open(sys.argv[1], encoding="utf-8"))
print(body["id"])
PY
)" || fail "could not read the org id created after the upgrade"
curl_auth "$NEW_TOKEN" "http://127.0.0.1:${NEW_PORT}/admin/v1/orgs" > "$WORK/org-list-after.json" \
  || fail "the admin org list after the upgrade failed"
python3 - "$WORK/org-list-after.json" "$ORG_ID" "$NEW_ORG_ID" <<'PY'
import json, sys
body = json.load(open(sys.argv[1], encoding="utf-8"))
ids = [item.get("id") for item in body.get("items", [])]
for wanted in sys.argv[2:]:
    assert wanted in ids, (wanted, ids)
PY
pass "the upgraded server also creates a new org and lists both"

printf 'image-upgrade-smoke: OK (old commit %s, schema %s -> %s, backup %s, org %s kept)\n' \
  "$OLD_SHORT" "$OLD_TARGET" "$NEW_TARGET" "$BACKUP_NAME" "$ORG_ID"
