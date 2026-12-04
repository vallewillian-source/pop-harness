#!/usr/bin/env bash
set -euo pipefail

console="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
root="$(cd "$console/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"

if [ ! -x "$console/node_modules/.bin/openapi-typescript" ]; then
    echo "SKIPPED: console/node_modules is missing."
    echo "        Run \`cd apps/pop-harness/console && pnpm install\` (needs network once) and repeat."
    exit 0
fi

temporary="$(mktemp -d)"
trap 'rm -rf "$temporary"' EXIT

bash "$console/gen-api.sh" --out "$temporary/schema.d.ts" >"$temporary/log" 2>&1 || {
    cat "$temporary/log"
    echo "the client generator failed" >&2
    exit 1
}

if ! diff -u "$console/src/api/schema.d.ts" "$temporary/schema.d.ts" >"$temporary/diff"; then
    echo "console/src/api/schema.d.ts differs from the server OpenAPI." >&2
    echo "Run \`cd apps/pop-harness && bash console/gen-api.sh\` and commit the result." >&2
    head -60 "$temporary/diff" >&2
    exit 1
fi

echo "OK: OpenAPI client up to date ($(wc -l <"$console/src/api/schema.d.ts") lines)"
