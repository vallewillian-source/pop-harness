#!/usr/bin/env bash
set -euo pipefail
umask 077

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
TARGET="$SCRIPT_DIR/.env"
SOURCE="$SCRIPT_DIR/.env.example"

if [[ -e "$TARGET" ]]; then
    printf 'init-env: %s already exists; refusing to overwrite it.\n' "$TARGET" >&2
    printf 'Move or remove the file before running this script again.\n' >&2
    exit 1
fi

if [[ ! -f "$SOURCE" ]]; then
    printf 'init-env: template not found: %s\n' "$SOURCE" >&2
    exit 1
fi

random_hex() {
    od -An -N24 -tx1 /dev/urandom | tr -d ' \n'
}

evolution_key="$(random_hex)"
postgres_password="$(random_hex)"
if [[ -z "$evolution_key" || -z "$postgres_password" ]]; then
    printf 'init-env: could not generate random secrets\n' >&2
    exit 1
fi

temporary="$(mktemp "$SCRIPT_DIR/.env.tmp.XXXXXX")"
cleanup() {
    rm -f "$temporary"
}
trap cleanup EXIT

sed \
    -e "s|^EVOLUTION_API_KEY=.*|EVOLUTION_API_KEY=$evolution_key|" \
    -e "s|^POSTGRES_PASSWORD=.*|POSTGRES_PASSWORD=$postgres_password|" \
    "$SOURCE" > "$temporary"
chmod 0600 "$temporary"

if ! ln "$temporary" "$TARGET" 2>/dev/null; then
    printf 'init-env: %s already exists; refusing to overwrite it.\n' "$TARGET" >&2
    exit 1
fi
rm -f "$temporary"
trap - EXIT

printf 'Created %s with mode 0600.\n' "$TARGET"
printf 'Review the model provider and Evolution settings in it, then start the stack:\n'
printf '  docker compose -f %s/compose.yaml up -d\n' "$SCRIPT_DIR"
