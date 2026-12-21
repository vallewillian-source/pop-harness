#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
export CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-0}"
export CARGO_PROFILE_TEST_DEBUG="${CARGO_PROFILE_TEST_DEBUG:-0}"

if ! command -v pnpm >/dev/null; then
    echo "pnpm not found in PATH; install it (corepack enable)." >&2
    exit 1
fi

cargo test --manifest-path "$root/Cargo.toml" -p poph-desktop-tauri-core --locked

if [ ! -d "$root/node_modules" ]; then
    pnpm --dir "$root" install --frozen-lockfile
fi

pnpm --dir "$root/web" run test
echo "OK: desktop-tauri tests"
