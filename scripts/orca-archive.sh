#!/usr/bin/env bash
set -euo pipefail

die()  { printf 'error: %s\n' "$*" >&2; exit 1; }
info() { printf '>> %s\n' "$*"; }
ok()   { printf '   ok: %s\n' "$*"; }
warn() { printf '   warn: %s\n' "$*"; }

phys() { ( cd "$1" 2>/dev/null && pwd -P ) || printf '%s' "$1"; }

is_path_in_use() {
  local target="$1"
  local pids
  pids="$(pgrep -f -- "$target" 2>/dev/null || true)"
  [ -n "$pids" ] || return 1
  local pid
  for pid in $pids; do
    [ "$pid" = "$$" ] && continue
    [ "$pid" = "$BASHPID" ] && continue
    return 0
  done
  return 1
}

remove_target_dir() {
  local dir="$1"
  [ -d "$dir" ] || return 0
  if is_path_in_use "$dir"; then
    warn "active build detected using $dir; keeping cache"
    return 0
  fi
  local size
  size="$(du -sh "$dir" 2>/dev/null | cut -f1 || echo '?')"
  info "removing isolated worktree target directory: $dir ($size)"
  rm -rf -- "$dir"
  ok "removed ($size freed)"
}

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd -P)"
if [ "$#" -ge 1 ]; then
  WT_ROOT="$(git -C "$1" rev-parse --show-toplevel 2>/dev/null || true)"
  [ -n "$WT_ROOT" ] || WT_ROOT="$1"
else
  PWD_TOP="$(git rev-parse --show-toplevel 2>/dev/null || true)"
  if [ -n "$PWD_TOP" ]; then
    WT_ROOT="$PWD_TOP"
  else
    WT_ROOT="$(git -C "$SCRIPT_DIR/.." rev-parse --show-toplevel 2>/dev/null || true)"
  fi
fi
[ -n "$WT_ROOT" ] || die "could not determine worktree root directory"
WT_ROOT="$(phys "$WT_ROOT")"

wt_slug="$(basename "$WT_ROOT" | tr -cs '[:alnum:]._-' '-' | sed 's/^-//; s/-$//')"
[ -n "$wt_slug" ] || die "invalid worktree name"

CACHE_ROOT="${ORCA_WORKTREE_CACHE_ROOT:-${XDG_CACHE_HOME:-$HOME/.cache}/pa-build}"
CACHE_TARGET="$CACHE_ROOT/$wt_slug"
case "$CACHE_TARGET" in
  "$CACHE_ROOT"/?*) remove_target_dir "$CACHE_TARGET" ;;
  *) die "invalid cache target path: $CACHE_TARGET" ;;
esac

if [ -n "${CARGO_TARGET_DIR:-}" ]; then
  case "$CARGO_TARGET_DIR" in
    */"$wt_slug"|*/"wt-$wt_slug")
      remove_target_dir "$CARGO_TARGET_DIR"
      ;;
  esac
fi

if [ -d "$WT_ROOT/target" ]; then
  remove_target_dir "$WT_ROOT/target"
fi

ok "archive cleanup finished for worktree $wt_slug"
