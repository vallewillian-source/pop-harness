#!/usr/bin/env bash
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: build.sh --product <dir> --output <dir> [--server-bin <dir>] [--dir] [--fix-bundled-libs]

Builds the Tauri desktop shell for one product profile and packages it as a
Linux AppImage (or as an unpacked --dir build). The product name, binary name,
identifier and desktop entry carry the variant suffixes from variant.json, so
the result installs next to the Electron app without confusion: product name
"<name> (Tauri)", binary "<executable>-tauri", embedded desktop entry named
after the product name with StartupWMClass set to the binary name. The
installer names the installed desktop file "<executable>-tauri.desktop".

Options:
  --product <dir>       Product profile directory containing product.json and icons/ (required).
  --output <dir>        Output directory for the AppImage or unpacked build (required).
  --server-bin <dir>    Directory with poph and poph-extractor binaries. Required when the
                        profile has server.local = true and refused otherwise. The binaries
                        are bundled as resources under server/.
  --dir                 Build an unpacked binary (tauri build --no-bundle) instead of an AppImage.
  --fix-bundled-libs    Remove the bundled Wayland/xcb libraries listed in fix-appimage.sh
                        from the AppImage. Not needed on this host; the fix repacks the image
                        and needs appimagetool in PATH.
  -h, --help            Show this help.

The script runs desktop/scripts/product-check.mjs, builds the Electron
renderer pages unchanged with Vite into a staging directory, builds the web
shim, generates the Tauri configuration with tauri-config.mjs, and runs
tauri build with NO_STRIP=1 and APPIMAGE_EXTRACT_AND_RUN=1. On hosts with the
/usr/lib64 GStreamer layout the GSTREAMER_PLUGINS_DIR and
GSTREAMER_HELPERS_DIR variables are exported so bundleMediaFramework finds the
plugins. CARGO_TARGET_DIR is honored from the environment and defaults to
desktop-tauri/target. The AppImage is verified (embedded desktop entry name and
StartupWMClass, bundled server binaries are ELF x86-64) and renamed to
<executable>-tauri-<version>-x86_64.AppImage under --output, with its size and
sha256 printed. Nothing is installed and nothing is published.
EOF
}

die() {
    printf 'error: %s\n' "$1" >&2
    exit "${2:-2}"
}

desktop_tauri="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
repo_root="$(cd "$desktop_tauri/.." && pwd)"
desktop="$repo_root/desktop"

staging=""
cleanup() {
    if [ -n "$staging" ]; then
        rm -rf "$staging"
    fi
}
trap cleanup EXIT

file_size() {
    stat -c %s "$1"
}

sha256_of() {
    sha256sum "$1" | cut -d' ' -f1
}

product_arg=""
output_arg=""
server_bin_arg=""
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

command -v node >/dev/null || die "node not found in PATH" 127
command -v pnpm >/dev/null || die "pnpm not found in PATH" 127
command -v cargo >/dev/null || die "cargo not found in PATH" 127
export PATH="$HOME/.cargo/bin:$PATH"

node "$desktop/scripts/product-check.mjs" "$product"

profile_id="$(node -e 'const fs = require("node:fs"); process.stdout.write(JSON.parse(fs.readFileSync(process.argv[1], "utf8")).id)' "$product/product.json")"
profile_local="$(node -e 'const fs = require("node:fs"); const profile = JSON.parse(fs.readFileSync(process.argv[1], "utf8")); process.stdout.write(String(profile.server && profile.server.mode === "prompt" && profile.server.local === true))' "$product/product.json")"
version="$(node -e 'const fs = require("node:fs"); process.stdout.write(JSON.parse(fs.readFileSync(process.argv[1], "utf8")).version)' "$desktop/package.json")"
variant_executable="$(node -e 'const fs = require("node:fs"); const variant = JSON.parse(fs.readFileSync(process.argv[1], "utf8")); const profile = JSON.parse(fs.readFileSync(process.argv[2], "utf8")); process.stdout.write(profile.executableName + variant.executableSuffix)' "$desktop_tauri/variant.json" "$product/product.json")"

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
    node "$desktop/scripts/server-bin-check.mjs" "$server_bin" linux
fi

staging="$(mktemp -d)"
renderer_dir="$staging/renderer"
icons_dir="$staging/icons"
mkdir -p "$renderer_dir" "$icons_dir"

printf 'staging %s\n' "$staging"
printf 'product %s version=%s executable=%s\n' "$profile_id" "$version" "$variant_executable"

(
    cd "$desktop"
    ELECTRON_SKIP_BINARY_DOWNLOAD=1 pnpm install --frozen-lockfile
    pnpm exec vite build --config "$desktop/vite.renderer.config.ts" --outDir "$renderer_dir"
)

if [ ! -d "$desktop_tauri/node_modules" ]; then
    pnpm --dir "$desktop_tauri" install --frozen-lockfile
fi
node "$desktop_tauri/web/scripts/build.mjs"

icon_args=()
if command -v magick >/dev/null; then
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
    --variant "$desktop_tauri/variant.json"
    --base-config "$desktop_tauri/app/tauri.conf.json"
    --version "$version"
    --frontend-dist "$renderer_dir"
    --desktop-template-out "$staging/$variant_executable.desktop.template"
    --output "$staging/tauri.conf.json"
    "${icon_args[@]}"
)
if [ -n "$server_bin" ]; then
    config_args+=(--server-bin "$server_bin")
fi
node "$desktop_tauri/scripts/tauri-config.mjs" "${config_args[@]}"

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$desktop_tauri/target}"
export CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-0}"
export CARGO_PROFILE_TEST_DEBUG="${CARGO_PROFILE_TEST_DEBUG:-0}"
export CARGO_PROFILE_RELEASE_DEBUG="${CARGO_PROFILE_RELEASE_DEBUG:-0}"
export NO_STRIP=1
export APPIMAGE_EXTRACT_AND_RUN=1

if [ -z "${GSTREAMER_PLUGINS_DIR:-}" ] && [ ! -d /usr/lib/gstreamer-1.0 ] && [ -d /usr/lib64/gstreamer-1.0 ]; then
    export GSTREAMER_PLUGINS_DIR=/usr/lib64/gstreamer-1.0
fi
if [ -z "${GSTREAMER_HELPERS_DIR:-}" ] && [ -d /usr/lib64/gstreamer-1.0 ] && [ -d /usr/libexec/gstreamer-1.0 ]; then
    export GSTREAMER_HELPERS_DIR=/usr/libexec/gstreamer-1.0
fi

stamp="$(mktemp)"
printf 'stamp %s\n' "$stamp"

tauri_args=(build --config "$staging/tauri.conf.json")
if [ "$unpacked" -eq 1 ]; then
    tauri_args+=(--no-bundle)
else
    tauri_args+=(--bundles appimage)
fi

(
    cd "$desktop_tauri/app"
    "$desktop_tauri/node_modules/.bin/tauri" "${tauri_args[@]}"
)

mkdir -p "$output"

if [ "$unpacked" -eq 1 ]; then
    binary="$CARGO_TARGET_DIR/release/$variant_executable"
    if [ ! -f "$binary" ]; then
        echo "error: unpacked binary not found: $binary" >&2
        ls -la "$CARGO_TARGET_DIR/release" >&2
        exit 1
    fi
    cp "$binary" "$output/$variant_executable"
    chmod 755 "$output/$variant_executable"
    resources_source=""
    if [ -d "$CARGO_TARGET_DIR/release/resources" ]; then
        resources_source="$CARGO_TARGET_DIR/release/resources"
    fi
    if [ -n "$resources_source" ]; then
        cp -r "$resources_source" "$output/resources"
    else
        mkdir -p "$output/resources"
        cp "$product/product.json" "$output/resources/product.json"
        if [ -f "$product/icons/tray.png" ]; then
            cp "$product/icons/tray.png" "$output/resources/tray.png"
        fi
        if [ -n "$server_bin" ]; then
            mkdir -p "$output/resources/server"
            cp "$server_bin/poph" "$output/resources/server/poph"
            cp "$server_bin/poph-extractor" "$output/resources/server/poph-extractor"
            chmod 755 "$output/resources/server/poph" "$output/resources/server/poph-extractor"
        fi
    fi
    printf 'artifact %s size=%s sha256=%s\n' "$output/$variant_executable" "$(file_size "$output/$variant_executable")" "$(sha256_of "$output/$variant_executable")"
    printf 'output=%s\n' "$output"
    exit 0
fi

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
    bash "$desktop_tauri/scripts/fix-appimage.sh" --remove-bundled-libs "$image"
else
    bash "$desktop_tauri/scripts/fix-appimage.sh" "$image"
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
if ! grep -Eq '^Name=.* \(Tauri\)$' "$desktop_file"; then
    echo "error: embedded desktop Name does not end with (Tauri)" >&2
    rm -rf "$extract_dir"
    exit 1
fi
if ! grep -Fq -- "StartupWMClass=$variant_executable" "$desktop_file"; then
    echo "error: embedded desktop StartupWMClass is not $variant_executable" >&2
    rm -rf "$extract_dir"
    exit 1
fi
if ! grep -Fq -- "Icon=$variant_executable" "$desktop_file"; then
    echo "error: embedded desktop Icon is not $variant_executable" >&2
    rm -rf "$extract_dir"
    exit 1
fi
printf 'verified desktop entry %s\n' "$desktop_file"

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

renamed="$output/$variant_executable-$version-x86_64.AppImage"
cp "$image" "$renamed"
printf 'artifact %s size=%s sha256=%s\n' "$renamed" "$(file_size "$renamed")" "$(sha256_of "$renamed")"
printf 'output=%s\n' "$output"
