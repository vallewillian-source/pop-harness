#!/usr/bin/env bash
set -euo pipefail

desktop="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$desktop"

if ! command -v pnpm >/dev/null; then
    echo "pnpm not found in PATH; install it (corepack enable)." >&2
    exit 1
fi

if [ ! -d node_modules ]; then
    ELECTRON_SKIP_BINARY_DOWNLOAD=1 pnpm install --frozen-lockfile
fi

node --test scripts/tests/*.test.mjs

pnpm run test
echo "OK: Desktop unit tests"
