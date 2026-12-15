#!/usr/bin/env bash
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 2
export PATH="$HOME/.cargo/bin:$PATH"

failures=0
failed=()
started=$SECONDS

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

if ! base="$(bash scripts/ci-base.sh "${1:-}" 2>&1)"; then
    echo "CI-FAST: FAILED (${base})"
    exit 2
fi

echo "==> scope: changes against ${base}"
changes="$(bash scripts/ci-changes.sh "${base}")"
console_steps=0
if printf '%s\n' "${changes}" | grep -qE '^(console/|crates/poph-server/src/api/)'; then
    console_steps=1
fi

if ! command -v cargo-nextest >/dev/null; then
    echo "CI-FAST: FAILED (cargo-nextest is missing: cargo install cargo-nextest --locked)"
    exit 2
fi

run "formatting" cargo fmt --all -- --check
run "clippy" cargo clippy --workspace --all-targets --locked -- -D warnings
run "tests" cargo nextest run --workspace --locked
run "doc tests" cargo test --workspace --locked --doc
run "docs links" python3 scripts/check-docs.py --structure
run "docs checker test" python3 scripts/tests/test-check-docs.py
run "public names" bash scripts/check-private-names.sh "${base}"
run "comments (gate: allowlist and pending per module)" bash scripts/check-comments.sh
run "glossary (domain terms defined in docs/reference/glossary.md)" python3 scripts/glossary-terms.py --validate
run "names (gate: allowlist of published names and pending per module)" bash scripts/check-names.sh
run "english (gate: Portuguese outside the Console catalogue)" bash scripts/check-english.sh

if [ "${console_steps}" -eq 1 ]; then
    run "console (type check)" bash console/scripts/typecheck.sh
    run "console (component tests)" bash console/scripts/test.sh
    run "console (OpenAPI client)" bash console/scripts/verify-api.sh
else
    echo
    echo "==> console: skipped, no console/ or API route change against ${base}"
fi

elapsed=$((SECONDS - started))
minutes=$((elapsed / 60))
seconds=$((elapsed % 60))
echo
if [ "${failures}" -eq 0 ]; then
    echo "CI-FAST: OK in ${minutes}m${seconds}s"
    exit 0
fi
echo "CI-FAST: FAILED (${failures}): ${failed[*]} in ${minutes}m${seconds}s"
exit 1
