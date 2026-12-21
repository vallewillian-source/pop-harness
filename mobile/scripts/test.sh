#!/usr/bin/env bash
set -euo pipefail

mobile="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$mobile"

if [ ! -d node_modules ]; then
    echo "SKIPPED: mobile/node_modules is missing — no unit tests."
    echo "        Run \`pnpm --dir mobile install\` (needs network once) and repeat."
    exit 0
fi

if ! command -v pnpm >/dev/null; then
    echo "pnpm not found in PATH; install it (corepack enable)." >&2
    exit 1
fi

pnpm exec jest "$@"
echo "OK: Mobile unit tests"
