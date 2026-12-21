#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if ! command -v pnpm >/dev/null; then
    echo "pnpm not found in PATH; install it (corepack enable)." >&2
    exit 1
fi

if [ ! -d "$root/node_modules" ]; then
    pnpm --dir "$root" install --frozen-lockfile
fi

pnpm --dir "$root/web" run typecheck
node "$root/web/scripts/build.mjs" --check
echo "OK: desktop-tauri type check"
