#!/usr/bin/env bash
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: build.sh --product <dir> [--linux|--mac|--win] [--dir] [--allow-cross] [--output <dir>]

Packages the desktop app for one product profile with electron-builder.

Options:
  --product <dir>   Product profile directory containing product.json and icons/ (required).
  --linux           Build Linux targets: AppImage, rpm, deb.
  --mac             Build macOS targets: dmg and zip for x64 and arm64.
  --win             Build Windows targets: NSIS installer for x64 and arm64.
  --dir             Build an unpacked application directory instead of installers.
  --allow-cross     Allow a target that does not match the host platform.
  --output <dir>    Output directory (default: desktop/release/<product id>).
  -h, --help        Show this help.

The target defaults to the host platform. Building for a platform other than the
host is refused unless --dir or --allow-cross is passed.

The script runs scripts/product-check.mjs, cleans desktop/out, runs build:app and
then electron-builder with electron-builder.config.mjs. POP_DESKTOP_PRODUCT and
POP_DESKTOP_OUTPUT are passed to the builder configuration. Nothing is published.

Signing and notarization read only from the environment and are never printed:
CSC_LINK or WIN_CSC_LINK and CSC_KEY_PASSWORD for signing; APPLE_TEAM_ID,
APPLE_ID and APPLE_APP_SPECIFIC_PASSWORD for macOS notarization.
EOF
}

die() {
    printf 'error: %s\n' "$1" >&2
    exit "${2:-2}"
}

desktop="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

product_arg=""
target=""
target_set=0
unpacked=0
allow_cross=0
output_arg=""

while [ "$#" -gt 0 ]; do
    case "$1" in
        --product)
            [ "$#" -ge 2 ] || die "--product requires a directory"
            product_arg="$2"
            shift 2
            ;;
        --output)
            [ "$#" -ge 2 ] || die "--output requires a directory"
            output_arg="$2"
            shift 2
            ;;
        --linux|--mac|--win)
            if [ "$target_set" -eq 1 ] && [ "$target" != "${1#--}" ]; then
                die "only one target may be selected"
            fi
            target="${1#--}"
            target_set=1
            shift
            ;;
        --dir)
            unpacked=1
            shift
            ;;
        --allow-cross)
            allow_cross=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            usage >&2
            die "unknown argument: $1"
            ;;
    esac
done

[ -n "$product_arg" ] || { usage >&2; die "--product <dir> is required"; }

if [ -d "$product_arg" ]; then
    product="$(cd "$product_arg" && pwd)"
elif [ -d "$desktop/$product_arg" ]; then
    product="$(cd "$desktop/$product_arg" && pwd)"
else
    die "product profile directory not found: $product_arg"
fi

case "$(uname -s)" in
    Linux*) host_platform="linux" ;;
    Darwin*) host_platform="mac" ;;
    MINGW*|MSYS*|CYGWIN*|Windows_NT) host_platform="win" ;;
    *) host_platform="unknown" ;;
esac

if [ -z "$target" ]; then
    if [ "$host_platform" = "unknown" ]; then
        die "cannot determine host platform; pass --linux, --mac or --win"
    fi
    target="$host_platform"
fi

if [ "$target" != "$host_platform" ] && [ "$unpacked" -ne 1 ] && [ "$allow_cross" -ne 1 ]; then
    die "building for $target on $host_platform is refused without --dir or --allow-cross" 3
fi

command -v node >/dev/null || die "node not found in PATH" 127
command -v pnpm >/dev/null || die "pnpm not found in PATH" 127

node "$desktop/scripts/product-check.mjs" "$product"

profile_id="$(node -e 'const fs = require("node:fs"); process.stdout.write(JSON.parse(fs.readFileSync(process.argv[1], "utf8")).id)' "$product/product.json")"
profile_executable="$(node -e 'const fs = require("node:fs"); process.stdout.write(JSON.parse(fs.readFileSync(process.argv[1], "utf8")).executableName)' "$product/product.json")"

if [ -n "$output_arg" ]; then
    case "$output_arg" in
        /*) output="$output_arg" ;;
        *) output="$(pwd)/$output_arg" ;;
    esac
else
    output="$desktop/release/$profile_id"
fi

export POP_DESKTOP_PRODUCT="$product"
export POP_DESKTOP_OUTPUT="$output"

rm -rf "$desktop/out"
(
    cd "$desktop"
    pnpm run build:app
)

builder_args=(--config "$desktop/electron-builder.config.mjs" --publish never)
case "$target" in
    linux) builder_args+=(--linux) ;;
    mac) builder_args+=(--mac) ;;
    win) builder_args+=(--win) ;;
esac
if [ "$unpacked" -eq 1 ]; then
    builder_args+=(--dir)
fi

(
    cd "$desktop"
    pnpm exec electron-builder "${builder_args[@]}"
)

file_size() {
    if stat -c %s "$1" >/dev/null 2>&1; then
        stat -c %s "$1"
    else
        stat -f %z "$1"
    fi
}

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d' ' -f1
    else
        shasum -a 256 "$1" | cut -d' ' -f1
    fi
}

printf 'output=%s\n' "$output"
if [ -d "$output" ]; then
    while IFS= read -r artifact; do
        [ -n "$artifact" ] || continue
        name="$(basename "$artifact")"
        case "$name" in
            builder-*) continue ;;
        esac
        printf 'artifact %s size=%s sha256=%s\n' "$artifact" "$(file_size "$artifact")" "$(sha256_of "$artifact")"
    done < <(find "$output" -maxdepth 1 -type f | sort)
    while IFS= read -r directory; do
        [ -n "$directory" ] || continue
        printf 'unpacked %s\n' "$directory"
        for candidate in \
            "$directory/$profile_executable" \
            "$directory/$profile_executable.exe" \
            "$directory/resources/app.asar" \
            "$directory/$profile_executable.app/Contents/Resources/app.asar"; do
            if [ -f "$candidate" ]; then
                printf 'file %s size=%s sha256=%s\n' "$candidate" "$(file_size "$candidate")" "$(sha256_of "$candidate")"
            fi
        done
    done < <(find "$output" -maxdepth 1 -mindepth 1 -type d | sort)
fi
