#!/usr/bin/env bash
set -uo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
console_dir="$root/console"
tier="full"
grep_value=""
project_value=""
spec_value=""
repeat_value=""
workers_value=""
binary_value=""
out_value=""
headed=0
grep_explicit=0
build_only=0
install_model=0
self_check=0
no_build=0

usage() {
    cat <<'EOF'
console-e2e: manual Playwright runner for the Console (never part of CI)
usage: bash scripts/console-e2e.sh [options]
  --tier smoke|full|matrix   test tier (default full)
  --grep <regex>             test title filter
  --project <name>           desktop-light|desktop-dark|mobile-light|mobile-dark
  --spec <path>              spec file filter
  --repeat-each <n>          repeat each test n times
  --headed                   run headed
  --workers <n>              worker count (env POPH_E2E_WORKERS, default 3)
  --binary <path>            poph binary path for the harness (also POPH_E2E_BINARY)
  --no-build                 accepted; no build runs in this runner yet
  --build-only               build poph binaries with CARGO_TARGET_DIR, store shared binaries under ~/.cache/pop-harness-console-e2e/bin/<short-sha> and print the shared path
  --install-model            install the embedding model into the suite cache
  --self-check               prove CI isolation and typecheck, no browser
  --out <dir>                report directory (env POPH_E2E_OUT)
  -h, --help                 show this help
EOF
}

fail() {
    printf 'console-e2e: %s\n' "$1" >&2
    exit 1
}

die_usage() {
    printf 'console-e2e: %s\n' "$1" >&2
    exit 2
}

refuse_value() {
    local label="$1"
    local value="$2"
    if [[ "$value" == *"poph-local-stack"* ]]; then
        fail "refusing $label under the local stack cache: $value"
    fi
    if [[ "$value" =~ (^|[^0-9])(18491|8098|8110)([^0-9]|$) ]]; then
        fail "refusing $label with a forbidden port: $value"
    fi
}

canonical_path() {
    local path="$1"
    case "$path" in
        /*) ;;
        *) path="$PWD/$path" ;;
    esac
    local resolved=""
    local rest="$path"
    local depth=0
    local comp candidate target
    while [[ -n "$rest" ]]; do
        depth=$((depth + 1))
        if [[ "$depth" -gt 80 ]]; then
            return 1
        fi
        rest="${rest#/}"
        if [[ -z "$rest" ]]; then
            break
        fi
        if [[ "$rest" == */* ]]; then
            comp="${rest%%/*}"
            rest="${rest#*/}"
        else
            comp="$rest"
            rest=""
        fi
        case "$comp" in
            ""|".")
                continue
                ;;
            "..")
                resolved="${resolved%/*}"
                continue
                ;;
        esac
        candidate="$resolved/$comp"
        if [[ -L "$candidate" ]]; then
            target="$(readlink "$candidate")" || return 1
            case "$target" in
                /*) resolved="" ;;
                *) resolved="${candidate%/*}" ;;
            esac
            if [[ -n "$rest" ]]; then
                rest="$target/$rest"
            else
                rest="$target"
            fi
            continue
        fi
        resolved="$candidate"
    done
    printf '%s' "${resolved:-/}"
}

local_stack_canonical="$(canonical_path "$HOME/.cache/poph-local-stack")" || fail "cannot resolve the local stack cache path"

refuse_canonical_path() {
    local label="$1"
    local value="$2"
    local canonical
    canonical="$(canonical_path "$value")" || fail "cannot resolve $label: $value"
    refuse_value "$label" "$value"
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

models_dir_value() {
    printf '%s' "${POPH_E2E_MODELS_DIR:-$HOME/.cache/pop-harness-console-e2e/models}"
}

require_disk_for_build() {
    local free_kb
    free_kb="$(df -P / | awk 'NR==2 {print $4}')"
    if [[ ! "$free_kb" =~ ^[0-9]+$ ]]; then
        fail "cannot read free disk space on /"
    fi
    if [[ "$free_kb" -le 62914560 ]]; then
        fail "need more than 60GB free on / to compile Rust (free KB: $free_kb)"
    fi
}

resolve_binary_path() {
    local value="$1"
    local canonical
    canonical="$(refuse_canonical_path "binary" "$value")"
    if [[ ! -x "$canonical" ]]; then
        fail "poph binary is not executable: $value"
    fi
    printf '%s' "$canonical"
}

store_shared_binaries() {
    local target_dir="$1"
    local short_sha
    short_sha="$(git -C "$root" rev-parse --short HEAD)" || fail "cannot resolve the short HEAD sha for the shared binary directory"
    if [[ -z "$short_sha" ]]; then
        fail "cannot resolve the short HEAD sha for the shared binary directory"
    fi
    local shared_dir
    shared_dir="$(refuse_canonical_path "shared binary directory" "$HOME/.cache/pop-harness-console-e2e/bin/$short_sha")"
    mkdir -p "$shared_dir" || fail "cannot create the shared binary directory: $shared_dir"
    local name
    for name in poph poph-extractor; do
        if [[ ! -x "$target_dir/release/$name" ]]; then
            fail "built binary is missing for the shared store: $target_dir/release/$name"
        fi
        cp "$target_dir/release/$name" "$shared_dir/$name" || fail "cannot copy $name into the shared binary directory: $shared_dir"
        chmod 755 "$shared_dir/$name" || fail "cannot mark $name executable in the shared binary directory: $shared_dir"
    done
    local plugin_src="$target_dir/release/plugin-eco"
    if [[ ! -x "$plugin_src" ]]; then
        plugin_src="$target_dir/release/poph-plugin-eco"
    fi
    if [[ ! -x "$plugin_src" ]]; then
        fail "built plugin binary is missing for the shared store: $target_dir/release/plugin-eco"
    fi
    cp "$plugin_src" "$shared_dir/poph-plugin-eco" || fail "cannot copy poph-plugin-eco into the shared binary directory: $shared_dir"
    cp "$plugin_src" "$shared_dir/plugin-eco" || fail "cannot copy plugin-eco into the shared binary directory: $shared_dir"
    chmod 755 "$shared_dir/poph-plugin-eco" "$shared_dir/plugin-eco" || fail "cannot mark the plugin binary executable in the shared binary directory: $shared_dir"
    binary_value="$shared_dir/poph"
    printf 'console-e2e: shared binaries %s\n' "$shared_dir"
    if command -v sha256sum >/dev/null 2>&1; then
        printf 'console-e2e: shared poph sha256 %s\n' "$(sha256sum "$shared_dir/poph" | awk '{print $1}')"
    fi
}

run_build() {
    require_disk_for_build
    local target_raw="${CARGO_TARGET_DIR:-$HOME/.cache/pa-build/$(basename "$root")}"
    local target_dir
    target_dir="$(refuse_canonical_path "CARGO_TARGET_DIR" "$target_raw")"
    local root_canonical
    root_canonical="$(canonical_path "$root")" || fail "cannot resolve the worktree path: $root"
    case "$target_dir" in
        "$root_canonical"|"$root_canonical"/*)
            fail "CARGO_TARGET_DIR must stay outside the worktree: $target_raw"
            ;;
    esac
    if [[ ! -d "$console_dir/node_modules" ]]; then
        fail "console/node_modules is missing; run pnpm --dir console install --frozen-lockfile before --build-only"
    fi
    if ! command -v cargo >/dev/null 2>&1; then
        fail "cargo is required to build"
    fi
    export CARGO_TARGET_DIR="$target_dir"
    mkdir -p "$target_dir" || fail "cannot create CARGO_TARGET_DIR: $target_dir"
    if ! bash "$console_dir/scripts/build.sh"; then
        fail "console bundle build failed"
    fi
    if ! (
        cd "$root" || exit 1
        cargo build --release --locked -p poph -p poph-files -p poph-plugin-eco --bins
    ); then
        fail "cargo build failed"
    fi
    binary_value="$target_dir/release/poph"
    if [[ ! -x "$binary_value" ]]; then
        fail "built poph binary is missing: $binary_value"
    fi
    if [[ ! -x "$target_dir/release/poph-extractor" ]]; then
        fail "built poph-extractor binary is missing: $target_dir/release/poph-extractor"
    fi
    store_shared_binaries "$target_dir"
    printf 'console-e2e: binary %s\n' "$binary_value"
}

run_install_model() {
    local binary="$1"
    local models_dir
    models_dir="$(refuse_canonical_path "models directory" "$(models_dir_value)")"
    case "$models_dir" in
        *'"'*|*'\'*)
            fail "models directory contains a quote or backslash: $models_dir"
            ;;
    esac
    local work_dir
    work_dir="$(mktemp -d)" || fail "cannot create a temporary directory for model install"
    printf '[data]\ndirectory = "%s/data"\nmodels = "%s"\n' "$work_dir" "$models_dir" >"$work_dir/poph.toml"
    local rc=0
    "$binary" --config "$work_dir/poph.toml" model install --json || rc=$?
    rm -rf "$work_dir"
    if [[ "$rc" -ne 0 ]]; then
        fail "model install failed with exit $rc"
    fi
    printf 'console-e2e: models %s\n' "$models_dir"
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --tier)
            require_value "$1" "${2:-}"
            case "$2" in
                smoke|full|matrix) tier="$2" ;;
                *) die_usage "unknown tier: $2" ;;
            esac
            shift 2
            ;;
        --grep)
            require_value "$1" "${2:-}"
            grep_value="$2"
            grep_explicit=1
            shift 2
            ;;
        --project)
            require_value "$1" "${2:-}"
            case "$2" in
                desktop-light|desktop-dark|mobile-light|mobile-dark) project_value="$2" ;;
                *) die_usage "unknown project: $2" ;;
            esac
            shift 2
            ;;
        --spec)
            require_value "$1" "${2:-}"
            spec_value="$2"
            shift 2
            ;;
        --repeat-each)
            require_value "$1" "${2:-}"
            require_positive "$1" "$2"
            repeat_value="$2"
            shift 2
            ;;
        --workers)
            require_value "$1" "${2:-}"
            require_positive "$1" "$2"
            workers_value="$2"
            shift 2
            ;;
        --binary)
            require_value "$1" "${2:-}"
            binary_value="$2"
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
        --no-build)
            no_build=1
            shift
            ;;
        --build-only)
            build_only=1
            shift
            ;;
        --install-model)
            install_model=1
            shift
            ;;
        --self-check)
            self_check=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            printf 'console-e2e: unknown option: %s\n' "$1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

if [[ -n "$binary_value" ]]; then
    refuse_canonical_path "--binary" "$binary_value" >/dev/null
fi
if [[ -n "$out_value" ]]; then
    refuse_canonical_path "--out" "$out_value" >/dev/null
fi
if [[ -n "$spec_value" ]]; then
    refuse_value "--spec" "$spec_value"
fi
if [[ -n "$grep_value" ]]; then
    refuse_value "--grep" "$grep_value"
fi
if [[ -n "${POPH_E2E_OUT:-}" ]]; then
    refuse_canonical_path "POPH_E2E_OUT" "$POPH_E2E_OUT" >/dev/null
fi
if [[ -n "${POPH_E2E_BINARY:-}" ]]; then
    refuse_canonical_path "POPH_E2E_BINARY" "$POPH_E2E_BINARY" >/dev/null
fi
if [[ -n "${CARGO_TARGET_DIR:-}" ]]; then
    refuse_canonical_path "CARGO_TARGET_DIR" "$CARGO_TARGET_DIR" >/dev/null
fi
if [[ -n "${POPH_E2E_MODELS_DIR:-}" ]]; then
    refuse_canonical_path "POPH_E2E_MODELS_DIR" "$POPH_E2E_MODELS_DIR" >/dev/null
fi
if [[ -n "${TMPDIR:-}" ]]; then
    refuse_canonical_path "TMPDIR" "$TMPDIR" >/dev/null
fi

run_self_check() {
    if [[ ! -d "$console_dir/node_modules" ]]; then
        fail "console/node_modules is missing; run pnpm --dir console install --frozen-lockfile"
    fi
    if ! command -v pnpm >/dev/null 2>&1; then
        fail "pnpm is required for the self-check"
    fi
    local ci_file
    for ci_file in "$root/scripts/ci-fast.sh" "$root/scripts/ci.sh" "$root/scripts/ci-changes.sh" "$console_dir/scripts/test.sh" "$console_dir/scripts/typecheck.sh" "$console_dir/scripts/build.sh"; do
        if [[ ! -f "$ci_file" ]]; then
            fail "missing file needed for the self-check: $ci_file"
        fi
    done
    if [[ ! -d "$root/.github" ]]; then
        fail "missing directory needed for the self-check: $root/.github"
    fi
    local ci_hits
    if command -v rg >/dev/null 2>&1; then
        ci_hits="$(rg -n -e playwright -e console-e2e "$root/.github" "$root/scripts/ci-fast.sh" "$root/scripts/ci.sh" "$root/scripts/ci-changes.sh" "$console_dir/scripts/test.sh" "$console_dir/scripts/typecheck.sh" "$console_dir/scripts/build.sh" 2>/dev/null || true)"
    else
        ci_hits="$(grep -rnI -e playwright -e console-e2e "$root/.github" "$root/scripts/ci-fast.sh" "$root/scripts/ci.sh" "$root/scripts/ci-changes.sh" "$console_dir/scripts/test.sh" "$console_dir/scripts/typecheck.sh" "$console_dir/scripts/build.sh" 2>/dev/null || true)"
    fi
    if [[ -n "$ci_hits" ]]; then
        printf '%s\n' "$ci_hits" >&2
        fail "Playwright leaked into CI files"
    fi
    printf 'console-e2e self-check: CI grep empty\n'
    local vitest_list
    vitest_list="$(pnpm --dir "$console_dir" exec vitest list 2>/dev/null || true)"
    if [[ -z "$vitest_list" ]]; then
        fail "vitest list produced no output"
    fi
    local vitest_hits
    vitest_hits="$(printf '%s\n' "$vitest_list" | grep -E '(^|/)playwright/|console/playwright' || true)"
    if [[ -n "$vitest_hits" ]]; then
        printf '%s\n' "$vitest_hits" >&2
        fail "vitest list includes Playwright files"
    fi
    printf 'console-e2e self-check: vitest playwright entries 0\n'
    if ! pnpm --dir "$console_dir" run e2e:typecheck; then
        fail "e2e:typecheck failed"
    fi
    printf 'console-e2e self-check: OK\n'
}

if [[ "$self_check" -eq 1 ]]; then
    run_self_check
    exit 0
fi

if [[ "$build_only" -eq 1 ]]; then
    run_build
    if [[ "$install_model" -eq 1 ]]; then
        run_install_model "$binary_value"
    fi
    exit 0
fi

if [[ ! -d "$console_dir/node_modules" ]]; then
    fail "console/node_modules is missing; run pnpm --dir console install --frozen-lockfile"
fi
if ! command -v pnpm >/dev/null 2>&1; then
    fail "pnpm is required"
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

stamp="$(date -u +%Y%m%dT%H%M%SZ)"
out_raw="${out_value:-${POPH_E2E_OUT:-$HOME/.cache/pop-harness-console-e2e/runs/$stamp}}"
out_dir="$(refuse_canonical_path "--out" "$out_raw")"
mkdir -p "$out_dir" || fail "cannot create output directory: $out_dir"
export POPH_E2E_OUT="$out_dir"

if [[ -n "$workers_value" ]]; then
    export POPH_E2E_WORKERS="$workers_value"
fi
if [[ "$no_build" -eq 1 ]]; then
    export POPH_E2E_NO_BUILD=1
fi
if [[ -z "$binary_value" && -n "${POPH_E2E_BINARY:-}" ]]; then
    binary_value="$POPH_E2E_BINARY"
fi
if [[ -n "$binary_value" ]]; then
    binary_value="$(resolve_binary_path "$binary_value")"
    export POPH_E2E_BINARY="$binary_value"
    printf 'console-e2e: binary %s\n' "$binary_value"
fi
if [[ "$install_model" -eq 1 ]]; then
    export POPH_E2E_INSTALL_MODEL=1
    if [[ -z "$binary_value" ]]; then
        fail "--install-model needs --binary <path> or POPH_E2E_BINARY (build first with --build-only)"
    fi
    run_install_model "$binary_value"
fi

project_list=()
case "$tier" in
    smoke)
        if [[ -z "$grep_value" ]]; then
            grep_value="@smoke"
        fi
        if [[ -z "$project_value" ]]; then
            project_list=("desktop-light")
        else
            project_list=("$project_value")
        fi
        ;;
    matrix)
        if [[ -z "$project_value" ]]; then
            project_list=("desktop-dark" "mobile-light" "mobile-dark")
        else
            project_list=("$project_value")
        fi
        ;;
    full)
        if [[ -n "$project_value" ]]; then
            project_list=("$project_value")
        fi
        ;;
esac

if [[ "$grep_explicit" -eq 0 && -n "${POPH_E2E_LLM_URL:-}" ]]; then
    grep_value="@llm-agnostic"
    printf 'console-e2e: external LLM configured; running only @llm-agnostic tests\n'
fi

play_args=()
if [[ ${#project_list[@]} -gt 0 ]]; then
    for project_name in "${project_list[@]}"; do
        play_args+=("--project" "$project_name")
    done
fi
if [[ -n "$grep_value" ]]; then
    play_args+=("--grep" "$grep_value")
fi
if [[ "$headed" -eq 1 ]]; then
    play_args+=("--headed")
fi
if [[ -n "$repeat_value" ]]; then
    play_args+=("--repeat-each" "$repeat_value")
fi
if [[ -n "$spec_value" ]]; then
    play_args+=("$spec_value")
fi

rc=0
if [[ ${#play_args[@]} -gt 0 ]]; then
    pnpm --dir "$console_dir" exec playwright test -c playwright/playwright.config.ts "${play_args[@]}" || rc=$?
else
    pnpm --dir "$console_dir" exec playwright test -c playwright/playwright.config.ts || rc=$?
fi
printf 'console-e2e: out %s\n' "$out_dir"
printf 'console-e2e: html report %s/playwright-report/index.html\n' "$out_dir"
printf 'console-e2e: json report %s/results.json\n' "$out_dir"
exit "$rc"
