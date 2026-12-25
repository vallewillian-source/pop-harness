#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export NO_PROXY="${NO_PROXY:+${NO_PROXY},}127.0.0.1,localhost"
export no_proxy="${no_proxy:+${no_proxy},}127.0.0.1,localhost"

USAGE='Usage: bash scripts/image-check.sh --image IMAGE [--version VERSION] [--revision REVISION] [--build-log FILE] [--secrets-file FILE] [--max-size-mib N] [--meta FILE]

Checks a POP Harness image before the Compose smoke test or a registry push:
  - configuration and OCI labels: user 10001:10001, entrypoint /opt/poph/bin/poph,
    command serve --managed, working directory /var/lib/poph, port 7480,
    required environment values, title, description, source, version, revision
    and license labels, and the /healthz healthcheck
  - contents: poph and poph-extractor binaries, LICENSE, THIRD_PARTY_NOTICES.md,
    the embedding model files with the checksums pinned in the source tree, the
    version printed by poph --version, and no secret file name anywhere in the
    exported image
  - secrets: no credential-like environment variable, no key or token pattern in
    environment, labels, history, build log or text files in the layers, and no
    value from --secrets-file anywhere in the image
  - size: reports the uncompressed image size and fails above --max-size-mib
    (default 1024 MiB)
  - metadata: reports the local image digest, layer digests and size; --meta
    writes the same values as JSON

Run it on the image built from deploy/Dockerfile before trusting it.'

IMAGE=""
VERSION=""
REVISION=""
BUILD_LOG=""
SECRETS_FILE=""
MAX_SIZE_MIB=1024
META=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --image)
      [[ $# -ge 2 && -n "$2" ]] || { printf 'image-check: --image needs a value\n' >&2; exit 2; }
      IMAGE="$2"
      shift 2
      ;;
    --version)
      [[ $# -ge 2 && -n "$2" ]] || { printf 'image-check: --version needs a value\n' >&2; exit 2; }
      VERSION="$2"
      shift 2
      ;;
    --revision)
      [[ $# -ge 2 && -n "$2" ]] || { printf 'image-check: --revision needs a value\n' >&2; exit 2; }
      REVISION="$2"
      shift 2
      ;;
    --build-log)
      [[ $# -ge 2 && -n "$2" ]] || { printf 'image-check: --build-log needs a value\n' >&2; exit 2; }
      BUILD_LOG="$2"
      shift 2
      ;;
    --secrets-file)
      [[ $# -ge 2 && -n "$2" ]] || { printf 'image-check: --secrets-file needs a value\n' >&2; exit 2; }
      SECRETS_FILE="$2"
      shift 2
      ;;
    --max-size-mib)
      [[ $# -ge 2 && -n "$2" ]] || { printf 'image-check: --max-size-mib needs a value\n' >&2; exit 2; }
      MAX_SIZE_MIB="$2"
      shift 2
      ;;
    --meta)
      [[ $# -ge 2 && -n "$2" ]] || { printf 'image-check: --meta needs a value\n' >&2; exit 2; }
      META="$2"
      shift 2
      ;;
    -h|--help)
      printf '%s\n' "$USAGE"
      exit 0
      ;;
    *)
      printf 'image-check: unknown argument: %s\n' "$1" >&2
      printf '%s\n' "$USAGE" >&2
      exit 2
      ;;
  esac
done

if [[ -z "$IMAGE" ]]; then
  printf 'image-check: --image is required\n' >&2
  printf '%s\n' "$USAGE" >&2
  exit 2
fi
if ! [[ "$MAX_SIZE_MIB" =~ ^[0-9]+$ ]] || [[ "$MAX_SIZE_MIB" -le 0 ]]; then
  printf 'image-check: --max-size-mib must be a positive integer\n' >&2
  exit 2
fi
if [[ -n "$BUILD_LOG" && ! -f "$BUILD_LOG" ]]; then
  printf 'image-check: build log not found: %s\n' "$BUILD_LOG" >&2
  exit 2
fi
if [[ -n "$SECRETS_FILE" && ! -f "$SECRETS_FILE" ]]; then
  printf 'image-check: secrets file not found: %s\n' "$SECRETS_FILE" >&2
  exit 2
fi

for tool in docker python3 tar sha256sum stat mktemp sed awk; do
  command -v "$tool" >/dev/null || { printf 'image-check: missing tool: %s\n' "$tool" >&2; exit 127; }
done

if [[ -z "$VERSION" ]]; then
  VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -n 1)"
  [[ -n "$VERSION" ]] || { printf 'image-check: could not read the workspace version from Cargo.toml\n' >&2; exit 1; }
fi

umask 077
WORK="$(mktemp -d "${TMPDIR:-/tmp}/poph-image-check.XXXXXX")"
STAMP="$(date +%s)"
CONTAINER=""

cleanup() {
  local rc="$1"
  set +e
  if [[ -n "$CONTAINER" ]]; then
    docker rm -f "$CONTAINER" >/dev/null 2>&1
  fi
  rm -rf "$WORK"
  exit "$rc"
}
trap 'cleanup $?' EXIT

fail() {
  printf 'image-check: FAIL: %s\n' "$*" >&2
  exit 1
}

pass() {
  printf 'PASS %s\n' "$*"
}

if ! docker image inspect "$IMAGE" >/dev/null 2>&1; then
  printf 'image-check: pulling %s\n' "$IMAGE"
  docker pull "$IMAGE" >/dev/null || fail "could not pull image $IMAGE"
fi

docker image inspect "$IMAGE" > "$WORK/inspect.json"
docker history --no-trunc --format '{{.CreatedBy}}' "$IMAGE" > "$WORK/history.txt"

CONTAINER="poph-launch-check-${STAMP}-$$"
docker create --name "$CONTAINER" "$IMAGE" >/dev/null || fail "could not create a container from $IMAGE"
docker export "$CONTAINER" > "$WORK/rootfs.tar" || fail "could not export image layers"
mkdir -p "$WORK/rootfs"
tar -xf "$WORK/rootfs.tar" -C "$WORK/rootfs" || fail "could not extract image layers"
rm -f "$WORK/rootfs.tar"

ACTUAL_VERSION="$(docker run --rm --network none --entrypoint /opt/poph/bin/poph "$IMAGE" --version 2>&1 | tr -d '\r')" \
  || fail "poph --version failed inside the image"

python3 - "$WORK/inspect.json" "$WORK/rootfs" "$WORK/history.txt" "$ROOT" \
  "$IMAGE" "$VERSION" "$REVISION" "$BUILD_LOG" "$SECRETS_FILE" "$MAX_SIZE_MIB" "$META" \
  "$ACTUAL_VERSION" <<'PY'
import hashlib
import json
import os
import re
import sys
from pathlib import Path

(
    inspect_path,
    rootfs_arg,
    history_path,
    repo_root,
    image_ref,
    version,
    revision,
    build_log,
    secrets_file,
    max_size_mib,
    meta_path,
    actual_version,
) = sys.argv[1:13]

rootfs = Path(rootfs_arg)
data = json.load(open(inspect_path))[0]
cfg = data["Config"]
labels = cfg.get("Labels") or {}
env_items = cfg.get("Env") or []
env = dict(item.split("=", 1) for item in env_items if "=" in item)
errors = []
passes = []

if cfg.get("User") != "10001:10001":
    errors.append(f"User={cfg.get('User')!r}, expected '10001:10001'")
if cfg.get("Entrypoint") != ["/opt/poph/bin/poph"]:
    errors.append(f"Entrypoint={cfg.get('Entrypoint')!r}")
if cfg.get("Cmd") != ["serve", "--managed"]:
    errors.append(f"Cmd={cfg.get('Cmd')!r}")
if cfg.get("WorkingDir") != "/var/lib/poph":
    errors.append(f"WorkingDir={cfg.get('WorkingDir')!r}")
if "7480/tcp" not in (cfg.get("ExposedPorts") or {}):
    errors.append("7480/tcp not exposed")
for key, value in {
    "POPH_SERVER_ADDRESS": "0.0.0.0",
    "POPH_SERVER_PORT": "7480",
    "POPH_DATA_DIRECTORY": "/var/lib/poph",
    "POPH_DATA_MODELS": "/opt/poph/models",
}.items():
    if env.get(key) != value:
        errors.append(f"{key}={env.get(key)!r}, expected {value!r}")
for key, expected in {
    "org.opencontainers.image.title": "POP Harness",
    "org.opencontainers.image.source": "https://github.com/vallewillian-source/pop-harness",
    "org.opencontainers.image.version": version,
    "org.opencontainers.image.licenses": "AGPL-3.0-or-later",
}.items():
    if labels.get(key) != expected:
        errors.append(f"label {key}={labels.get(key)!r}, expected {expected!r}")
if not labels.get("org.opencontainers.image.description"):
    errors.append("missing org.opencontainers.image.description label")
revision_label = labels.get("org.opencontainers.image.revision") or ""
if revision and revision_label != revision:
    errors.append(f"label org.opencontainers.image.revision={revision_label!r}, expected {revision!r}")
if not revision and not revision_label:
    errors.append("missing org.opencontainers.image.revision label")
health = cfg.get("Healthcheck") or {}
health_test = health.get("Test") or []
if not any("127.0.0.1:7480/healthz" in str(part) for part in health_test):
    errors.append(f"Healthcheck={health_test!r}")
if actual_version.strip() != "" and version not in actual_version:
    errors.append(f"poph --version={actual_version!r} does not report {version!r}")
if errors:
    print("image-check: FAIL: " + "; ".join(errors), file=sys.stderr)
    sys.exit(1)
passes.append("configuration (user 10001:10001, entrypoint, command, workdir, port, env, labels, healthcheck)")
passes.append(f"poph --version reports {version}")

forbidden_names = {".env", "cipher.key", "first-admin-token", "managed.json", "poph.toml", "cluster.toml"}
found_names = []
for directory, dirs, files in os.walk(rootfs):
    for name in files:
        if name in forbidden_names or name.startswith(".env."):
            found_names.append(os.path.relpath(os.path.join(directory, name), rootfs))
if found_names:
    print("image-check: FAIL: secret file names in image: " + ", ".join(sorted(found_names)), file=sys.stderr)
    sys.exit(1)
passes.append("no secret file name in the image layers")

required_files = [
    "opt/poph/bin/poph",
    "opt/poph/bin/poph-extractor",
    "opt/poph/LICENSE",
    "opt/poph/THIRD_PARTY_NOTICES.md",
    "opt/poph/models/model_int8.onnx",
    "opt/poph/models/tokenizer.json",
]
missing = []
for relative in required_files:
    path = rootfs / relative
    if not path.is_file() or path.stat().st_size == 0:
        missing.append(relative)
for relative in ("opt/poph/bin/poph", "opt/poph/bin/poph-extractor"):
    path = rootfs / relative
    if path.is_file() and not os.access(path, os.X_OK):
        errors.append(f"{relative} is not executable")
    if path.is_file() and ((path.stat().st_mode & 0o111) == 0):
        errors.append(f"{relative} has no execute bit")
if missing:
    errors.append("missing or empty files: " + ", ".join(missing))

installation_source = (Path(repo_root) / "crates/poph-rag/src/installation.rs").read_text(encoding="utf-8")
expected_sums = {}
for name in ("MODEL_SHA256", "TOKENIZER_SHA256"):
    match = re.search(r"pub const " + name + r"\s*:\s*&str\s*=\s*\"([0-9a-f]+)\"", installation_source)
    if not match:
        errors.append(f"could not read {name} from crates/poph-rag/src/installation.rs")
    else:
        expected_sums[name] = match.group(1)
for relative, name in (
    ("opt/poph/models/model_int8.onnx", "MODEL_SHA256"),
    ("opt/poph/models/tokenizer.json", "TOKENIZER_SHA256"),
):
    path = rootfs / relative
    if path.is_file() and name in expected_sums:
        digest = hashlib.sha256()
        with open(path, "rb") as handle:
            for block in iter(lambda: handle.read(1024 * 1024), b""):
                digest.update(block)
        if digest.hexdigest() != expected_sums[name]:
            errors.append(f"{relative} sha256 {digest.hexdigest()} != {name} {expected_sums[name]}")
if errors:
    print("image-check: FAIL: " + "; ".join(errors), file=sys.stderr)
    sys.exit(1)
passes.append("binaries, license, notices and embedding model checksums")

sensitive_env = re.compile(r"(?i)(API_?KEY|SECRET|TOKEN|PASSWORD|PASSWD|PASSPHRASE|CREDENTIAL|PRIVATE_KEY|ACCESS_KEY|AUTH_KEY)")
for key, value in env.items():
    if sensitive_env.search(key) and value.strip():
        errors.append(f"credential-like environment variable {key}")
for key, value in labels.items():
    if sensitive_env.search(key) and value.strip():
        errors.append(f"credential-like label {key}")

patterns = [
    ("private key", re.compile(r"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----")),
    ("OpenAI key", re.compile(r"(?<![A-Za-z0-9])sk-(?:ant-|proj-|svcacct-)?[A-Za-z0-9_-]{20,}")),
    ("GitHub token", re.compile(r"gh[pousr]_[A-Za-z0-9]{30,}")),
    ("GitHub fine-grained token", re.compile(r"github_pat_[A-Za-z0-9_]{30,}")),
    ("AWS access key", re.compile(r"AKIA[0-9A-Z]{16}")),
    ("Slack token", re.compile(r"xox[baprs]-[A-Za-z0-9-]{10,}")),
    ("POP Harness global token", re.compile(r"pophg_[0-9a-f]{64}")),
    ("POP Harness org token", re.compile(r"poph_[0-9a-f-]{36}_[0-9a-f]{64}")),
    ("assigned secret", re.compile(r"(?i)(?:EVOLUTION_API_KEY|LLM_API_KEY|POPH_CIPHER_KEY|TYPESAFE_API_KEY|POSTGRES_PASSWORD|GPG_SIGNING_PRIVATE_KEY|GPG_SIGNING_PASSPHRASE)\s*[=:]\s*['\"]?[A-Za-z0-9+/=_-]{12,}")),
    ("URL credentials", re.compile(r"https?://[^/\s:@]+:[^/\s@]+@")),
]

exact_secrets = []
if secrets_file:
    exact_secrets = [
        line.rstrip("\n").encode()
        for line in open(secrets_file, encoding="utf-8")
        if line.strip()
    ]
    if not exact_secrets:
        print("image-check: FAIL: secrets file has no values to scan", file=sys.stderr)
        sys.exit(1)

haystacks = []
for key, value in env.items():
    haystacks.append((f"environment {key}", value))
for key, value in labels.items():
    haystacks.append((f"label {key}", value))
for line in open(history_path, encoding="utf-8", errors="replace"):
    haystacks.append(("image history", line))
if build_log:
    for line in open(build_log, encoding="utf-8", errors="replace"):
        haystacks.append(("build log", line))
for where, text in haystacks:
    for label, pattern in patterns:
        match = pattern.search(text)
        if match:
            errors.append(f"{label} pattern in {where}: {match.group(0)[:24]}...")
    for index, secret in enumerate(exact_secrets):
        if secret.decode("utf-8", "replace") in text:
            errors.append(f"secret value #{index + 1} found in {where}")

max_len = max((len(item) for item in exact_secrets), default=1)
for directory, dirs, files in os.walk(rootfs):
    for name in files:
        path = Path(directory) / name
        if path.is_symlink() or not path.is_file():
            continue
        relative = os.path.relpath(path, rootfs)
        with open(path, "rb") as handle:
            head = handle.read(8192)
            if b"\x00" not in head:
                text = head.decode("utf-8", "replace")
                if len(head) == 8192:
                    text += handle.read().decode("utf-8", "replace")
                for label, pattern in patterns:
                    match = pattern.search(text)
                    if match:
                        errors.append(f"{label} pattern in image file {relative}: {match.group(0)[:24]}...")
        if exact_secrets:
            with open(path, "rb") as handle:
                tail = b""
                while True:
                    block = handle.read(1024 * 1024)
                    if not block:
                        break
                    window = tail + block
                    for index, secret in enumerate(exact_secrets):
                        if secret in window:
                            errors.append(f"secret value #{index + 1} found in image file {relative}")
                    tail = window[-max_len:]

if errors:
    print("image-check: FAIL: " + "; ".join(errors), file=sys.stderr)
    sys.exit(1)
passes.append("no credential-like environment variable or secret pattern in config, history, build log or text layers")
if exact_secrets:
    passes.append(f"no value from the secrets file in config, history, build log or any layer ({len(exact_secrets)} values)")

size_bytes = int(data.get("Size") or 0)
if size_bytes <= 0:
    print("image-check: FAIL: image size is unknown", file=sys.stderr)
    sys.exit(1)
size_mib = size_bytes / 1048576
max_bytes = int(max_size_mib) * 1048576
if size_bytes > max_bytes:
    print(
        f"image-check: FAIL: image size {size_bytes} bytes ({size_mib:.2f} MiB) is above the "
        f"{max_size_mib} MiB ceiling",
        file=sys.stderr,
    )
    sys.exit(1)
passes.append(f"size {size_bytes} bytes ({size_mib:.2f} MiB) is within the {max_size_mib} MiB ceiling")

image_id = data.get("Id") or ""
layers = list((data.get("RootFS") or {}).get("Layers") or [])
if not image_id.startswith("sha256:") or not layers:
    print("image-check: FAIL: image digest or layer digests are missing", file=sys.stderr)
    sys.exit(1)
layers_sha256 = hashlib.sha256("\n".join(layers).encode()).hexdigest()
passes.append(f"image id {image_id}, {len(layers)} layers, layers sha256 {layers_sha256}")

for line in passes:
    print(f"PASS {line}")

meta = {
    "image": image_ref,
    "version": version,
    "revision": revision_label,
    "image_id": image_id,
    "size_bytes": size_bytes,
    "size_mib": round(size_mib, 2),
    "max_size_mib": int(max_size_mib),
    "layer_count": len(layers),
    "layers": layers,
    "layers_sha256": layers_sha256,
    "labels": labels,
}
if meta_path:
    Path(meta_path).parent.mkdir(parents=True, exist_ok=True)
    Path(meta_path).write_text(json.dumps(meta, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(f"image-check: metadata written to {meta_path}")
PY

printf 'image-check: OK (image %s, version %s, revision %s, ceiling %s MiB)\n' \
  "$IMAGE" "$VERSION" "${REVISION:-from label}" "$MAX_SIZE_MIB"
