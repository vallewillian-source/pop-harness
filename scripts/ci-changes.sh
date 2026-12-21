#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 2

mode="files"
base_arg="${1:-}"
if [ "${1:-}" = "--classify" ]; then
    mode="classify"
    base_arg="${2:-}"
fi

base="$(bash "$ROOT/scripts/ci-base.sh" "${base_arg}")"
files="$(git diff --name-only "${base}...HEAD")"

if [ "${mode}" = "files" ]; then
    if [ -n "${files}" ]; then
        printf '%s\n' "${files}"
    fi
    exit 0
fi

rust="false"
console="false"
desktop="false"
desktop_tauri="false"
mobile="false"
docs_only="true"
seen="false"

while IFS= read -r path; do
    if [ -z "${path}" ]; then
        continue
    fi
    seen="true"
    case "${path}" in
        console/*)
            console="true"
            docs_only="false"
            ;;
        desktop/*)
            desktop="true"
            docs_only="false"
            ;;
        desktop-tauri/*)
            desktop_tauri="true"
            docs_only="false"
            ;;
        mobile/*)
            mobile="true"
            docs_only="false"
            ;;
        crates/poph-server/src/api/*)
            rust="true"
            console="true"
            docs_only="false"
            ;;
        docs/*)
            :
            ;;
        crates/*|Cargo.toml|Cargo.lock|rust-toolchain*|.cargo/*|build.rs|*/build.rs|*.sql|tests/*|scripts/*|.github/workflows/*|deny.toml)
            rust="true"
            docs_only="false"
            ;;
        LICENSE|*.md)
            :
            ;;
        *)
            rust="true"
            docs_only="false"
            ;;
    esac
done <<< "${files}"

if [ "${seen}" = "false" ]; then
    rust="true"
    console="true"
    desktop="true"
    desktop_tauri="true"
    mobile="true"
    docs_only="false"
fi

printf 'rust=%s\nconsole=%s\ndesktop=%s\ndesktop_tauri=%s\ndocs_only=%s\nmobile=%s\n' "${rust}" "${console}" "${desktop}" "${desktop_tauri}" "${docs_only}" "${mobile}"
