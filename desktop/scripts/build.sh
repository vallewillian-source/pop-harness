#!/usr/bin/env bash
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: build.sh --product <dir> --output <dir> [--server-bin <dir>] [--target <linux|mac|win>] [--dir] [--fix-bundled-libs]

Builds the Tauri desktop shell for one product profile for the host platform:
a Linux AppImage, a macOS .app/.dmg/.zip bundle or a Windows NSIS setup (or
an unpacked --dir build). The product name, binary name, identifier and
desktop entry come straight from the profile's product.json: product name
"<name>", binary "<executable>", embedded desktop entry named after the
product name with StartupWMClass and Icon set to the binary name. The
installer names the installed desktop file "<executable>.desktop". The
profile icons/icon.png is bundled as a resource under icons/ on every host;
the bundle icon is the generated PNGs on Linux, the profile icon.icns on
macOS and the profile icon.ico on Windows. The server binaries are bundled
as resources under server/ with the host binary suffix.

Options:
  --product <dir>       Product profile directory containing product.json and icons/ (required).
  --output <dir>        Output directory for the bundles or unpacked build (required).
  --server-bin <dir>    Directory with poph and poph-extractor binaries for the host. Required
                        when the profile has server.local = true and refused otherwise. The
                        binaries are bundled as resources under server/.
  --target <platform>   Requested platform (linux, mac or win). Refused when it is not the
                        host platform: packaging never cross-builds.
  --dir                 Build an unpacked binary (tauri build --no-bundle) instead of a bundle.
  --fix-bundled-libs    Remove the bundled Wayland/xcb libraries listed in fix-appimage.sh
                        from the AppImage (Linux only). Not needed on this host; the fix
                        repacks the image and needs appimagetool in PATH.
  -h, --help            Show this help.

The script runs desktop/scripts/product-check.mjs, builds the renderer pages
unchanged with Vite into a staging directory, builds the web shim, generates
the Tauri configuration with tauri-config.mjs, and runs tauri build with
NO_STRIP=1. On Linux it also sets APPIMAGE_EXTRACT_AND_RUN=1 and exports the
GStreamer plugin directories so bundleMediaFramework finds the plugins.
CARGO_TARGET_DIR is honored from the environment and defaults to
desktop/target. Linux output is verified (embedded desktop entry name and
StartupWMClass, icons/icon.png resource, bundled server binaries are ELF
x86-64) and renamed to <executable>-<version>-x86_64.AppImage. macOS output
is the .app directory plus <executable>-<version>-macos-arm64.dmg and .zip.
Windows output is <executable>-<version>-x64-setup.exe. Sizes and sha256
values are printed. Nothing is installed and nothing is published.
EOF
}

die() {
    printf 'error: %s\n' "$1" >&2
    exit "${2:-2}"
}

desktop="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
repo_root="$(cd "$desktop/.." && pwd)"

staging=""
cleanup() {
    if [ -n "$staging" ]; then
        rm -rf "$staging"
    fi
}
trap cleanup EXIT

file_size() {
    if [ "$(uname -s)" = "Darwin" ]; then
        stat -f %z "$1"
    else
        stat -c %s "$1"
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
output_arg=""
server_bin_arg=""
target_arg=""
unpacked=0
fix_libs=0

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
        --target)
            [ "$#" -ge 2 ] || die "--target requires a platform"
            target_arg="$2"
            shift 2
            ;;
        --dir)
            unpacked=1
            shift
            ;;
        --fix-bundled-libs)
            fix_libs=1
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
[ -n "$output_arg" ] || { usage >&2; die "--output <dir> is required"; }

if [ -d "$product_arg" ]; then
    product="$(cd "$product_arg" && pwd)"
elif [ -d "$repo_root/$product_arg" ]; then
    product="$(cd "$repo_root/$product_arg" && pwd)"
elif [ -d "$desktop/$product_arg" ]; then
    product="$(cd "$desktop/$product_arg" && pwd)"
else
    die "product profile directory not found: $product_arg"
fi

case "$output_arg" in
    /*) output="$output_arg" ;;
    *) output="$(pwd)/$output_arg" ;;
esac

case "$(uname -s)" in
    Linux*) host_platform="linux" ;;
    Darwin*) host_platform="mac" ;;
    MINGW*|MSYS*|CYGWIN*|Windows_NT) host_platform="win" ;;
    *) die "unsupported host platform: $(uname -s)" 3 ;;
esac

if [ -n "$target_arg" ]; then
    case "$target_arg" in
        linux|mac|win) ;;
        *) die "unknown --target platform: $target_arg (expected linux, mac or win)" ;;
    esac
    if [ "$target_arg" != "$host_platform" ]; then
        die "refusing to cross-build: target $target_arg is not the host platform $host_platform; build on a $target_arg host" 3
    fi
fi

if [ "$fix_libs" -eq 1 ] && [ "$host_platform" != "linux" ]; then
    die "--fix-bundled-libs is Linux-only" 3
fi

command -v node >/dev/null || die "node not found in PATH" 127
command -v pnpm >/dev/null || die "pnpm not found in PATH" 127
command -v cargo >/dev/null || die "cargo not found in PATH" 127
export PATH="$HOME/.cargo/bin:$PATH"

node "$desktop/scripts/product-check.mjs" "$product"

profile_id="$(node -e 'const fs = require("node:fs"); process.stdout.write(JSON.parse(fs.readFileSync(process.argv[1], "utf8")).id)' "$product/product.json")"
profile_local="$(node -e 'const fs = require("node:fs"); const profile = JSON.parse(fs.readFileSync(process.argv[1], "utf8")); process.stdout.write(String(profile.server && profile.server.mode === "prompt" && profile.server.local === true))' "$product/product.json")"
version="$(node -e 'const fs = require("node:fs"); process.stdout.write(JSON.parse(fs.readFileSync(process.argv[1], "utf8")).version)' "$desktop/package.json")"
executable_name="$(node -e 'const fs = require("node:fs"); process.stdout.write(JSON.parse(fs.readFileSync(process.argv[1], "utf8")).executableName)' "$product/product.json")"
product_name="$(node -e 'const fs = require("node:fs"); process.stdout.write(JSON.parse(fs.readFileSync(process.argv[1], "utf8")).productName)' "$product/product.json")"

server_bin=""
if [ "$profile_local" = "true" ]; then
    [ -n "$server_bin_arg" ] || die "--server-bin <dir> is required when the profile has server.local = true"
elif [ -n "$server_bin_arg" ]; then
    die "--server-bin is refused for profiles without server.local = true"
fi

if [ -n "$server_bin_arg" ]; then
    if [ -d "$server_bin_arg" ]; then
        server_bin="$(cd "$server_bin_arg" && pwd)"
    elif [ -d "$repo_root/$server_bin_arg" ]; then
        server_bin="$(cd "$repo_root/$server_bin_arg" && pwd)"
    else
        die "server-bin directory not found: $server_bin_arg"
    fi
    node "$desktop/scripts/server-bin-check.mjs" "$server_bin" "$host_platform"
fi

staging_base="${CARGO_TARGET_DIR:-$desktop/target}"
mkdir -p "$staging_base"
staging="$(mktemp -d "$staging_base/staging.XXXXXX")"
renderer_dir="$staging/renderer"
icons_dir="$staging/icons"
mkdir -p "$renderer_dir" "$icons_dir"

printf 'staging %s\n' "$staging"
printf 'product %s version=%s executable=%s\n' "$profile_id" "$version" "$executable_name"

(
    cd "$desktop"
    pnpm install --frozen-lockfile
    pnpm exec vite build --config "$desktop/vite.renderer.config.ts" --outDir "$renderer_dir"
)

node "$desktop/web/scripts/build.mjs"

icon_args=()
if [ "$host_platform" = "mac" ]; then
    [ -f "$product/icons/icon.icns" ] || die "macOS bundle icon not found: $product/icons/icon.icns"
    icon_args+=(--icon "$product/icons/icon.icns")
elif [ "$host_platform" = "win" ]; then
    [ -f "$product/icons/icon.ico" ] || die "Windows bundle icon not found: $product/icons/icon.ico"
    icon_args+=(--icon "$product/icons/icon.ico")
elif command -v magick >/dev/null; then
    for size in 32 128 256 512; do
        magick "$product/icons/icon.png" -resize "${size}x${size}" "PNG32:$icons_dir/${size}x${size}.png"
        icon_args+=(--icon "$icons_dir/${size}x${size}.png")
    done
else
    cp "$product/icons/icon-512.png" "$icons_dir/512x512.png"
    cp "$product/icons/icon.png" "$icons_dir/1024x1024.png"
    icon_args+=(--icon "$icons_dir/512x512.png" --icon "$icons_dir/1024x1024.png")
fi

config_args=(
    --product "$product"
    --base-config "$desktop/app/tauri.conf.json"
    --version "$version"
    --frontend-dist "$renderer_dir"
    --desktop-template-out "$staging/$executable_name.desktop.template"
    --output "$staging/tauri.conf.json"
    --platform "$host_platform"
    "${icon_args[@]}"
)
if [ -n "$target_arg" ]; then
    config_args+=(--target "$target_arg")
fi
if [ -n "$server_bin" ]; then
    config_args+=(--server-bin "$server_bin")
fi
node "$desktop/scripts/tauri-config.mjs" "${config_args[@]}"

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$desktop/target}"
export CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-0}"
export CARGO_PROFILE_TEST_DEBUG="${CARGO_PROFILE_TEST_DEBUG:-0}"
export CARGO_PROFILE_RELEASE_DEBUG="${CARGO_PROFILE_RELEASE_DEBUG:-0}"
export NO_STRIP=1
if [ "$host_platform" = "linux" ]; then
    export APPIMAGE_EXTRACT_AND_RUN=1
fi

if [ "$host_platform" = "linux" ] && [ -z "${GSTREAMER_PLUGINS_DIR:-}" ]; then
    for gstreamer_candidate in /usr/lib/gstreamer-1.0 /usr/lib/x86_64-linux-gnu/gstreamer-1.0 /usr/lib64/gstreamer-1.0; do
        if [ -d "$gstreamer_candidate" ]; then
            export GSTREAMER_PLUGINS_DIR="$gstreamer_candidate"
            break
        fi
    done
fi
if [ "$host_platform" = "linux" ] && [ -z "${GSTREAMER_HELPERS_DIR:-}" ] && [ -d /usr/libexec/gstreamer-1.0 ]; then
    export GSTREAMER_HELPERS_DIR=/usr/libexec/gstreamer-1.0
fi

stamp="$(mktemp)"
printf 'stamp %s\n' "$stamp"

tauri_args=(build --config "$staging/tauri.conf.json")
if [ "$unpacked" -eq 1 ]; then
    tauri_args+=(--no-bundle)
else
    case "$host_platform" in
        linux) tauri_args+=(--bundles appimage) ;;
        mac) tauri_args+=(--bundles app,dmg) ;;
        win) tauri_args+=(--bundles nsis) ;;
    esac
fi

(
    cd "$desktop/app"
    "$desktop/node_modules/.bin/tauri" "${tauri_args[@]}"
)

mkdir -p "$output"

if [ "$unpacked" -eq 1 ]; then
    binary_name="$executable_name"
    server_suffix=""
    if [ "$host_platform" = "win" ]; then
        binary_name="$executable_name.exe"
        server_suffix=".exe"
    fi
    binary="$CARGO_TARGET_DIR/release/$binary_name"
    if [ ! -f "$binary" ]; then
        echo "error: unpacked binary not found: $binary" >&2
        ls -la "$CARGO_TARGET_DIR/release" >&2
        exit 1
    fi
    cp "$binary" "$output/$binary_name"
    if [ "$host_platform" != "win" ]; then
        chmod 755 "$output/$binary_name"
    fi
    resources_source=""
    if [ -d "$CARGO_TARGET_DIR/release/resources" ]; then
        resources_source="$CARGO_TARGET_DIR/release/resources"
    fi
    if [ -n "$resources_source" ]; then
        cp -r "$resources_source" "$output/resources"
    else
        mkdir -p "$output/resources/icons"
        cp "$product/product.json" "$output/resources/product.json"
        if [ -f "$product/icons/icon.png" ]; then
            cp "$product/icons/icon.png" "$output/resources/icons/icon.png"
        fi
        if [ -f "$product/icons/tray.png" ]; then
            cp "$product/icons/tray.png" "$output/resources/icons/tray.png"
            cp "$product/icons/tray.png" "$output/resources/tray.png"
        fi
        if [ -n "$server_bin" ]; then
            mkdir -p "$output/resources/server"
            cp "$server_bin/poph$server_suffix" "$output/resources/server/poph$server_suffix"
            cp "$server_bin/poph-extractor$server_suffix" "$output/resources/server/poph-extractor$server_suffix"
            if [ "$host_platform" != "win" ]; then
                chmod 755 "$output/resources/server/poph$server_suffix" "$output/resources/server/poph-extractor$server_suffix"
            fi
        fi
    fi
    printf 'artifact %s size=%s sha256=%s\n' "$output/$binary_name" "$(file_size "$output/$binary_name")" "$(sha256_of "$output/$binary_name")"
    printf 'output=%s\n' "$output"
    exit 0
fi

case "$host_platform" in
    linux)
bundle_dir="$CARGO_TARGET_DIR/release/bundle/appimage"
image=""
while IFS= read -r candidate; do
    [ -n "$candidate" ] || continue
    image="$candidate"
done < <(find "$bundle_dir" -maxdepth 1 -type f -name '*.AppImage' -newer "$stamp" 2>/dev/null | sort)

if [ -z "$image" ]; then
    while IFS= read -r candidate; do
        [ -n "$candidate" ] || continue
        image="$candidate"
    done < <(find "$bundle_dir" -maxdepth 1 -type f -name '*.AppImage' 2>/dev/null | sort)
fi

if [ -z "$image" ] || [ ! -f "$image" ]; then
    echo "error: no AppImage produced under $bundle_dir" >&2
    exit 1
fi

if [ "$fix_libs" -eq 1 ]; then
    bash "$desktop/scripts/fix-appimage.sh" --remove-bundled-libs "$image"
else
    bash "$desktop/scripts/fix-appimage.sh" "$image"
fi

extract_dir="$(mktemp -d)"
if ! (cd "$extract_dir" && APPIMAGE_EXTRACT_AND_RUN=1 "$image" --appimage-extract >/dev/null 2>&1); then
    echo "error: could not extract $image" >&2
    rm -rf "$extract_dir"
    exit 1
fi
appdir="$extract_dir/squashfs-root"

desktop_file="$(find "$appdir" -maxdepth 1 \( -type f -o -type l \) -name '*.desktop' -print -quit)"
if [ -z "$desktop_file" ]; then
    echo "error: no desktop entry embedded in $image" >&2
    rm -rf "$extract_dir"
    exit 1
fi
printf 'embedded-desktop %s\n' "$(basename "$desktop_file")"
grep -E '^(Name|Exec|Icon|StartupWMClass)=' "$desktop_file" || true
if ! grep -Fq -- "Name=$product_name" "$desktop_file"; then
    echo "error: embedded desktop Name is not $product_name" >&2
    rm -rf "$extract_dir"
    exit 1
fi
if ! grep -Fq -- "StartupWMClass=$executable_name" "$desktop_file"; then
    echo "error: embedded desktop StartupWMClass is not $executable_name" >&2
    rm -rf "$extract_dir"
    exit 1
fi
if ! grep -Fq -- "Icon=$executable_name" "$desktop_file"; then
    echo "error: embedded desktop Icon is not $executable_name" >&2
    rm -rf "$extract_dir"
    exit 1
fi
printf 'verified desktop entry %s\n' "$desktop_file"

product_icon_resource="$(find "$appdir" -type f -path '*/icons/icon.png' -print -quit)"
if [ -z "$product_icon_resource" ]; then
    echo "error: bundled resource icons/icon.png not found in $image" >&2
    rm -rf "$extract_dir"
    exit 1
fi
printf 'verified bundled resource %s\n' "$product_icon_resource"

if [ -n "$server_bin" ]; then
    for server_name in poph poph-extractor; do
        bundled="$(find "$appdir" -type f -name "$server_name" -print -quit)"
        if [ -z "$bundled" ]; then
            echo "error: bundled server binary $server_name not found in $image" >&2
            rm -rf "$extract_dir"
            exit 1
        fi
        description="$(file "$bundled")"
        printf 'bundled %s %s\n' "$server_name" "$description"
        case "$description" in
            *"ELF 64-bit"*x86-64*) ;;
            *)
                echo "error: bundled $server_name is not an ELF x86-64 binary" >&2
                rm -rf "$extract_dir"
                exit 1
                ;;
        esac
    done
fi
rm -rf "$extract_dir"

renamed="$output/$executable_name-$version-x86_64.AppImage"
cp "$image" "$renamed"
printf 'artifact %s size=%s sha256=%s\n' "$renamed" "$(file_size "$renamed")" "$(sha256_of "$renamed")"
        ;;
    mac)
        bundle_root="$CARGO_TARGET_DIR/release/bundle"
        app_path="$(find "$bundle_root/macos" -type d -name '*.app' -print -quit 2>/dev/null)"
        if [ -z "$app_path" ] || [ ! -d "$app_path" ]; then
            echo "error: no .app produced under $bundle_root/macos" >&2
            exit 1
        fi
        dmg_path="$(find "$bundle_root/dmg" -type f -name '*.dmg' -print -quit 2>/dev/null)"
        if [ -z "$dmg_path" ] || [ ! -f "$dmg_path" ]; then
            echo "error: no .dmg produced under $bundle_root/dmg" >&2
            exit 1
        fi
        icns_file="$(find "$app_path" -type f -name 'icon.icns' -print -quit)"
        if [ -z "$icns_file" ]; then
            echo "error: no icon.icns inside $app_path" >&2
            exit 1
        fi
        printf 'verified bundle icon %s\n' "$icns_file"
        mac_icon_resource="$(find "$app_path" -type f -path '*/icons/icon.png' -print -quit)"
        if [ -z "$mac_icon_resource" ]; then
            echo "error: bundled resource icons/icon.png not found in $app_path" >&2
            exit 1
        fi
        printf 'verified bundled resource %s\n' "$mac_icon_resource"
        app_out="$output/$(basename "$app_path")"
        rm -rf "$app_out"
        cp -R "$app_path" "$app_out"
        zip_out="$output/$executable_name-$version-macos-arm64.zip"
        rm -f "$zip_out"
        ditto -c -k --sequesterRsrc --keepParent "$app_out" "$zip_out"
        dmg_out="$output/$executable_name-$version-macos-arm64.dmg"
        cp "$dmg_path" "$dmg_out"
        printf 'artifact %s size=%s sha256=%s\n' "$app_out" "$(du -sk "$app_out" | cut -f1)KiB" "directory"
        printf 'artifact %s size=%s sha256=%s\n' "$dmg_out" "$(file_size "$dmg_out")" "$(sha256_of "$dmg_out")"
        printf 'artifact %s size=%s sha256=%s\n' "$zip_out" "$(file_size "$zip_out")" "$(sha256_of "$zip_out")"
        ;;
    win)
        bundle_root="$CARGO_TARGET_DIR/release/bundle/nsis"
        setup_path="$(find "$bundle_root" -type f -name '*.exe' -print -quit 2>/dev/null)"
        if [ -z "$setup_path" ] || [ ! -f "$setup_path" ]; then
            echo "error: no NSIS setup produced under $bundle_root" >&2
            exit 1
        fi
        setup_out="$output/$executable_name-$version-x64-setup.exe"
        cp "$setup_path" "$setup_out"
        printf 'artifact %s size=%s sha256=%s\n' "$setup_out" "$(file_size "$setup_out")" "$(sha256_of "$setup_out")"
        ;;
esac
printf 'output=%s\n' "$output"
