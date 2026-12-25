#!/usr/bin/env bash
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 2

failures=0
fail() {
    echo "check-version: $*" >&2
    failures=$((failures + 1))
}

workspace_version() {
    sed -n '/^\[workspace\.package\]/,/^\[/{s/^version = "\([^"]*\)".*/\1/p;}' "$1" | head -n 1
}

json_version() {
    sed -n 's/.*"version"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$1" | head -n 1
}

lock_version() {
    awk -v want="$2" '
        /^\[\[package\]\]/ { name = "" }
        /^name = "/ { gsub(/"/, "", $3); name = $3 }
        /^version = "/ && name == want { gsub(/"/, "", $3); print $3; exit }
    ' "$1"
}

expect() {
    if [ -z "$2" ]; then
        fail "$1: could not read a version ($3)"
    elif [ "$2" != "$version" ]; then
        fail "$1 is $2, expected $version (Cargo.toml)"
    fi
}

expect_contains() {
    if ! grep -qF -- "$2" "$1"; then
        fail "$1 does not mention \"$2\" (expected version $version)"
    fi
}

version="$(workspace_version Cargo.toml)"
if [ -z "$version" ]; then
    echo "check-version: Cargo.toml [workspace.package] version not found" >&2
    exit 1
fi

expect "desktop/package.json version" "$(json_version desktop/package.json)" "desktop/package.json"
expect "desktop/web/package.json version" "$(json_version desktop/web/package.json)" "desktop/web/package.json"
expect "desktop/app/tauri.conf.json version (fixed field, not inherited from package.json)" "$(json_version desktop/app/tauri.conf.json)" "desktop/app/tauri.conf.json"
expect "desktop/Cargo.toml version" "$(workspace_version desktop/Cargo.toml)" "desktop/Cargo.toml"
expect "desktop/Cargo.lock poph-desktop-tauri-app" "$(lock_version desktop/Cargo.lock poph-desktop-tauri-app)" "desktop/Cargo.lock"
expect "desktop/Cargo.lock poph-desktop-tauri-core" "$(lock_version desktop/Cargo.lock poph-desktop-tauri-core)" "desktop/Cargo.lock"

env_example="$(sed -n 's/^# POPH_VERSION=\([^[:space:]]*\).*/\1/p' deploy/.env.example | head -n 1)"
expect "deploy/.env.example POPH_VERSION" "$env_example" "deploy/.env.example"
compose_default="$(sed -n 's/.*\${POPH_VERSION:-\([^}]*\)}.*/\1/p' deploy/compose.yaml | head -n 1)"
expect "deploy/compose.yaml POPH_VERSION default" "$compose_default" "deploy/compose.yaml"

changelog_top="$(sed -n 's/^## \[\([0-9][0-9.]*\)\].*/\1/p' CHANGELOG.md | head -n 1)"
expect "CHANGELOG.md top released version" "$changelog_top" "CHANGELOG.md"

members="$(sed -n '/^\[workspace\]/,/^\[/{s/^[[:space:]]*"\([^"]*\)",*/\1/p;}' Cargo.toml)"
for member in $members; do
    name="$(basename "$member")"
    expect "Cargo.lock $name" "$(lock_version Cargo.lock "$name")" "Cargo.lock"
done

for manifest in crates/*/Cargo.toml desktop/app/Cargo.toml desktop/core/Cargo.toml; do
    [ -f "$manifest" ] || continue
    own="$(sed -n '/^\[package\]/,/^\[/{s/^version = "\([^"]*\)".*/\1/p;}' "$manifest" | head -n 1)"
    if [ -n "$own" ]; then
        expect "$manifest version" "$own" "$manifest"
    fi
done

for doc in README.md docs/getting-started/server.md; do
    expect_contains "$doc" "--branch v$version"
    expect_contains "$doc" "pop-harness-server-$version-linux-x64.tar.gz"
done
expect_contains "README.md" "pop-harness-server-$version-linux-arm64.tar.gz"
expect_contains "README.md" "pop-harness:$version"
expect_contains "docs/getting-started/server.md" "pop-harness:$version"

if [ "$failures" -gt 0 ]; then
    echo "check-version: $failures mismatch(es) against version $version (Cargo.toml)" >&2
    exit 1
fi

echo "version: $version OK (Cargo.toml, Cargo.lock, desktop, Tauri, CHANGELOG, deploy/.env.example, docs)"
