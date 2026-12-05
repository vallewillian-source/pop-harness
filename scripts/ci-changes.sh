#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 2

base="$(bash "$ROOT/scripts/ci-base.sh" "${1:-}")"
git diff --name-only "${base}...HEAD"
