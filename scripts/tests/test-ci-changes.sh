#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT

mkdir -p "${work}/scripts" "${work}/desktop-tauri" "${work}/crates/demo"
cp "${root}/scripts/ci-changes.sh" "${root}/scripts/ci-base.sh" "${work}/scripts/"

git -C "${work}" init -q
git -C "${work}" config user.name "ci-changes test"
git -C "${work}" config user.email "ci-changes@example.invalid"
printf 'base\n' >"${work}/README.md"
git -C "${work}" add README.md scripts/ci-changes.sh scripts/ci-base.sh
git -C "${work}" commit -qm base
base="$(git -C "${work}" rev-parse HEAD)"

printf 'tauri\n' >"${work}/desktop-tauri/Cargo.toml"
git -C "${work}" add desktop-tauri/Cargo.toml
git -C "${work}" commit -qm tauri

classify() {
    (cd "${work}" && bash scripts/ci-changes.sh --classify "$1")
}

out="$(classify "${base}")"
for expected in 'desktop_tauri=true' 'rust=false' 'console=false' 'desktop=false' 'docs_only=false'; do
    if ! printf '%s\n' "${out}" | grep -qx "${expected}"; then
        echo "missing ${expected} in classifier output:" >&2
        printf '%s\n' "${out}" >&2
        exit 1
    fi
done

printf 'crate\n' >"${work}/crates/demo/lib.rs"
git -C "${work}" add crates/demo/lib.rs
git -C "${work}" commit -qm crate

out="$(classify "${base}")"
for expected in 'desktop_tauri=true' 'rust=true'; do
    if ! printf '%s\n' "${out}" | grep -qx "${expected}"; then
        echo "missing ${expected} in mixed classifier output:" >&2
        printf '%s\n' "${out}" >&2
        exit 1
    fi
done

head="$(git -C "${work}" rev-parse HEAD)"
out="$(classify "${head}")"
for expected in 'desktop_tauri=true' 'rust=true' 'console=true' 'desktop=true'; do
    if ! printf '%s\n' "${out}" | grep -qx "${expected}"; then
        echo "missing ${expected} in empty-diff classifier output:" >&2
        printf '%s\n' "${out}" >&2
        exit 1
    fi
done

echo "OK: ci-changes classifier"
