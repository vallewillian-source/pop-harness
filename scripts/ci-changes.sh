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
api="false"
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
        crates/poph-server/src/api/*)
            rust="true"
            api="true"
            console="true"
            docs_only="false"
            ;;
        docs/*)
            :
            ;;
        *openapi*)
            rust="true"
            api="true"
            docs_only="false"
            ;;
        crates/poph-server/src/auth.rs|crates/poph-server/src/auth_external.rs|crates/poph-server/src/state.rs|crates/poph-server/src/lib.rs|crates/poph-server/src/error.rs|crates/poph-server/src/console.rs|crates/poph-server/src/forwarding.rs|crates/poph-server/src/cluster.rs|crates/poph-server/Cargo.toml|crates/poph-server/build.rs|crates/poph-server/tests/org_isolation.rs|crates/poph-server/tests/contracts_baseline.rs|crates/poph-store/src/repos/orgs.rs|crates/poph-store/src/repos/tokens.rs|crates/poph-store/src/repos/org_events.rs|tests/contracts/*|scripts/contracts.sh|scripts/contracts.py|Cargo.toml|Cargo.lock)
            rust="true"
            api="true"
            docs_only="false"
            ;;
        crates/*|rust-toolchain*|.cargo/*|build.rs|*/build.rs|*.sql|tests/*|scripts/*|.github/workflows/*|deny.toml)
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
    api="true"
    docs_only="false"
fi

printf 'rust=%s\nconsole=%s\napi=%s\ndocs_only=%s\n' "${rust}" "${console}" "${api}" "${docs_only}"
