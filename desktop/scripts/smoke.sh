#!/usr/bin/env bash
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: smoke.sh --poph <binary> [--server-bin <dir>] [--app <unpacked dir>] [--out <dir>]

Runs the local Electron smoke suite (DSK-01..DSK-19) against a disposable
token-mode poph server.

Options:
  --poph <binary>   poph binary used as a disposable server (required, read-only use).
  --server-bin <dir>
                    Directory holding poph and poph-extractor for the app
                    build (default: the directory of --poph).
  --app <dir>       Unpacked app directory from build.sh --dir (default: built
                    into a fresh temporary output directory).
  --out <dir>       Output directory for results.json, screenshots and logs
                    (default: desktop/smoke/.output).
  -h, --help        Show this help.

The disposable server keeps config, data, keys and logs in a fresh temporary
directory and stops on exit. Paths under ~/.cache/poph-local-stack and
~/.config/poph-local-stack are refused for outputs and temporary data; the poph
binary itself may be executed from there read-only. A fake xdg-open/open is
prepended to PATH so external links only record their target.
EOF
}

die() {
    printf 'error: %s\n' "$1" >&2
    exit "${2:-2}"
}

desktop="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
poph_arg=""
server_bin_arg=""
app_arg=""
out_arg=""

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
server_bin_dir="$(dirname "$poph")"
if [ -n "$server_bin_arg" ]; then
    server_bin_dir="$(absolute_path "$server_bin_arg")"
    [ -d "$server_bin_dir" ] || die "server-bin directory not found: $server_bin_dir"
    [ -x "$server_bin_dir/poph" ] || [ -x "$server_bin_dir/poph.exe" ] || die "poph binary not found in server-bin directory: $server_bin_dir"
fi
out="$(absolute_path "${out_arg:-$desktop/smoke/.output}")"
control="$desktop/smoke/harness/poph.mjs"
[ -f "$control" ] || die "smoke helper not found: $control" 1
node "$control" check-path "$out" "output directory"
app_dir=""
if [ -n "$app_arg" ]; then
    app_dir="$(absolute_path "$app_arg")"
    [ -d "$app_dir" ] || die "unpacked app directory not found: $app_dir"
    [ -f "$app_dir/resources/app.asar" ] || die "resources/app.asar not found in $app_dir"
fi

[ -f "$desktop/node_modules/@playwright/test/package.json" ] || die "desktop dependencies are missing; run: pnpm --dir desktop install --frozen-lockfile" 1
playwright="$desktop/node_modules/.bin/playwright"
[ -x "$playwright" ] || die "playwright CLI not found at $playwright" 1
fuses_cli="$desktop/node_modules/.bin/electron-fuses"
[ -x "$fuses_cli" ] || die "electron-fuses CLI not found at $fuses_cli" 1
[ -x "$desktop/smoke/fake-opener.sh" ] || die "fake opener is not executable: $desktop/smoke/fake-opener.sh" 1

tmp_base="${TMPDIR:-/tmp}"
node "$control" check-path "$tmp_base" "temporary directory"
root="$(mktemp -d "${tmp_base%/}/poph-desktop-smoke.XXXXXX")"
state_file=""
cleanup() {
    local rc=$?
    trap - EXIT
    set +e
    if [ -n "$state_file" ] && [ -f "$state_file" ]; then
        node "$control" stop --state "$state_file" >/dev/null 2>&1
    fi
    pkill -f "$root/serverdata" >/dev/null 2>&1 || true
    if [ "$rc" -eq 0 ]; then
        rm -rf "$root"
    else
        printf 'smoke temporary directory kept: %s\n' "$root" >&2
    fi
    exit "$rc"
}
trap cleanup EXIT

if [ -z "$app_dir" ]; then
    unpacked_out="$root/build-prompt"
    mkdir -p "$unpacked_out"
    if [ ! -f "$server_bin_dir/poph-extractor" ] && [ ! -f "$server_bin_dir/poph-extractor.exe" ]; then
        die "poph-extractor was not found next to the poph binary: $server_bin_dir" 1
    fi
    bash "$desktop/scripts/build.sh" --product "$desktop/products/pop-harness" --linux --dir --server-bin "$server_bin_dir" --output "$unpacked_out"
    app_dir="$unpacked_out/linux-unpacked"
fi
app_asar="$app_dir/resources/app.asar"
[ -f "$app_asar" ] || die "resources/app.asar not found in $app_dir" 1
executable_name="$(node -e 'const fs=require("node:fs");process.stdout.write(JSON.parse(fs.readFileSync(process.argv[1],"utf8")).executableName)' "$desktop/products/pop-harness/product.json")"
packaged_app="$app_dir/$executable_name"
[ -x "$packaged_app" ] || die "packaged app executable not found: $packaged_app" 1
mkdir -p "$out"
"$fuses_cli" read --app "$packaged_app" > "$out/fuses.txt"
cat "$out/fuses.txt"

mkdir -p "$root/tmp" "$root/userdata" "$root/serverdata" "$root/fake-bin"
ln -sf "$desktop/smoke/fake-opener.sh" "$root/fake-bin/xdg-open"
ln -sf "$desktop/smoke/fake-opener.sh" "$root/fake-bin/open"

start_summary="$(node "$control" start --binary "$poph" --root "$root" --out "$out")"
state_file="$(node -e 'process.stdout.write(JSON.parse(process.argv[1]).stateFile)' "$start_summary")"
base_url="$(node -e 'process.stdout.write(JSON.parse(process.argv[1]).baseUrl)' "$start_summary")"

fixed_profile="$root/fixed-profile"
cp -R "$desktop/products/test-fixed" "$fixed_profile"
node -e 'const fs=require("node:fs");const file=process.argv[1];const profile=JSON.parse(fs.readFileSync(file,"utf8"));profile.server.url=process.argv[2];fs.writeFileSync(file,JSON.stringify(profile,null,2)+"\n")' "$fixed_profile/product.json" "$base_url"
node "$desktop/scripts/product-check.mjs" "$fixed_profile"

prompt_profile="$root/prompt-profile"
cp -R "$desktop/products/pop-harness" "$prompt_profile"
node -e 'const fs=require("node:fs");const file=process.argv[1];const profile=JSON.parse(fs.readFileSync(file,"utf8"));if(profile.server&&profile.server.mode==="prompt"){delete profile.server.local;}fs.writeFileSync(file,JSON.stringify(profile,null,2)+"\n")' "$prompt_profile/product.json"
node "$desktop/scripts/product-check.mjs" "$prompt_profile"

local_profile="$root/local-profile"
cp -R "$desktop/products/pop-harness" "$local_profile"
node "$desktop/scripts/product-check.mjs" "$local_profile"

export POPH_SMOKE_DESKTOP="$desktop"
export POPH_SMOKE_APP_ASAR="$app_asar"
export POPH_SMOKE_PROMPT_PROFILE="$prompt_profile"
export POPH_SMOKE_LOCAL_PROFILE="$local_profile"
export POPH_SMOKE_FIXED_PROFILE="$fixed_profile"
export POPH_SMOKE_STATE="$state_file"
export POPH_SMOKE_SERVER_URL="$base_url"
export POPH_SMOKE_OUT="$out"
export POPH_SMOKE_USERDATA_ROOT="$root/userdata"
export POPH_SMOKE_SERVERDATA_ROOT="$root/serverdata"
export POPH_SMOKE_TEMP_ROOT="$root"
export POPH_SMOKE_OPEN_LOG="$root/open.log"
export POPH_SMOKE_FAKE_BIN="$root/fake-bin"
export POPH_SMOKE_PLAYWRIGHT_OUT="$root/playwright-results"
export POPH_SMOKE_BINARY="$poph"
export POPH_SMOKE_SERVER_BIN="$server_bin_dir"
export DISPLAY="${DISPLAY:-:0}"
export PATH="$root/fake-bin:$PATH"
export TMPDIR="$root/tmp"

mkdir -p "$out"
set +e
(
    cd "$desktop"
    "$playwright" test --config "$desktop/smoke/playwright.config.ts"
)
playwright_rc=$?
set -e

if [ -f "$root/open.log" ]; then
    cp "$root/open.log" "$out/opener.log"
fi

results="$out/results.json"
if [ ! -f "$results" ]; then
    printf 'error: results.json was not written (playwright exit %s)\n' "$playwright_rc" >&2
    exit 1
fi
set +e
node "$desktop/smoke/harness/check-results.mjs" "$results"
check_rc=$?
set -e
if [ "$check_rc" -ne 0 ]; then
    exit "$check_rc"
fi
if [ "$playwright_rc" -ne 0 ]; then
    printf 'error: playwright exited with %s\n' "$playwright_rc" >&2
    exit "$playwright_rc"
fi
printf 'smoke: OK (%s)\n' "$results"
