#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT

mkdir -p "${work}/scripts" "${work}/desktop/web" "${work}/desktop/app" \
    "${work}/deploy" "${work}/docs/getting-started" \
    "${work}/crates/poph" "${work}/crates/poph-store"
cp "${root}/scripts/check-version.sh" "${work}/scripts/"

cat >"${work}/Cargo.toml" <<'EOF'
[workspace]
resolver = "3"
members = [
    "crates/poph",
    "crates/poph-store",
]
exclude = ["desktop"]

[workspace.package]
version = "0.5.0"
edition = "2024"
EOF

cat >"${work}/Cargo.lock" <<'EOF'
version = 4

[[package]]
name = "poph"
version = "0.5.0"

[[package]]
name = "poph-store"
version = "0.5.0"

[[package]]
name = "serde"
version = "1.0.0"
EOF

printf '{\n    "version": "0.5.0"\n}\n' >"${work}/desktop/package.json"
printf '{\n    "version": "0.5.0"\n}\n' >"${work}/desktop/web/package.json"
printf '{\n    "version": "0.5.0"\n}\n' >"${work}/desktop/app/tauri.conf.json"

cat >"${work}/desktop/Cargo.toml" <<'EOF'
[workspace]
resolver = "3"
members = ["core", "app"]

[workspace.package]
version = "0.5.0"
EOF

cat >"${work}/desktop/Cargo.lock" <<'EOF'
version = 4

[[package]]
name = "poph-desktop-tauri-app"
version = "0.5.0"

[[package]]
name = "poph-desktop-tauri-core"
version = "0.5.0"
EOF

printf '[package]\nname = "poph"\nversion.workspace = true\n' >"${work}/crates/poph/Cargo.toml"
printf '[package]\nname = "poph-store"\nversion.workspace = true\n' >"${work}/crates/poph-store/Cargo.toml"

printf '# POPH_VERSION=0.5.0\n' >"${work}/deploy/.env.example"
printf '        VERSION: ${POPH_VERSION:-0.5.0}\n' >"${work}/deploy/compose.yaml"

printf '## [Unreleased]\n\n## [0.5.0] - 2026-12-25\n' >"${work}/CHANGELOG.md"

cat >"${work}/README.md" <<'EOF'
git clone --depth 1 --branch v0.5.0 https://github.com/vallewillian-source/pop-harness.git
ghcr.io/vallewillian-source/pop-harness:0.5.0
Download pop-harness-server-0.5.0-linux-x64.tar.gz or pop-harness-server-0.5.0-linux-arm64.tar.gz
EOF
cp "${work}/README.md" "${work}/docs/getting-started/server.md"

run_check() {
    (cd "${work}" && bash scripts/check-version.sh)
}

expect_failure() {
    local needle="$1"
    local output
    if output="$(run_check 2>&1)"; then
        echo "check-version passed but must fail (${needle})" >&2
        printf '%s\n' "${output}" >&2
        exit 1
    fi
    if ! printf '%s' "${output}" | grep -qF -- "${needle}"; then
        echo "failure output does not mention ${needle}:" >&2
        printf '%s\n' "${output}" >&2
        exit 1
    fi
}

out="$(run_check)"
printf '%s\n' "${out}" | grep -qF "version: 0.5.0 OK" || {
    echo "success line missing in: ${out}" >&2
    exit 1
}

printf '{\n    "version": "0.4.0"\n}\n' >"${work}/desktop/package.json"
expect_failure "desktop/package.json"
printf '{\n    "version": "0.5.0"\n}\n' >"${work}/desktop/package.json"

python3 - "${work}/Cargo.lock" <<'PY'
import pathlib, sys
path = pathlib.Path(sys.argv[1])
text = path.read_text()
path.write_text(text.replace('name = "poph-store"\nversion = "0.5.0"', 'name = "poph-store"\nversion = "0.1.0"'))
PY
expect_failure "Cargo.lock poph-store"
python3 - "${work}/Cargo.lock" <<'PY'
import pathlib, sys
path = pathlib.Path(sys.argv[1])
text = path.read_text()
path.write_text(text.replace('name = "poph-store"\nversion = "0.1.0"', 'name = "poph-store"\nversion = "0.5.0"'))
PY

run_check >/dev/null

(cd "${root}" && bash scripts/check-version.sh) >/dev/null

echo "check-version test: OK"
