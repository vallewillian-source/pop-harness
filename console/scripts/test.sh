#!/usr/bin/env bash
set -euo pipefail

console="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$console"

if [ ! -d node_modules ]; then
    echo "SKIPPED: console/node_modules is missing — no component tests."
    echo "        Run \`cd apps/pop-harness/console && pnpm install\` (needs network once) and repeat."
    exit 0
fi

if ! command -v pnpm >/dev/null; then
    echo "pnpm not found in PATH; install it (corepack enable)." >&2
    exit 1
fi

pnpm run testar
echo "OK: Console component tests"
