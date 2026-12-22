#!/usr/bin/env bash
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: fix-appimage.sh [--remove-bundled-libs] <AppImage|extracted-AppDir>

Applies the fixes decided for the Tauri AppImage on this host. By default the
script removes nothing: the spike showed the bundled Wayland and xcb libraries
are not harmful on this host, so the AppImage is left unchanged and the script
only reports which of those libraries it carries. With --remove-bundled-libs
the six libraries of the tauri#15976 family are removed from usr/lib/ so a
blank window on another host can be fixed; an AppDir argument is patched in
place, an AppImage argument is repacked and needs appimagetool in PATH.
EOF
}

die() {
    printf 'error: %s\n' "$1" >&2
    exit "${2:-2}"
}

remove_libs=0
target=""

while [ "$#" -gt 0 ]; do
    case "$1" in
        --remove-bundled-libs)
            remove_libs=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            [ -z "$target" ] || die "only one target may be given"
            target="$1"
            shift
            ;;
    esac
done

case "$(uname -s)" in
    Linux*) ;;
    *) die "fix-appimage.sh is Linux-only; this host is $(uname -s)" 3 ;;
esac

[ -n "$target" ] || { usage >&2; die "an AppImage or extracted AppDir is required"; }
[ -e "$target" ] || die "target not found: $target"

libs=(
    libwayland-cursor.so.0
    libwayland-egl.so.1
    libwayland-server.so.0
    libxkbcommon.so.0
    libxcb-render.so.0
    libxcb-shm.so.0
)

extract_dir=""
cleanup() {
    if [ -n "$extract_dir" ]; then
        rm -rf "$extract_dir"
    fi
}
trap cleanup EXIT

input_is_appimage=0
appdir=""
if [ -d "$target" ]; then
    appdir="$(cd "$target" && pwd)"
else
    input_is_appimage=1
    extract_dir="$(mktemp -d)"
    if ! (cd "$extract_dir" && APPIMAGE_EXTRACT_AND_RUN=1 "$target" --appimage-extract >/dev/null 2>&1); then
        die "could not extract $target" 1
    fi
    appdir="$extract_dir/squashfs-root"
    [ -d "$appdir" ] || die "extraction produced no squashfs-root" 1
fi

lib_dir="$appdir/usr/lib"
present=0
for lib in "${libs[@]}"; do
    if [ -e "$lib_dir/$lib" ] || compgen -G "$lib_dir/$lib.so*" >/dev/null; then
        present=$((present + 1))
        printf 'bundled-library %s\n' "$lib"
    fi
done

if [ "$remove_libs" -eq 0 ]; then
    printf 'fix-appimage: no libraries removed (default); %s of the listed libraries are bundled\n' "$present"
    exit 0
fi

if ! command -v appimagetool >/dev/null; then
    if [ "$input_is_appimage" -eq 1 ]; then
        die "--remove-bundled-libs on an AppImage needs appimagetool in PATH" 127
    fi
fi

removed=0
for lib in "${libs[@]}"; do
    for candidate in "$lib_dir/$lib"*; do
        if [ -e "$candidate" ]; then
            rm -f "$candidate"
            removed=$((removed + 1))
            printf 'removed-library %s\n' "$(basename "$candidate")"
        fi
    done
done

if [ "$input_is_appimage" -eq 1 ]; then
    image="$(cd "$(dirname "$target")" && pwd)/$(basename "$target")"
    repacked="$image.fixed"
    rm -f "$repacked"
    if ! APPIMAGE_EXTRACT_AND_RUN=1 appimagetool "$appdir" "$repacked" >/dev/null 2>&1; then
        rm -f "$repacked"
        die "appimagetool failed to repack the AppImage" 1
    fi
    mv "$repacked" "$image"
    printf 'repacked %s\n' "$image"
fi

printf 'fix-appimage: removed %s bundled libraries\n' "$removed"
