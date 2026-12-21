#!/usr/bin/env bash
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: install-appimage.sh <AppImage> [--uninstall]

Installs a desktop app AppImage for the current user without sudo:
copies the AppImage to ~/Applications/<executableName>.AppImage, writes
<dataHome>/applications/<executableName>.desktop and installs 256x256
and 512x512 icons under <dataHome>/icons/hicolor/<size>/apps/, where
<dataHome> is $XDG_DATA_HOME or ~/.local/share when it is not set.

The executable name, display name, comment and categories come from the
.desktop entry embedded in the AppImage; the icons come from the image.

Options:
  --uninstall  Remove exactly the files installed for that product.
  -h, --help   Show this help.

The installer uses $HOME and $XDG_DATA_HOME and never touches other
files in ~/Applications, the data home or any other directory.
EOF
}

die() {
    printf 'error: %s\n' "$1" >&2
    exit "${2:-1}"
}

appimage=""
uninstall=0

while [ "$#" -gt 0 ]; do
    case "$1" in
        --uninstall)
            uninstall=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        -*)
            die "unknown argument: $1" 2
            ;;
        *)
            [ -z "$appimage" ] || die "only one AppImage may be given" 2
            appimage="$1"
            shift
            ;;
    esac
done

if [ -z "$appimage" ]; then
    usage >&2
    die "an AppImage path is required" 2
fi

[ -n "${HOME:-}" ] || die "HOME is not set" 1
data_home="${XDG_DATA_HOME:-$HOME/.local/share}"

extract_dir=""
cleanup() {
    if [ -n "$extract_dir" ]; then
        rm -rf "$extract_dir"
    fi
}
trap cleanup EXIT

entry_value() {
    local file="$1"
    local key="$2"
    local line
    local value=""
    local in_entry=0
    while IFS= read -r line || [ -n "$line" ]; do
        case "$line" in
            "[Desktop Entry]")
                in_entry=1
                continue
                ;;
            "["*"]")
                in_entry=0
                continue
                ;;
        esac
        if [ "$in_entry" -eq 1 ]; then
            case "$line" in
                "$key="*)
                    value="${line#"$key="}"
                    ;;
            esac
        fi
    done <"$file"
    printf '%s' "$value"
}

refresh_desktop_database() {
    if command -v update-desktop-database >/dev/null 2>&1 && [ -d "$desktop_dir" ]; then
        update-desktop-database "$desktop_dir" >/dev/null 2>&1 || true
    fi
}

refresh_icon_cache() {
    local theme_dir="$data_home/icons/hicolor"
    [ -d "$theme_dir" ] || return 0
    if command -v gtk-update-icon-cache >/dev/null 2>&1; then
        gtk-update-icon-cache -f -t "$theme_dir" >/dev/null 2>&1 || touch "$theme_dir" 2>/dev/null || true
    else
        touch "$theme_dir" 2>/dev/null || true
    fi
}

quote_exec() {
    local path="$1"
    case "$path" in
        *[!A-Za-z0-9/._+:@-]*)
            local escaped
            escaped="$(printf '%s' "$path" | sed 's/[\\"`$]/\\&/g')"
            printf '"%s"' "$escaped"
            ;;
        *)
            printf '%s' "$path"
            ;;
    esac
}

entry=""
squashfs=""
executable=""

if [ -f "$appimage" ]; then
    case "$appimage" in
        /*) ;;
        *) appimage="$(cd "$(dirname "$appimage")" && pwd)/$(basename "$appimage")" ;;
    esac
    [ -x "$appimage" ] || die "AppImage is not executable: $appimage" 1
    extract_dir="$(mktemp -d "${TMPDIR:-/tmp}/desktop-install.XXXXXX")"
    (cd "$extract_dir" && "$appimage" --appimage-extract >/dev/null) || die "could not extract $appimage" 1
    squashfs="$extract_dir/squashfs-root"
    [ -d "$squashfs" ] || die "extraction of $appimage did not produce squashfs-root" 1
    entry="$(find "$squashfs" -maxdepth 1 -name '*.desktop' -type f -print -quit)"
    if [ -z "$entry" ]; then
        entry="$(find "$squashfs" -name '*.desktop' -type f -print -quit)"
    fi
    [ -n "$entry" ] || die "no .desktop entry found in $appimage" 1
    executable="$(entry_value "$entry" StartupWMClass)"
    if [ -z "$executable" ]; then
        icon_hint="$(entry_value "$entry" Icon)"
        case "$icon_hint" in
            ''|*/*|*[!a-z0-9-]*) ;;
            *) executable="$icon_hint" ;;
        esac
    fi
    if [ -z "$executable" ]; then
        base="$(basename "$appimage")"
        executable="${base%.AppImage}"
    fi
else
    if [ "$uninstall" -ne 1 ]; then
        die "AppImage not found: $appimage" 1
    fi
    base="$(basename "$appimage")"
    executable="${base%.AppImage}"
fi

case "$executable" in
    ''|*[!a-z0-9-]*)
        die "could not determine a valid executable name from $appimage" 1
        ;;
esac

applications_dir="$HOME/Applications"
desktop_dir="$data_home/applications"
icons_256_dir="$data_home/icons/hicolor/256x256/apps"
icons_512_dir="$data_home/icons/hicolor/512x512/apps"
installed_appimage="$applications_dir/$executable.AppImage"
installed_entry="$desktop_dir/$executable.desktop"
installed_icon_256="$icons_256_dir/$executable.png"
installed_icon_512="$icons_512_dir/$executable.png"

if [ "$uninstall" -eq 1 ]; then
    rm -f "$installed_appimage" "$installed_entry" "$installed_icon_256" "$installed_icon_512"
    refresh_desktop_database
    refresh_icon_cache
    printf 'uninstalled %s\n' "$executable"
    exit 0
fi

icon_name="$(entry_value "$entry" Icon)"
if [ -z "$icon_name" ]; then
    icon_name="$executable"
fi
case "$icon_name" in
    */*) icon_name="$(basename "$icon_name")" ;;
esac
icon_name="${icon_name%.png}"

find_master_icon() {
    local name="$1"
    local candidate
    for candidate in \
        "$squashfs/usr/share/icons/hicolor/1024x1024/apps/$name.png" \
        "$squashfs/usr/share/icons/hicolor/512x512/apps/$name.png" \
        "$squashfs/usr/share/icons/hicolor/256x256/apps/$name.png" \
        "$squashfs/$name.png" \
        "$squashfs/.DirIcon" \
        "$squashfs/resources/icons/icon.png"; do
        if [ -f "$candidate" ]; then
            printf '%s\n' "$candidate"
            return 0
        fi
    done
    candidate="$(find "$squashfs" -name "$name.png" -print -quit 2>/dev/null || true)"
    if [ -n "$candidate" ] && [ -f "$candidate" ]; then
        printf '%s\n' "$candidate"
        return 0
    fi
    candidate="$(find "$squashfs/usr/share/icons" -name '*.png' -print -quit 2>/dev/null || true)"
    if [ -n "$candidate" ] && [ -f "$candidate" ]; then
        printf '%s\n' "$candidate"
        return 0
    fi
    return 1
}

master_icon="$(find_master_icon "$icon_name" || find_master_icon "$executable" || true)"
if [ -z "$master_icon" ]; then
    die "no icon found in $appimage" 1
fi

install_sized_icon() {
    local size="$1"
    local dest="$2"
    local exact
    for exact in \
        "$squashfs/usr/share/icons/hicolor/${size}x${size}/apps/$icon_name.png" \
        "$squashfs/usr/share/icons/hicolor/${size}x${size}/apps/$executable.png"; do
        if [ -f "$exact" ]; then
            cp "$exact" "$dest"
            return 0
        fi
    done
    if command -v magick >/dev/null 2>&1; then
        magick "$master_icon" -resize "${size}x${size}" "$dest"
    elif command -v convert >/dev/null 2>&1; then
        convert "$master_icon" -resize "${size}x${size}" "$dest"
    else
        cp "$master_icon" "$dest"
    fi
}

name="$(entry_value "$entry" Name)"
if [ -z "$name" ]; then
    name="$executable"
fi
comment="$(entry_value "$entry" Comment)"
categories="$(entry_value "$entry" Categories)"
exec_value="$(quote_exec "$installed_appimage") %U"

mkdir -p "$applications_dir" "$desktop_dir" "$icons_256_dir" "$icons_512_dir"
cp "$appimage" "$installed_appimage"
chmod 755 "$installed_appimage"
install_sized_icon 256 "$installed_icon_256"
install_sized_icon 512 "$installed_icon_512"

{
    printf '[Desktop Entry]\n'
    printf 'Type=Application\n'
    printf 'Name=%s\n' "$name"
    if [ -n "$comment" ]; then
        printf 'Comment=%s\n' "$comment"
    fi
    printf 'Exec=%s\n' "$exec_value"
    printf 'Icon=%s\n' "$executable"
    printf 'StartupWMClass=%s\n' "$executable"
    if [ -n "$categories" ]; then
        printf 'Categories=%s\n' "$categories"
    fi
    printf 'Terminal=false\n'
} >"$installed_entry"

refresh_desktop_database
refresh_icon_cache
printf 'installed %s at %s\n' "$name" "$installed_appimage"
