#!/usr/bin/env bash
set -uo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT" || exit 2
export PATH="$HOME/.cargo/bin:$PATH"

if [ "$#" -lt 1 ] || [ "$#" -gt 2 ] || [ ! -f "$1" ]; then
    echo "affected-crates: usage: affected-crates.sh <changed-files-file> [--lib-only]" >&2
    exit 2
fi
changes_file="$1"
lib_only=0
if [ "$#" -eq 2 ]; then
    if [ "$2" != "--lib-only" ]; then
        echo "affected-crates: usage: affected-crates.sh <changed-files-file> [--lib-only]" >&2
        exit 2
    fi
    lib_only=1
fi

python3 - "$changes_file" "$lib_only" <<'PYEOF'
import json
import os
import subprocess
import sys

with open(sys.argv[1]) as handle:
    changed = [line.strip() for line in handle.read().splitlines() if line.strip()]
if not changed:
    sys.exit(0)

FULL = "FULL"
FULL_BASENAMES = {
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain",
    "rust-toolchain.toml",
    "rustfmt.toml",
    "clippy.toml",
    ".clippy.toml",
    "deny.toml",
}
FULL_PREFIXES = (".cargo/", ".config/")
NO_CRATE_PREFIXES = ("console/", "mobile/", ".github/")
NO_RUST_SCRIPTS = {
    "scripts/affected-crates.sh",
    "scripts/allow-comments.txt",
    "scripts/allow-names.txt",
    "scripts/check-comments.sh",
    "scripts/check_comments.py",
    "scripts/check-docs.py",
    "scripts/check-english.py",
    "scripts/check-english.sh",
    "scripts/check-names.sh",
    "scripts/check_names.py",
    "scripts/check-private-names.sh",
    "scripts/check_private_names.py",
    "scripts/affected-crates.sh",
    "scripts/ci-base.sh",
    "scripts/ci-changes.sh",
    "scripts/ci-fast.sh",
    "scripts/clean-cache.sh",
    "scripts/english-codemod.py",
    "scripts/english-names.py",
    "scripts/english-names.tsv",
    "scripts/glossary-map.txt",
    "scripts/glossary-terms.py",
    "scripts/pending-comment.txt",
    "scripts/pending-english.txt",
    "scripts/pending-names.txt",
    "scripts/rename.py",
    "scripts/rename.sh",
    "scripts/rename_ts.mjs",
    "scripts/strip-comments.py",
}
NO_RUST_SCRIPT_PREFIXES = ("scripts/tests/", "scripts/release/")


def fail_safe():
    print(FULL)
    sys.exit(0)


direct_paths = []
for path in changed:
    if path.startswith("desktop/"):
        continue
    if os.path.basename(path) in FULL_BASENAMES:
        fail_safe()
    if path.startswith(FULL_PREFIXES):
        fail_safe()
    if path.startswith("scripts/"):
        if path in NO_RUST_SCRIPTS or path.startswith(NO_RUST_SCRIPT_PREFIXES):
            continue
        fail_safe()
    if path.startswith(NO_CRATE_PREFIXES):
        continue
    if path.endswith(".md"):
        continue
    if not path.startswith("crates/"):
        fail_safe()
    direct_paths.append(path)

if not direct_paths:
    sys.exit(0)

try:
    proc = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1"],
        capture_output=True,
        text=True,
        check=True,
    )
    meta = json.loads(proc.stdout)
except Exception:
    fail_safe()

root = meta["workspace_root"]
member_ids = set(meta["workspace_members"])
members = {}
names = set()
with_lib = set()
LIB_KINDS = {"lib", "proc-macro", "rlib", "staticlib", "cdylib", "dylib"}
for pkg in meta["packages"]:
    if pkg["id"] not in member_ids:
        continue
    names.add(pkg["name"])
    if any(kind in LIB_KINDS for target in pkg.get("targets", []) for kind in target.get("kind", [])):
        with_lib.add(pkg["name"])
    manifest_dir = os.path.dirname(pkg["manifest_path"])
    members[os.path.relpath(manifest_dir, root)] = pkg["name"]

reverse = {name: set() for name in names}
for pkg in meta["packages"]:
    if pkg["id"] not in member_ids:
        continue
    for dep in pkg.get("dependencies", []):
        target = dep.get("name")
        if target in reverse:
            reverse[target].add(pkg["name"])

member_dirs = sorted(members, key=len, reverse=True)
direct = set()
for path in direct_paths:
    matched = None
    for member_dir in member_dirs:
        if path == member_dir or path.startswith(member_dir + "/"):
            matched = members[member_dir]
            break
    if matched is None:
        fail_safe()
    direct.add(matched)

affected = set(direct)
stack = list(direct)
while stack:
    current = stack.pop()
    for dependent in reverse.get(current, ()):
        if dependent not in affected:
            affected.add(dependent)
            stack.append(dependent)

if sys.argv[2] == "1":
    affected &= with_lib

print("\n".join(sorted(affected)))
PYEOF
