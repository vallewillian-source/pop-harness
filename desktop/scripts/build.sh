#!/usr/bin/env bash
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: build.sh --product <dir> [--linux|--mac|--win] [--dir] [--allow-cross] [--output <dir>] [--server-bin <dir>]

Packages the desktop app for one product profile with electron-builder.

Options:
  --product <dir>   Product profile directory containing product.json and icons/ (required).
  --linux           Build Linux targets: AppImage, rpm, deb.
  --mac             Build macOS targets: dmg and zip for x64 and arm64.
  --win             Build Windows targets: NSIS installer for x64 and arm64.
  --dir             Build an unpacked application directory instead of installers.
  --allow-cross     Allow a target that does not match the host platform.
  --output <dir>    Output directory (default: desktop/release/<product id>).
  --server-bin <dir> Directory with poph and poph-extractor binaries for the build
                    platform. Required when the profile has server.local = true and
                    refused otherwise. The binaries are copied to resources/server/.
  -h, --help        Show this help.

The target defaults to the host platform. Building for a platform other than the
host is refused unless --dir or --allow-cross is passed.

The script runs scripts/product-check.mjs, cleans desktop/out, runs build:app and
then electron-builder with electron-builder.config.mjs. POP_DESKTOP_PRODUCT and
POP_DESKTOP_OUTPUT are passed to the builder configuration. Nothing is published.
For Linux installers it verifies the built AppImage launcher and desktop entry
contain no sandbox bypass and removes the AppImage when the check fails.

Signing and notarization read only from the environment and are never printed:
CSC_LINK or WIN_CSC_LINK and CSC_KEY_PASSWORD for signing; APPLE_TEAM_ID,
APPLE_ID and APPLE_APP_SPECIFIC_PASSWORD for macOS notarization.

Server binaries are verified against the build platform before anything is built:
ELF x86-64 for Linux, Mach-O arm64 for macOS and PE32+ x64 for Windows. Their
sha256 sums are printed. Profiles with server.local = true build only the narrowed
targets (Linux x64, macOS arm64, Windows x64) and are ad-hoc signed on macOS when
CSC_LINK is not set.
EOF
}

die() {
    printf 'error: %s\n' "$1" >&2
    exit "${2:-2}"
}

desktop="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

stamp=""
server_staging=""

cleanup() {
    if [ -n "$stamp" ]; then
        rm -f "$stamp"
    fi
    if [ -n "$server_staging" ]; then
        rm -rf "$server_staging"
    fi
}
trap cleanup EXIT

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

product_arg=""
target=""
target_set=0
unpacked=0
allow_cross=0
output_arg=""
server_bin_arg=""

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
        --server-bin)
            [ "$#" -ge 2 ] || die "--server-bin requires a directory"
            server_bin_arg="$2"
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
profile_local="$(node -e 'const fs = require("node:fs"); const profile = JSON.parse(fs.readFileSync(process.argv[1], "utf8")); process.stdout.write(String(profile.server && profile.server.mode === "prompt" && profile.server.local === true))' "$product/product.json")"

server_bin=""
if [ "$profile_local" = "true" ]; then
    [ -n "$server_bin_arg" ] || die "--server-bin <dir> is required when the profile has server.local = true"
elif [ -n "$server_bin_arg" ]; then
    die "--server-bin is refused for profiles without server.local = true"
fi

if [ -n "$server_bin_arg" ]; then
    if [ -d "$server_bin_arg" ]; then
        server_bin="$(cd "$server_bin_arg" && pwd)"
    elif [ -d "$desktop/$server_bin_arg" ]; then
        server_bin="$(cd "$desktop/$server_bin_arg" && pwd)"
    else
        die "server-bin directory not found: $server_bin_arg"
    fi
    node "$desktop/scripts/server-bin-check.mjs" "$server_bin" "$target"
    server_staging="$(mktemp -d "$desktop/build/server-bin.XXXXXX")"
    case "$target" in
        win) server_suffix=".exe" ;;
        *) server_suffix="" ;;
    esac
    for server_name in "poph$server_suffix" "poph-extractor$server_suffix"; do
        cp "$server_bin/$server_name" "$server_staging/$server_name"
        if [ "$target" != "win" ]; then
            chmod 755 "$server_staging/$server_name"
        fi
        printf 'server-binary %s size=%s sha256=%s\n' "$server_name" "$(file_size "$server_staging/$server_name")" "$(sha256_of "$server_staging/$server_name")"
    done
    export POP_DESKTOP_SERVER_BIN="$server_staging"
    export POP_DESKTOP_SERVER_PLATFORM="$target"
fi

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

stamp="$(mktemp)"

(
    cd "$desktop"
    pnpm exec electron-builder "${builder_args[@]}"
)

if [ "$target" = "linux" ] && [ "$unpacked" -ne 1 ]; then
    appimage_count=0
    while IFS= read -r image; do
        [ -n "$image" ] || continue
        appimage_count=$((appimage_count + 1))
        extract_dir="$(mktemp -d)"
        if ! (cd "$extract_dir" && "$image" --appimage-extract AppRun >/dev/null 2>&1) || [ ! -f "$extract_dir/squashfs-root/AppRun" ]; then
            echo "error: could not extract AppRun from $image" >&2
            rm -rf "$extract_dir"
            rm -f "$image"
            exit 1
        fi
        apprun="$extract_dir/squashfs-root/AppRun"
        if grep -Fq -- '--no-sandbox' "$apprun"; then
            echo "error: $image AppRun contains a forbidden sandbox bypass flag" >&2
            rm -rf "$extract_dir"
            rm -f "$image"
            exit 1
        fi
        if ! grep -Fq -- 'unshare -Ur true' "$apprun"; then
            echo "error: $image AppRun is not the fail-closed launcher" >&2
            rm -rf "$extract_dir"
            rm -f "$image"
            exit 1
        fi
        desktop_dir="$(mktemp -d)"
        if ! (cd "$desktop_dir" && "$image" --appimage-extract '*.desktop' >/dev/null 2>&1); then
            echo "error: could not extract the desktop entry from $image" >&2
            rm -rf "$extract_dir" "$desktop_dir"
            rm -f "$image"
            exit 1
        fi
        desktop_file="$(find "$desktop_dir/squashfs-root" -maxdepth 1 -name '*.desktop' -print -quit)"
        if [ -z "$desktop_file" ] || grep -Fq -- '--no-sandbox' "$desktop_file" || ! grep -Fq -- "StartupWMClass=$profile_executable" "$desktop_file"; then
            echo "error: $image desktop entry failed the launcher check" >&2
            rm -rf "$extract_dir" "$desktop_dir"
            rm -f "$image"
            exit 1
        fi
        rm -rf "$extract_dir" "$desktop_dir"
        printf 'verified launcher %s\n' "$image"
    done < <(find "$output" -maxdepth 1 -type f -name '*.AppImage' -newer "$stamp" | sort)
    if [ "$appimage_count" -eq 0 ]; then
        echo "error: no new AppImage produced in $output" >&2
        exit 1
    fi
fi

printf 'output=%s\n' "$output"
if [ -d "$output" ]; then
    while IFS= read -r artifact; do
        [ -n "$artifact" ] || continue
        name="$(basename "$artifact")"
        case "$name" in
            builder-*) continue ;;
        esac
        printf 'artifact %s size=%s sha256=%s\n' "$artifact" "$(file_size "$artifact")" "$(sha256_of "$artifact")"
    done < <(find "$output" -maxdepth 1 -type f -newer "$stamp" | sort)
    while IFS= read -r directory; do
        [ -n "$directory" ] || continue
        if [ -z "$(find "$directory" -type f -newer "$stamp" -print -quit)" ]; then
            continue
        fi
        if [ "$target" = "linux" ]; then
            unpacked_apprun="$directory/AppRun"
            if [ ! -f "$unpacked_apprun" ] || grep -Fq -- '--no-sandbox' "$unpacked_apprun" || ! grep -Fq -- 'unshare -Ur true' "$unpacked_apprun"; then
                echo "error: unpacked launcher failed verification: $unpacked_apprun" >&2
                exit 1
            fi
            printf 'verified launcher %s\n' "$unpacked_apprun"
        fi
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
