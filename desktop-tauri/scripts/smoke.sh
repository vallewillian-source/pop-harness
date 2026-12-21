#!/usr/bin/env bash
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: smoke.sh --poph <binary> [--server-bin <dir>] [--app <unpacked dir>] [--out <dir>] [--only <ids>] [--keep]

Runs the Tauri smoke suite (TSK-01..TSK-19) against a disposable token-mode
poph server, a fake LLM, a fake opener and the fake notifier. The suite is
local only and is not part of CI.

Options:
  --poph <binary>   Console-enabled poph binary used as a disposable server
                    (required, read-only use).
  --server-bin <dir>
                    Directory holding poph and poph-extractor for the local
                    server of the unpacked app (default: the directory of
                    --poph).
  --app <dir>       Unpacked app directory from build.sh --dir (default:
                    built into a fresh temporary directory).
  --out <dir>       Output directory for results.json, screenshots and logs
                    (default: desktop-tauri/smoke/.output).
  --only <ids>      Comma-separated TSK ids to run (diagnostic partial run;
                    skips the complete results check).
  --keep            Keep the temporary directory after a successful run.
  -h, --help        Show this help.

The disposable server keeps config, data, keys and logs in a fresh temporary
directory and stops on exit. Paths under ~/.cache/poph-local-stack and
~/.config/poph-local-stack are refused for outputs and temporary data; the
poph binary itself may be executed from there read-only. tauri-driver is
installed with cargo into the cache directory when missing. When xvfb-run is
available the suite runs under Xvfb with GDK_BACKEND=x11.
EOF
}

die() {
    printf 'error: %s\n' "$1" >&2
    exit "${2:-2}"
}

export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"

desktop_tauri="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
repo_root="$(cd "$desktop_tauri/.." && pwd)"
desktop="$repo_root/desktop"

poph_arg=""
server_bin_arg=""
app_arg=""
out_arg=""
only_arg=""
keep=0

while [ "$#" -gt 0 ]; do
    case "$1" in
        --poph)
            [ "$#" -ge 2 ] || die "--poph requires a binary path"
            poph_arg="$2"
            shift 2
            ;;
        --server-bin)
            [ "$#" -ge 2 ] || die "--server-bin requires a directory"
            server_bin_arg="$2"
            shift 2
            ;;
        --app)
            [ "$#" -ge 2 ] || die "--app requires an unpacked app directory"
            app_arg="$2"
            shift 2
            ;;
        --out)
            [ "$#" -ge 2 ] || die "--out requires a directory"
            out_arg="$2"
            shift 2
            ;;
        --only)
            [ "$#" -ge 2 ] || die "--only requires a comma-separated id list"
            only_arg="$2"
            shift 2
            ;;
        --keep)
            keep=1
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

[ -n "$poph_arg" ] || { usage >&2; die "--poph <binary> is required"; }
command -v node >/dev/null 2>&1 || die "node not found in PATH" 127

absolute_path() {
    case "$1" in
        /*) printf '%s\n' "$1" ;;
        *) printf '%s/%s\n' "$(pwd)" "$1" ;;
    esac
}

poph="$(absolute_path "$poph_arg")"
[ -f "$poph" ] && [ -x "$poph" ] || die "poph binary not found or not executable: $poph"
if [ -n "$server_bin_arg" ]; then
    server_bin_dir="$(absolute_path "$server_bin_arg")"
    [ -d "$server_bin_dir" ] || die "server-bin directory not found: $server_bin_dir"
else
    server_bin_dir="$(dirname "$poph")"
fi
[ -x "$server_bin_dir/poph" ] || die "poph binary not found in server-bin directory: $server_bin_dir"
[ -x "$server_bin_dir/poph-extractor" ] || die "poph-extractor not found in server-bin directory: $server_bin_dir"

out="$(absolute_path "${out_arg:-$desktop_tauri/smoke/.output}")"
control="$desktop/smoke/harness/poph.mjs"
[ -f "$control" ] || die "smoke helper not found: $control" 1
node "$control" check-path "$out" "output directory"

tmp_base="${TMPDIR:-/tmp}"
node "$control" check-path "$tmp_base" "temporary directory"
mkdir -p "$out"

native_driver="${POPH_WEBKIT_WEBDRIVER:-}"
if [ -z "$native_driver" ]; then
    if [ -x /usr/bin/WebKitWebDriver ]; then
        native_driver="/usr/bin/WebKitWebDriver"
    else
        native_driver="$(command -v WebKitWebDriver || true)"
    fi
fi
[ -n "$native_driver" ] && [ -x "$native_driver" ] || die "WebKitWebDriver not found; install webkit2gtk4.1-webdriver" 127

driver_cache="${POPH_TAURI_DRIVER_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/pop-tauri}"
driver="$driver_cache/bin/tauri-driver"
if [ ! -x "$driver" ]; then
    command -v cargo >/dev/null 2>&1 || die "tauri-driver is missing and cargo was not found in PATH" 127
    printf 'installing tauri-driver 2.2.0 into %s\n' "$driver_cache"
    cargo install tauri-driver --version 2.2.0 --locked --root "$driver_cache"
fi
[ -x "$driver" ] || die "tauri-driver not found at $driver" 127

root="$(mktemp -d "${tmp_base%/}/poph-tauri-smoke.XXXXXX")"
cleanup() {
    local rc=$?
    trap - EXIT
    set +e
    if [ -n "${node_pid:-}" ] && kill -0 "$node_pid" 2>/dev/null; then
        kill "$node_pid" 2>/dev/null || true
    fi
    if [ -f "$root/poph/state.json" ]; then
        node "$control" stop --state "$root/poph/state.json" >/dev/null 2>&1
    fi
    if [ "$rc" -eq 0 ] && [ "$keep" -eq 0 ]; then
        rm -rf "$root"
    else
        printf 'smoke temporary directory kept: %s\n' "$root" >&2
    fi
    exit "$rc"
}
trap cleanup EXIT

app_dir=""
if [ -n "$app_arg" ]; then
    app_dir="$(absolute_path "$app_arg")"
    [ -d "$app_dir" ] || die "unpacked app directory not found: $app_dir"
else
    app_dir="$root/app"
    mkdir -p "$app_dir"
    printf 'building unpacked app with build.sh --dir\n'
    set +e
    (
        export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$desktop_tauri/target}"
        export CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-0}"
        export CARGO_PROFILE_TEST_DEBUG="${CARGO_PROFILE_TEST_DEBUG:-0}"
        bash "$desktop_tauri/scripts/build.sh" --product "$desktop/products/pop-harness" --server-bin "$server_bin_dir" --dir --output "$app_dir"
    ) >"$out/build.log" 2>&1
    build_rc=$?
    set -e
    if [ "$build_rc" -ne 0 ]; then
        tail -n 60 "$out/build.log" >&2
        die "app build failed; see $out/build.log" "$build_rc"
    fi
    printf 'app built: %s\n' "$app_dir"
fi
app_bin="$app_dir/pop-harness-tauri"
[ -x "$app_bin" ] || die "unpacked app executable not found: $app_bin"

server_bin_for_run="$server_bin_dir"
if [ -x "$app_dir/resources/server/poph" ] && [ -x "$app_dir/resources/server/poph-extractor" ]; then
    server_bin_for_run="$app_dir/resources/server"
fi

runner=(
    node "$desktop_tauri/smoke/run.mjs"
    --root "$root"
    --out "$out"
    --app-dir "$app_dir"
    --app-bin "$app_bin"
    --poph "$poph"
    --server-bin "$server_bin_for_run"
    --poph-control "$control"
    --desktop-dir "$desktop"
    --repo-root "$repo_root"
    --tauri-driver "$driver"
    --native-driver "$native_driver"
)
if [ -n "$only_arg" ]; then
    runner+=(--only "$only_arg")
fi
if [ "$keep" -eq 1 ]; then
    runner+=(--keep)
fi

set +e
if command -v xvfb-run >/dev/null 2>&1; then
    xvfb-run -a -s "-screen 0 1600x1000x24" env GDK_BACKEND=x11 "${runner[@]}" &
    node_pid=$!
    wait "$node_pid"
    run_rc=$?
else
    GDK_BACKEND=x11 "${runner[@]}" &
    node_pid=$!
    wait "$node_pid"
    run_rc=$?
fi
node_pid=""
if [ -z "$only_arg" ] && [ -f "$out/results.json" ]; then
    node "$desktop_tauri/smoke/check-results.mjs" "$out/results.json"
    check_rc=$?
else
    check_rc=$run_rc
fi
set -e
if [ "$check_rc" -ne 0 ]; then
    printf 'error: smoke failed (runner exit %s, check exit %s)\n' "$run_rc" "$check_rc" >&2
    exit "$check_rc"
fi
if [ "$run_rc" -ne 0 ]; then
    printf 'error: smoke runner exited with %s\n' "$run_rc" >&2
    exit "$run_rc"
fi
printf 'smoke: OK (%s)\n' "$out/results.json"
