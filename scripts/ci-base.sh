#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 2

candidate="${1:-${CI_BASE_SHA:-}}"

if [ -n "$candidate" ]; then
    if git rev-parse --verify --quiet "${candidate}^{commit}" >/dev/null; then
        git rev-parse "${candidate}^{commit}"
        exit 0
    fi
    echo "ci-base: ${candidate} is not a commit in this clone" >&2
    exit 2
fi

if git rev-parse --verify --quiet origin/main >/dev/null; then
    git merge-base origin/main HEAD
    exit 0
fi

if git rev-parse --verify --quiet HEAD^ >/dev/null; then
    git rev-parse HEAD^
    exit 0
fi

echo "ci-base: no base commit; pass the base commit as the first argument" >&2
exit 2
