#!/usr/bin/env bash
set -euo pipefail

desktop="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$desktop"

if ! command -v pnpm >/dev/null; then
    echo "pnpm not found in PATH; install it (corepack enable)." >&2
    exit 1
fi

if [ ! -d node_modules ]; then
    pnpm install --frozen-lockfile
fi

pnpm run typecheck
pnpm --dir "$desktop/web" run typecheck
node "$desktop/web/scripts/build.mjs" --check
echo "OK: Desktop type check"
