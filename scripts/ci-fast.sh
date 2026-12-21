#!/usr/bin/env bash
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 2
export PATH="$HOME/.cargo/bin:$PATH"
export NO_PROXY="${NO_PROXY:+${NO_PROXY},}127.0.0.1,localhost"
export no_proxy="${no_proxy:+${no_proxy},}127.0.0.1,localhost"

usage() {
    echo "usage: scripts/ci-fast.sh [--scope changed|full] [--full] [base]" >&2
}

scope="changed"
base_arg=""
while [ "$#" -gt 0 ]; do
    case "$1" in
        --full)
            scope="full"
            ;;
        --scope)
            if [ "$#" -lt 2 ]; then
                usage
                exit 2
            fi
            scope="$2"
            shift
            ;;
        --scope=*)
            scope="${1#--scope=}"
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        --*)
            echo "ci-fast: unknown option ${1}" >&2
            usage
            exit 2
            ;;
        *)
            if [ -n "${base_arg}" ]; then
                echo "ci-fast: unexpected argument ${1}" >&2
                usage
                exit 2
            fi
            base_arg="$1"
            ;;
    esac
    shift
done

case "${scope}" in
    changed|full)
        ;;
    *)
        echo "ci-fast: unknown scope ${scope}" >&2
        usage
        exit 2
        ;;
esac

failures=0
failed=()
started=$SECONDS
workdir="$(mktemp -d)"
trap 'rm -rf "${workdir}"' EXIT
changes_file="${workdir}/changed-files.txt"

run() {
    local name="$1"
    shift
    echo
    echo "==> ${name}: $*"
    if "$@"; then
        echo "<== OK: ${name}"
    else
        local rc=$?
        echo "<== FAILED: ${name} (exit code ${rc})"
        failures=$((failures + 1))
        failed+=("${name}")
    fi
}

bg_pids=()
bg_names=()
bg_logs=()

spawn() {
    local name="$1"
    shift
    local log="${workdir}/${name//[^a-zA-Z0-9]/_}.log"
    echo "==> ${name} (parallel): $*"
    "$@" >"${log}" 2>&1 &
    bg_pids+=("$!")
    bg_names+=("${name}")
    bg_logs+=("${log}")
}

collect() {
    local i
    for i in "${!bg_pids[@]}"; do
        local rc=0
        wait "${bg_pids[$i]}" || rc=$?
        echo
        echo "==> ${bg_names[$i]} (output):"
        cat "${bg_logs[$i]}"
        if [ "${rc}" -eq 0 ]; then
            echo "<== OK: ${bg_names[$i]}"
        else
            echo "<== FAILED: ${bg_names[$i]} (exit code ${rc})"
            failures=$((failures + 1))
            failed+=("${bg_names[$i]}")
        fi
    done
    bg_pids=()
    bg_names=()
    bg_logs=()
}

if ! base="$(bash scripts/ci-base.sh "${base_arg}" 2>&1)"; then
    echo "CI-FAST: FAILED (${base})"
    exit 2
fi

bash scripts/ci-changes.sh "${base}" >"${changes_file}"

console_steps=0
if grep -qE '^(console/|crates/poph-server/src/api/)' "${changes_file}"; then
    console_steps=1
fi

desktop_steps=0
if grep -qE '^desktop/' "${changes_file}"; then
    desktop_steps=1
fi
if [ "${scope}" = "full" ]; then
    desktop_steps=1
fi

desktop_tauri_steps=0
if grep -qE '^desktop-tauri/' "${changes_file}"; then
    desktop_tauri_steps=1
fi
if [ "${scope}" = "full" ]; then
    desktop_tauri_steps=1
fi

mobile_steps=0
if grep -qE '^mobile/' "${changes_file}"; then
    mobile_steps=1
fi
if [ "${scope}" = "full" ]; then
    mobile_steps=1
fi

changed_count="$(grep -c . "${changes_file}" || true)"
docs_only=0
console_only=0
desktop_only=0
if [ "${changed_count}" -gt 0 ]; then
    if ! grep -qvE '\.md$' "${changes_file}"; then
        docs_only=1
    fi
    if ! grep -qvE '^console/' "${changes_file}"; then
        console_only=1
    fi
    if ! grep -qvE '^desktop/' "${changes_file}"; then
        desktop_only=1
    fi
fi
desktop_tauri_only=0
if [ "${changed_count}" -gt 0 ]; then
    desktop_tauri_only=1
    has_desktop_tauri=0
    while IFS= read -r path; do
        case "${path}" in
            desktop-tauri/*) has_desktop_tauri=1 ;;
            Cargo.toml|.gitignore|scripts/ci-changes.sh|scripts/ci-fast.sh|scripts/ci-base.sh|scripts/affected-crates.sh|.github/workflows/ci.yml|scripts/tests/test-ci-changes.sh) ;;
            *) desktop_tauri_only=0 ;;
        esac
    done < "${changes_file}"
    if [ "${has_desktop_tauri}" -eq 0 ]; then
        desktop_tauri_only=0
    fi
    if [ "${desktop_tauri_only}" -eq 1 ] && grep -qx 'Cargo.toml' "${changes_file}"; then
        cargo_hunk="$(git diff --no-color "${base}...HEAD" -- Cargo.toml | grep -E '^[+-]' | grep -vE '^(\+\+\+|---)' || true)"
        if [ -n "${cargo_hunk}" ] && printf '%s\n' "${cargo_hunk}" | grep -qvE 'exclude|desktop-tauri'; then
            desktop_tauri_only=0
        fi
    fi
fi
mobile_only=0
if [ "${changed_count}" -gt 0 ]; then
    mobile_only=1
    has_mobile=0
    while IFS= read -r path; do
        case "${path}" in
            mobile/*) has_mobile=1 ;;
            AGENTS.md|.gitignore|*.md|scripts/ci-fast.sh|scripts/ci-changes.sh|scripts/ci-base.sh|scripts/affected-crates.sh|scripts/check-english.py|.github/workflows/ci.yml|scripts/tests/test-ci-changes.sh) ;;
            *) mobile_only=0 ;;
        esac
    done < "${changes_file}"
    if [ "${has_mobile}" -eq 0 ]; then
        mobile_only=0
    fi
fi

rust_needed=1
crates_label="all"
affected=()
affected_lib=()
if [ "${scope}" = "changed" ]; then
    if [ "${docs_only}" -eq 1 ] || [ "${console_only}" -eq 1 ] || [ "${desktop_only}" -eq 1 ] || [ "${desktop_tauri_only}" -eq 1 ] || [ "${mobile_only}" -eq 1 ]; then
        rust_needed=0
        crates_label="0"
    else
        affected_out=""
        if ! affected_out="$(bash scripts/affected-crates.sh "${changes_file}" 2>/dev/null)"; then
            affected_out="FULL"
        fi
        if [ "${affected_out}" = "FULL" ]; then
            crates_label="all"
        elif [ -z "${affected_out}" ]; then
            rust_needed=0
            crates_label="0"
        else
            mapfile -t affected <<<"${affected_out}"
            crates_label="${#affected[@]}"
            affected_lib_out=""
            if ! affected_lib_out="$(bash scripts/affected-crates.sh "${changes_file}" --lib-only 2>/dev/null)"; then
                affected_lib_out="FULL"
            fi
            if [ "${affected_lib_out}" = "FULL" ]; then
                affected_lib=("${affected[@]}")
            elif [ -n "${affected_lib_out}" ]; then
                mapfile -t affected_lib <<<"${affected_lib_out}"
            fi
        fi
    fi
fi

if [ "${scope}" = "full" ]; then
    echo "==> scope: changes against ${base} (mode=full)"
elif [ "${crates_label}" = "all" ]; then
    echo "==> scope: changes against ${base} (mode=changed, crates=all)"
else
    echo "==> scope: changes against ${base} (mode=changed, crates=${crates_label})"
fi

pkg_args=()
doc_pkg_args=()
doc_tests=0
if [ "${rust_needed}" -eq 1 ]; then
    if ! command -v cargo-nextest >/dev/null; then
        echo "CI-FAST: FAILED (cargo-nextest is missing: cargo install cargo-nextest --locked)"
        exit 2
    fi
    if [ "${scope}" = "full" ] || [ "${crates_label}" = "all" ]; then
        pkg_args=(--workspace)
        doc_pkg_args=(--workspace)
        doc_tests=1
    else
        for crate in "${affected[@]}"; do
            pkg_args+=(-p "${crate}")
        done
        for crate in "${affected_lib[@]}"; do
            doc_pkg_args+=(-p "${crate}")
        done
        if [ "${#affected_lib[@]}" -gt 0 ]; then
            doc_tests=1
        fi
    fi
fi

thread_args=()
if [ -n "${CI_FAST_TEST_THREADS:-}" ]; then
    thread_args=(--test-threads "${CI_FAST_TEST_THREADS}")
fi

spawn "formatting" cargo fmt --all -- --check
spawn "docs links" python3 scripts/check-docs.py --structure
spawn "docs checker test" python3 scripts/tests/test-check-docs.py
spawn "public names" bash scripts/check-private-names.sh "${base}"
spawn "comments (gate: allowlist and pending per module)" bash scripts/check-comments.sh
spawn "glossary (domain terms defined in docs/reference/glossary.md)" python3 scripts/glossary-terms.py --validate
spawn "names (gate: allowlist of published names and pending per module)" bash scripts/check-names.sh
spawn "english (gate: Portuguese outside the Console catalogue)" bash scripts/check-english.sh
spawn "ci changes classifier test" bash scripts/tests/test-ci-changes.sh

if [ "${rust_needed}" -eq 1 ]; then
    run "clippy" cargo clippy "${pkg_args[@]}" --all-targets --locked -- -D warnings
fi
collect

if [ "${rust_needed}" -eq 1 ]; then
    spawn "tests" cargo nextest run "${pkg_args[@]}" --locked "${thread_args[@]}"
fi
if [ "${doc_tests}" -eq 1 ]; then
    spawn "doc tests" cargo test "${doc_pkg_args[@]}" --locked --doc
fi

if [ "${console_steps}" -eq 1 ]; then
    run "console (type check)" bash console/scripts/typecheck.sh
    run "console (component tests)" bash console/scripts/test.sh
    run "console (OpenAPI client)" bash console/scripts/verify-api.sh
elif [ "${rust_needed}" -eq 1 ]; then
    echo
    echo "==> console: skipped, no console/ or API route change against ${base}"
fi

if [ "${desktop_steps}" -eq 1 ]; then
    run "desktop (type check)" bash desktop/scripts/typecheck.sh
    run "desktop (unit tests)" bash desktop/scripts/test.sh
elif [ "${rust_needed}" -eq 1 ]; then
    echo
    echo "==> desktop: skipped, no desktop/ change against ${base}"
fi

if [ "${desktop_tauri_steps}" -eq 1 ]; then
    run "desktop-tauri (type check)" bash desktop-tauri/scripts/typecheck.sh
    run "desktop-tauri (unit tests)" bash desktop-tauri/scripts/test.sh
elif [ "${rust_needed}" -eq 1 ]; then
    echo
    echo "==> desktop-tauri: skipped, no desktop-tauri/ change against ${base}"
fi

if [ "${mobile_steps}" -eq 1 ]; then
    run "mobile (type check)" bash mobile/scripts/typecheck.sh
    run "mobile (unit tests)" bash mobile/scripts/test.sh
    run "mobile (shared-import guard)" node mobile/scripts/check-shared-imports.mjs
    run "mobile (web export)" pnpm --dir mobile exec expo export --platform web --output-dir "${workdir}/mobile-web-export"
    run "mobile (android export)" pnpm --dir mobile exec expo export --platform android --output-dir "${workdir}/mobile-android-export"
elif [ "${rust_needed}" -eq 1 ]; then
    echo
    echo "==> mobile: skipped, no mobile/ change against ${base}"
fi

collect

elapsed=$((SECONDS - started))
minutes=$((elapsed / 60))
seconds=$((elapsed % 60))
echo
echo "==> finished in ${minutes}m${seconds}s"

if [ "${scope}" = "full" ]; then
    if [ "${failures}" -eq 0 ]; then
        echo "CI-FAST: OK (scope=full)"
        exit 0
    fi
    echo "CI-FAST: FAILED (scope=full): ${failed[*]} in ${minutes}m${seconds}s"
    exit 1
fi

if [ "${failures}" -eq 0 ]; then
    echo "CI-FAST: OK (scope=changed, crates=${crates_label})"
    exit 0
fi
echo "CI-FAST: FAILED (scope=changed, crates=${crates_label}): ${failed[*]} in ${minutes}m${seconds}s"
exit 1
