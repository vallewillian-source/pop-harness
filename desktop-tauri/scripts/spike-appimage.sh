#!/usr/bin/env bash
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
app="$root/app"

if ! command -v pnpm >/dev/null; then
    echo "pnpm not found in PATH" >&2
    exit 1
fi

if [ ! -d "$root/node_modules" ]; then
    pnpm --dir "$root" install --frozen-lockfile
fi

export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
export CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-0}"
export CARGO_PROFILE_TEST_DEBUG="${CARGO_PROFILE_TEST_DEBUG:-0}"
export NO_STRIP=1
export APPIMAGE_EXTRACT_AND_RUN=1

if [ -z "${GSTREAMER_PLUGINS_DIR:-}" ] && [ ! -d /usr/lib/gstreamer-1.0 ] && [ -d /usr/lib64/gstreamer-1.0 ]; then
    export GSTREAMER_PLUGINS_DIR=/usr/lib64/gstreamer-1.0
fi
if [ -z "${GSTREAMER_HELPERS_DIR:-}" ] && [ -d /usr/lib64/gstreamer-1.0 ] && [ -d /usr/libexec/gstreamer-1.0 ]; then
    export GSTREAMER_HELPERS_DIR=/usr/libexec/gstreamer-1.0
fi

cd "$app"
"$root/node_modules/.bin/tauri" build --bundles appimage

shopt -s nullglob
bundles=("$CARGO_TARGET_DIR"/release/bundle/appimage/*.AppImage)
if [ "${#bundles[@]}" -eq 0 ]; then
    echo "no AppImage produced under $CARGO_TARGET_DIR/release/bundle/appimage" >&2
    exit 1
fi
for bundle in "${bundles[@]}"; do
    stat -c '%n %s bytes' "$bundle"
    sha256sum "$bundle"
done
