#!/usr/bin/env sh
set -eu
if [ -n "${POPH_SMOKE_OPEN_LOG:-}" ]; then
    printf '%s\n' "$*" >> "$POPH_SMOKE_OPEN_LOG"
fi
exit 0
