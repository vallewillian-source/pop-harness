#!/usr/bin/env bash
set -euo pipefail

desktop="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$desktop/target}"
export CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-0}"
export CARGO_PROFILE_TEST_DEBUG="${CARGO_PROFILE_TEST_DEBUG:-0}"

if ! command -v pnpm >/dev/null; then
    echo "pnpm not found in PATH; install it (corepack enable)." >&2
    exit 1
fi

cd "$desktop"

if [ ! -d node_modules ]; then
    pnpm install --frozen-lockfile
fi

node --test scripts/tests/*.test.mjs smoke/boot-check.test.mjs

pnpm run test

cargo test --manifest-path "$desktop/Cargo.toml" -p poph-desktop-tauri-core --locked

pnpm --dir "$desktop/web" run test
echo "OK: Desktop unit tests"
