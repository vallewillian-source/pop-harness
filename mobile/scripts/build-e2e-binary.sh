#!/usr/bin/env bash
set -uo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
mobile_dir="$root/mobile"
console_dir="$root/console"

usage() {
    cat <<'EOF'
build-e2e-binary: build the poph binary for the mobile Playwright harness
usage: bash mobile/scripts/build-e2e-binary.sh
Builds the Console bundle first, then the poph, poph-extractor and plugin
binaries in release mode, and stores them under
~/.cache/pop-harness-mobile-e2e/bin/<short-sha>/ for mobile/scripts/e2e.sh.
EOF
}

fail() {
    printf 'build-e2e-binary: %s\n' "$1" >&2
    exit 1
}

case "${1:-}" in
    -h|--help)
        usage
        exit 0
        ;;
    "")
        ;;
    *)
        printf 'build-e2e-binary: unknown option: %s\n' "$1" >&2
        exit 2
        ;;
esac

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
root_canonical="$(canonical_path "$root")"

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

require_disk_for_build

if ! command -v cargo >/dev/null 2>&1; then
    fail "cargo is required to build"
fi
if ! command -v pnpm >/dev/null 2>&1; then
    fail "pnpm is required to build the Console bundle"
fi
if [[ ! -d "$console_dir/node_modules" ]]; then
    fail "console/node_modules is missing; run pnpm --dir console install --frozen-lockfile first"
fi
if [[ ! -d "$mobile_dir/node_modules" ]]; then
    fail "mobile/node_modules is missing; run pnpm --dir mobile install --frozen-lockfile first"
fi

target_raw="${CARGO_TARGET_DIR:-$HOME/.cache/pa-build/mobile-e2e}"
target_dir="$(refuse_local_stack "CARGO_TARGET_DIR" "$target_raw")"
case "$target_dir" in
    "$root_canonical"|"$root_canonical"/*)
        fail "CARGO_TARGET_DIR must stay outside the worktree: $target_raw"
        ;;
esac
export CARGO_TARGET_DIR="$target_dir"
export CARGO_PROFILE_DEV_DEBUG=0
export CARGO_PROFILE_TEST_DEBUG=0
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

if [[ ! -x "$target_dir/release/poph" ]]; then
    fail "built poph binary is missing: $target_dir/release/poph"
fi
if [[ ! -x "$target_dir/release/poph-extractor" ]]; then
    fail "built poph-extractor binary is missing: $target_dir/release/poph-extractor"
fi
plugin_src="$target_dir/release/plugin-eco"
if [[ ! -x "$plugin_src" ]]; then
    plugin_src="$target_dir/release/poph-plugin-eco"
fi
if [[ ! -x "$plugin_src" ]]; then
    fail "built plugin binary is missing for the shared store: $target_dir/release/plugin-eco"
fi

short_sha="$(git -C "$root" rev-parse --short HEAD)" || fail "cannot resolve the short HEAD sha"
if [[ -z "$short_sha" ]]; then
    fail "cannot resolve the short HEAD sha"
fi
shared_dir="$(refuse_local_stack "shared binary directory" "$HOME/.cache/pop-harness-mobile-e2e/bin/$short_sha")"
mkdir -p "$shared_dir" || fail "cannot create the shared binary directory: $shared_dir"
for name in poph poph-extractor; do
    cp "$target_dir/release/$name" "$shared_dir/$name" || fail "cannot copy $name into the shared binary directory: $shared_dir"
    chmod 755 "$shared_dir/$name" || fail "cannot mark $name executable in the shared binary directory: $shared_dir"
done
cp "$plugin_src" "$shared_dir/poph-plugin-eco" || fail "cannot copy poph-plugin-eco into the shared binary directory: $shared_dir"
cp "$plugin_src" "$shared_dir/plugin-eco" || fail "cannot copy plugin-eco into the shared binary directory: $shared_dir"
chmod 755 "$shared_dir/poph-plugin-eco" "$shared_dir/plugin-eco" || fail "cannot mark the plugin binary executable in the shared binary directory: $shared_dir"

printf 'build-e2e-binary: binary %s\n' "$shared_dir/poph"
if command -v sha256sum >/dev/null 2>&1; then
    printf 'build-e2e-binary: poph sha256 %s\n' "$(sha256sum "$shared_dir/poph" | awk '{print $1}')"
fi
printf 'build-e2e-binary: shared binaries %s\n' "$shared_dir"
