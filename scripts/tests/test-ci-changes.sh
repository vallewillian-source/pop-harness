#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "${work}"' EXIT

mkdir -p "${work}/scripts" "${work}/desktop" "${work}/crates/demo"
cp "${root}/scripts/ci-changes.sh" "${root}/scripts/ci-base.sh" "${work}/scripts/"

git -C "${work}" init -q
git -C "${work}" config user.name "ci-changes test"
git -C "${work}" config user.email "ci-changes@example.invalid"
printf 'base\n' >"${work}/README.md"
git -C "${work}" add README.md scripts/ci-changes.sh scripts/ci-base.sh
git -C "${work}" commit -qm base
base="$(git -C "${work}" rev-parse HEAD)"

printf 'desktop\n' >"${work}/desktop/Cargo.toml"
git -C "${work}" add desktop/Cargo.toml
git -C "${work}" commit -qm desktop

classify() {
    (cd "${work}" && bash scripts/ci-changes.sh --classify "$1")
}

out="$(classify "${base}")"
for expected in 'desktop=true' 'rust=false' 'console=false' 'docs_only=false'; do
    if ! printf '%s\n' "${out}" | grep -qx "${expected}"; then
        echo "missing ${expected} in classifier output:" >&2
        printf '%s\n' "${out}" >&2
        exit 1
    fi
done

if printf '%s\n' "${out}" | grep -q 'desktop_tauri'; then
    echo "desktop_tauri must not appear in classifier output:" >&2
    printf '%s\n' "${out}" >&2
    exit 1
fi

printf 'crate\n' >"${work}/crates/demo/lib.rs"
git -C "${work}" add crates/demo/lib.rs
git -C "${work}" commit -qm crate

out="$(classify "${base}")"
for expected in 'desktop=true' 'rust=true'; do
    if ! printf '%s\n' "${out}" | grep -qx "${expected}"; then
        echo "missing ${expected} in mixed classifier output:" >&2
        printf '%s\n' "${out}" >&2
        exit 1
    fi
done

prev_head="$(git -C "${work}" rev-parse HEAD)"
printf 'wiring\n' >"${work}/scripts/ci-fast.sh"
git -C "${work}" add scripts/ci-fast.sh
git -C "${work}" commit -qm wiring

out="$(classify "${prev_head}")"
for expected in 'desktop=false' 'rust=true' 'docs_only=false'; do
    if ! printf '%s\n' "${out}" | grep -qx "${expected}"; then
        echo "missing ${expected} in wiring-only classifier output:" >&2
        printf '%s\n' "${out}" >&2
        exit 1
    fi
done

mkdir -p "${work}/mobile/app"
printf 'mobile\n' >"${work}/mobile/app/index.tsx"
git -C "${work}" add mobile/app/index.tsx
git -C "${work}" commit -qm mobile

out="$(classify "$(git -C "${work}" rev-parse HEAD~1)")"
for expected in 'mobile=true' 'rust=false' 'docs_only=false'; do
    if ! printf '%s\n' "${out}" | grep -qx "${expected}"; then
        echo "missing ${expected} in mobile classifier output:" >&2
        printf '%s\n' "${out}" >&2
        exit 1
    fi
done

head="$(git -C "${work}" rev-parse HEAD)"
out="$(classify "${head}")"
for expected in 'rust=true' 'console=true' 'desktop=true' 'mobile=true'; do
    if ! printf '%s\n' "${out}" | grep -qx "${expected}"; then
        echo "missing ${expected} in empty-diff classifier output:" >&2
        printf '%s\n' "${out}" >&2
        exit 1
    fi
done

awk '/^desktop_only=0$/{found=1} /^rust_needed=1$/{exit} found{print}' "${root}/scripts/ci-fast.sh" >"${work}/fast-block.sh"
if ! grep -q 'has_desktop' "${work}/fast-block.sh"; then
    echo "ci-fast guard block not found" >&2
    exit 1
fi

printf 'scripts/ci-fast.sh\n' >"${work}/wiring-only.txt"
guard_result="$(
    changed_count=1
    changes_file="${work}/wiring-only.txt"
    base="${base}"
    . "${work}/fast-block.sh"
    printf '%s' "${desktop_only}"
)"
if [ "${guard_result}" != "0" ]; then
    echo "wiring-only diff must not set desktop_only, got ${guard_result}" >&2
    exit 1
fi

printf 'desktop/Cargo.toml\nscripts/ci-fast.sh\n' >"${work}/desktop-wiring.txt"
guard_result="$(
    changed_count=2
    changes_file="${work}/desktop-wiring.txt"
    base="${base}"
    . "${work}/fast-block.sh"
    printf '%s' "${desktop_only}"
)"
if [ "${guard_result}" != "1" ]; then
    echo "desktop diff must set desktop_only, got ${guard_result}" >&2
    exit 1
fi

echo "OK: ci-changes classifier"
