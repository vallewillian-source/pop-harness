#!/usr/bin/env bash
set -euo pipefail

console="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$console"

if [ ! -d node_modules ]; then
    echo "SKIPPED: console/node_modules is missing — the binary will ship without the Console."
    echo "        Run \`cd apps/pop-harness/console && pnpm install\` and then this script."
    exit 0
fi

if ! command -v pnpm >/dev/null; then
    echo "pnpm not found in PATH; install it (corepack enable) or use npm run build." >&2
    exit 1
fi

pnpm run build
echo "OK: bundle in console/dist ($(find dist -type f | wc -l) files)"
