#!/usr/bin/env bash
set -uo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
mobile_dir="$root/mobile"
grep_value=""
project_value=""
spec_value=""
binary_value=""
out_value=""
workers_value=""
headed=0

usage() {
    cat <<'EOF'
e2e: manual Playwright runner for the mobile web app (never part of CI)
usage: bash mobile/scripts/e2e.sh [options]
  --grep <regex>       test title filter
  --project <name>     mobile-dark|mobile-light
  --spec <path>        spec file filter
  --binary <path>      poph binary path (also POPH_E2E_BINARY)
  --workers <n>        worker count (env POPH_E2E_WORKERS, default 3)
  --headed             run headed
  --out <dir>          report directory (env POPH_E2E_OUT)
  -h, --help           show this help
The runner builds the web export, boots the isolated Console harness with
stubs only, serves the export in front of it with scripts/serve-web.mjs,
and runs Playwright. Set POPH_MOBILE_DIST to reuse a previous export.
EOF
}

fail() {
    printf 'mobile-e2e: %s\n' "$1" >&2
    exit 1
}

die_usage() {
    printf 'mobile-e2e: %s\n' "$1" >&2
    exit 2
}

for dir in "$HOME/.cargo/bin" "$HOME/.local/bin" "$HOME/.local/opt/node-v22.23.2-linux-x64/bin"; do
    if [[ -d "$dir" ]]; then
        export PATH="$dir:$PATH"
    fi
done

canonical_path() {
    local path="$1"
    if command -v realpath >/dev/null 2>&1; then
        realpath -m "$path"
    else
        case "$path" in
            /*) printf '%s' "$path" ;;
            *) printf '%s/%s' "$PWD" "$path" ;;
        esac
    fi
}

local_stack_canonical="$(canonical_path "$HOME/.cache/poph-local-stack")"

refuse_local_stack() {
    local label="$1"
    local value="$2"
    local canonical
    canonical="$(canonical_path "$value")"
    case "$value" in
        *poph-local-stack*)
            fail "refusing $label under the local stack cache: $value"
            ;;
    esac
    case "$canonical" in
        "$local_stack_canonical"|"$local_stack_canonical"/*)
            fail "refusing $label under the local stack cache: $value"
            ;;
    esac
    printf '%s' "$canonical"
}

require_value() {
    local label="$1"
    local value="${2:-}"
    if [[ -z "$value" ]]; then
        die_usage "$label needs a value"
    fi
}

require_positive() {
    local label="$1"
    local value="$2"
    if [[ ! "$value" =~ ^[0-9]*[1-9][0-9]*$ ]]; then
        die_usage "$label needs a positive integer: $value"
    fi
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --grep)
            require_value "$1" "${2:-}"
            grep_value="$2"
            shift 2
            ;;
        --project)
            require_value "$1" "${2:-}"
            case "$2" in
                mobile-dark|mobile-light) project_value="$2" ;;
                *) die_usage "unknown project: $2" ;;
            esac
            shift 2
            ;;
        --spec)
            require_value "$1" "${2:-}"
            spec_value="$2"
            shift 2
            ;;
        --binary)
            require_value "$1" "${2:-}"
            binary_value="$2"
            shift 2
            ;;
        --workers)
            require_value "$1" "${2:-}"
            require_positive "$1" "$2"
            workers_value="$2"
            shift 2
            ;;
        --out)
            require_value "$1" "${2:-}"
            out_value="$2"
            shift 2
            ;;
        --headed)
            headed=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            printf 'mobile-e2e: unknown option: %s\n' "$1" >&2
            exit 2
            ;;
    esac
done

if [[ ! -d "$mobile_dir/node_modules" ]]; then
    fail "mobile/node_modules is missing; run pnpm --dir mobile install --frozen-lockfile first"
fi
if [[ ! -d "$mobile_dir/node_modules/@playwright/test" ]]; then
    fail "mobile/node_modules/@playwright/test is missing; run pnpm --dir mobile install --frozen-lockfile first"
fi
playwright_link="$root/console/playwright/node_modules/@playwright/test"
if [[ -L "$playwright_link" ]]; then
    if [[ "$(readlink "$playwright_link")" != "$mobile_dir/node_modules/@playwright/test" ]]; then
        ln -sfn "$mobile_dir/node_modules/@playwright/test" "$playwright_link" || fail "cannot link the Playwright copy for the Console harness"
    fi
elif [[ -e "$playwright_link" ]]; then
    fail "refusing Playwright link destination that already exists: $playwright_link"
else
    mkdir -p "$(dirname "$playwright_link")" || fail "cannot create the Playwright link directory"
    ln -s "$mobile_dir/node_modules/@playwright/test" "$playwright_link" || fail "cannot link the Playwright copy for the Console harness"
fi
if ! command -v pnpm >/dev/null 2>&1; then
    fail "pnpm is required"
fi
if ! command -v node >/dev/null 2>&1; then
    fail "node is required"
fi
if [[ "${POPH_E2E_BROWSER:-}" != "bundled" ]]; then
    if ! command -v google-chrome >/dev/null 2>&1 && ! command -v chromium >/dev/null 2>&1 && ! command -v chromium-browser >/dev/null 2>&1; then
        fail "Chrome is missing; install Chrome or set POPH_E2E_BROWSER=bundled"
    fi
fi

free_kb="$(df -P "$root" | awk 'NR==2 {print $4}')"
if [[ ! "$free_kb" =~ ^[0-9]+$ ]]; then
    fail "cannot read free disk space"
fi
if [[ "$free_kb" -lt 20971520 ]]; then
    fail "need at least 20GB free on the repository filesystem"
fi

if [[ -z "$binary_value" && -n "${POPH_E2E_BINARY:-}" ]]; then
    binary_value="$POPH_E2E_BINARY"
fi
if [[ -z "$binary_value" ]]; then
    newest_binary=""
    newest_mtime=0
    for candidate in "$HOME"/.cache/pop-harness-mobile-e2e/bin/*/poph; do
        if [[ ! -x "$candidate" ]]; then
            continue
        fi
        mtime="$(stat -c %Y "$candidate" 2>/dev/null || printf '0')"
        if [[ "$mtime" =~ ^[0-9]+$ ]] && [[ "$mtime" -gt "$newest_mtime" ]]; then
            newest_mtime="$mtime"
            newest_binary="$candidate"
        fi
    done
    binary_value="$newest_binary"
fi
if [[ -z "$binary_value" ]]; then
    fail "no poph binary found; run bash mobile/scripts/build-e2e-binary.sh first or set POPH_E2E_BINARY"
fi
binary_value="$(refuse_local_stack "binary" "$binary_value")"
if [[ ! -x "$binary_value" ]]; then
    fail "poph binary is not executable: $binary_value"
fi
printf 'mobile-e2e: binary %s\n' "$binary_value"
export POPH_E2E_BINARY="$binary_value"

stamp="$(date -u +%Y%m%dT%H%M%SZ)"
out_raw="${out_value:-${POPH_E2E_OUT:-$HOME/.cache/pop-harness-mobile-e2e/runs/$stamp}}"
out_dir="$(refuse_local_stack "out directory" "$out_raw")"
mkdir -p "$out_dir" || fail "cannot create output directory: $out_dir"
export POPH_E2E_OUT="$out_dir"

if [[ -n "$workers_value" ]]; then
    export POPH_E2E_WORKERS="$workers_value"
fi

dist_raw="${POPH_MOBILE_DIST:-}"
if [[ -n "$dist_raw" ]]; then
    dist_dir="$(refuse_local_stack "web export directory" "$dist_raw")"
    if [[ ! -f "$dist_dir/index.html" ]]; then
        fail "web export is missing at $dist_dir; unset POPH_MOBILE_DIST to rebuild it"
    fi
    printf 'mobile-e2e: web export %s (reused)\n' "$dist_dir"
else
    dist_dir="$out_dir/web-dist"
    printf 'mobile-e2e: building web export in %s\n' "$dist_dir"
    if ! pnpm --dir "$mobile_dir" exec expo export --platform web --output-dir "$dist_dir"; then
        fail "web export failed"
    fi
fi
export POPH_MOBILE_DIST="$dist_dir"

play_args=()
if [[ -n "$project_value" ]]; then
    play_args+=("--project" "$project_value")
fi
if [[ -n "$grep_value" ]]; then
    play_args+=("--grep" "$grep_value")
fi
if [[ "$headed" -eq 1 ]]; then
    play_args+=("--headed")
fi
if [[ -n "$spec_value" ]]; then
    play_args+=("$spec_value")
fi

rc=0
if [[ ${#play_args[@]} -gt 0 ]]; then
    (cd "$mobile_dir" && pnpm exec playwright test -c playwright/playwright.config.ts "${play_args[@]}") || rc=$?
else
    (cd "$mobile_dir" && pnpm exec playwright test -c playwright/playwright.config.ts) || rc=$?
fi

printf 'mobile-e2e: out %s\n' "$out_dir"
printf 'mobile-e2e: html report %s/playwright-report/index.html\n' "$out_dir"
printf 'mobile-e2e: json report %s/results.json\n' "$out_dir"
if [[ -f "$out_dir/isolation.json" ]]; then
    printf 'mobile-e2e: isolation report %s/isolation.json\n' "$out_dir"
    if grep -q '"unchanged": true' "$out_dir/isolation.json"; then
        printf 'mobile-e2e: local stack unchanged\n'
    else
        printf 'mobile-e2e: local stack changed (see isolation report)\n' >&2
        if [[ "$rc" -eq 0 ]]; then
            rc=1
        fi
    fi
else
    printf 'mobile-e2e: isolation report missing\n' >&2
    if [[ "$rc" -eq 0 ]]; then
        rc=1
    fi
fi
exit "$rc"
