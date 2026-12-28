#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

command -v python3 >/dev/null || { echo "third-party-notices: python3 not found" >&2; exit 127; }
command -v cargo >/dev/null || { echo "third-party-notices: cargo not found" >&2; exit 127; }

exec python3 - "$ROOT" <<'PYEOF'
import glob
import json
import os
import re
import subprocess
import sys
from pathlib import Path

root = Path(sys.argv[1])


def fail(message):
    print(f"third-party-notices: {message}", file=sys.stderr)
    raise SystemExit(1)


try:
    import tomllib
except ModuleNotFoundError:
    fail("python3 >= 3.11 is required (tomllib not found)")


def run(args, cwd):
    proc = subprocess.run(args, cwd=cwd, capture_output=True, text=True)
    if proc.returncode != 0:
        fail(f"command failed: {' '.join(args)}\n{proc.stderr.strip()}")
    return proc.stdout


config_path = root / "about.toml"
if not config_path.is_file():
    fail("about.toml not found at repository root")
config = tomllib.loads(config_path.read_text(encoding="utf-8"))
allow = set(config.get("licenses", {}).get("allow", []))
if not allow:
    fail("about.toml has no licenses.allow list")


def tokenize(expr):
    tokens = re.findall(r"\(|\)|/|[A-Za-z0-9.:+-]+", expr)
    return tokens


class Parser:
    def __init__(self, tokens):
        self.tokens = tokens
        self.pos = 0

    def peek(self):
        if self.pos < len(self.tokens):
            return self.tokens[self.pos]
        return None

    def take(self):
        token = self.peek()
        self.pos += 1
        return token

    def parse(self):
        value = self.parse_or()
        if self.pos != len(self.tokens):
            raise ValueError("trailing tokens")
        return value

    def parse_or(self):
        value = self.parse_and()
        while self.peek() in ("OR", "/"):
            self.take()
            value = self.parse_and() or value
        return value

    def parse_and(self):
        value = self.parse_atom()
        while self.peek() == "AND":
            self.take()
            value = self.parse_atom() and value
        return value

    def parse_atom(self):
        token = self.take()
        if token is None:
            raise ValueError("unexpected end of expression")
        if token == "(":
            value = self.parse_or()
            if self.take() != ")":
                raise ValueError("missing closing parenthesis")
            return value
        if self.peek() == "WITH":
            self.take()
            self.take()
        return token in allow


def compatible(expr):
    if not expr:
        return False
    try:
        return Parser(tokenize(expr)).parse()
    except ValueError:
        return False


def clean(text):
    return re.sub(r"\s+", " ", str(text or "")).strip()


def version_key(text):
    return [int(part) if part.isdigit() else part for part in re.split(r"[.-]", text)]


incompatible = []

metadata_raw = run(["cargo", "metadata", "--locked", "--format-version", "1"], root)
metadata = json.loads(metadata_raw)
workspace_ids = set(metadata.get("workspace_members", []))
rust_packages = {}
for package in metadata.get("packages", []):
    if package.get("id") in workspace_ids:
        continue
    key = (package.get("name", ""), package.get("version", ""))
    license_expr = clean(package.get("license"))
    if not compatible(license_expr):
        incompatible.append(f"Rust crate {key[0]} {key[1]}: {license_expr or 'no license'}")
    rust_packages[key] = {
        "license": license_expr,
        "repository": clean(package.get("repository")),
    }

console = root / "console"
pnpm_dir = console / "node_modules" / ".pnpm"
if not pnpm_dir.is_dir():
    if not (console / "pnpm-lock.yaml").is_file():
        fail("console/pnpm-lock.yaml not found")
    proc = subprocess.run(
        ["pnpm", "install", "--frozen-lockfile", "--ignore-scripts"],
        cwd=console,
        capture_output=True,
        text=True,
    )
    if proc.returncode != 0:
        fail(f"pnpm install --frozen-lockfile failed\n{proc.stderr.strip()}")
    if not pnpm_dir.is_dir():
        fail("console/node_modules/.pnpm not found after pnpm install")


def node_license(raw):
    if isinstance(raw, dict):
        raw = raw.get("type")
    if isinstance(raw, list):
        parts = []
        for item in raw:
            if isinstance(item, dict):
                parts.append(str(item.get("type", "")))
            else:
                parts.append(str(item))
        raw = " OR ".join(part for part in parts if part)
    return clean(raw)


node_packages = {}
patterns = [
    str(pnpm_dir / "*" / "node_modules" / "*" / "package.json"),
    str(pnpm_dir / "*" / "node_modules" / "@*" / "*" / "package.json"),
]
found_paths = sorted({path for pattern in patterns for path in glob.glob(pattern)})
for path in found_paths:
    try:
        data = json.loads(Path(path).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        continue
    name = clean(data.get("name"))
    version = clean(data.get("version"))
    if not name or not version:
        continue
    license_expr = node_license(data.get("license"))
    repository = data.get("repository")
    if isinstance(repository, dict):
        repository = repository.get("url")
    repository = clean(repository).removeprefix("git+").removesuffix(".git")
    eval_expr = license_expr
    if license_expr.startswith("SEE LICENSE IN"):
        eval_expr = "AGPL-3.0-only"
    if not compatible(eval_expr):
        incompatible.append(f"npm package {name}@{version}: {license_expr or 'no license'}")
    node_packages[(name, version)] = {"license": license_expr, "repository": repository}

skip_dirs = {".git", "node_modules", "target", "dist", ".pnpm"}
font_groups = {}
font_exts = {".woff2", ".woff", ".ttf", ".otf"}
for dirpath, dirnames, filenames in os.walk(root):
    dirnames[:] = sorted(name for name in dirnames if name not in skip_dirs)
    for filename in sorted(filenames):
        if Path(filename).suffix.lower() in font_exts:
            folder = Path(dirpath).relative_to(root)
            font_groups.setdefault(str(folder), []).append(filename)
for folder in font_groups:
    font_groups[folder].sort()

ort_version = None
ort_sys_version = None
for package in metadata.get("packages", []):
    if package.get("name") == "ort":
        ort_version = package.get("version")
    if package.get("name") == "ort-sys":
        ort_sys_version = package.get("version")
if not ort_version or not ort_sys_version:
    fail("ort or ort-sys not found in Cargo.lock metadata")


def find_dist_tsv():
    cargo_home = os.environ.get("CARGO_HOME") or str(Path.home() / ".cargo")
    pattern = str(Path(cargo_home) / "registry" / "src" / "*" / f"ort-sys-{ort_sys_version}" / "build" / "download" / "dist.tsv")
    matches = sorted(glob.glob(pattern))
    if matches:
        return Path(matches[0])
    return None


dist_tsv = find_dist_tsv()
if dist_tsv is None:
    run(["cargo", "fetch", "--locked"], root)
    dist_tsv = find_dist_tsv()
if dist_tsv is None:
    fail(f"ort-sys {ort_sys_version} dist.tsv not found; run cargo fetch --locked first")

dist_text = dist_tsv.read_text(encoding="utf-8")
version_match = re.search(r"ms@([0-9]+\.[0-9]+\.[0-9]+)", dist_text)
onnx_version = version_match.group(1) if version_match else "unknown"
onnx_rows = []
for line in dist_text.splitlines():
    parts = line.split("\t")
    if len(parts) == 4 and parts[1] == "none" and parts[0] in (
        "x86_64-unknown-linux-gnu",
        "aarch64-unknown-linux-gnu",
    ):
        onnx_rows.append((parts[0], parts[2], parts[3]))
onnx_rows.sort()

installation = (root / "crates" / "poph-rag" / "src" / "installation.rs").read_text(encoding="utf-8")
embedder = (root / "crates" / "poph-rag" / "src" / "embedder.rs").read_text(encoding="utf-8")


def const_value(text, name):
    match = re.search(rf"{name}.*?=\s*\"([^\"]+)\"", text, re.S)
    return match.group(1) if match else ""


model_name = const_value(embedder, "MODEL_NAME")
model_file = const_value(installation, "MODEL_FILE")
model_url = const_value(installation, "MODEL_URL")
model_sha = const_value(installation, "MODEL_SHA256")
tokenizer_file = const_value(installation, "TOKENIZER_FILE")
tokenizer_url = const_value(installation, "TOKENIZER_URL")
tokenizer_sha = const_value(installation, "TOKENIZER_SHA256")
if not compatible("Apache-2.0"):
    incompatible.append("embedding model: Apache-2.0 not in allow list")
if not compatible("MIT"):
    incompatible.append("ONNX Runtime: MIT not in allow list")
document_font_folder = "crates/poph-files/assets"
for folder in font_groups:
    if "IBMPlex" not in folder and folder != document_font_folder:
        incompatible.append(f"font folder {folder}: license not recognized")
if document_font_folder in font_groups and not (root / document_font_folder / "OFL.txt").is_file():
    incompatible.append(f"font folder {document_font_folder}: OFL.txt license file not found")

if incompatible:
    for item in sorted(incompatible):
        print(f"third-party-notices: license not compatible with the allow list: {item}", file=sys.stderr)
    raise SystemExit(1)

lines = []
lines.append("# Third-Party Notices")
lines.append("")
lines.append("This project is distributed under the GNU Affero General Public License v3.0 or later (AGPL-3.0-or-later).")
lines.append("This file lists the third-party components it uses, with their licenses. It is generated by")
lines.append("`scripts/third-party-notices.sh` from `Cargo.lock`, `console/pnpm-lock.yaml`, the files in this")
lines.append("repository, and `about.toml`. Do not edit by hand: run the script again after any dependency change.")
lines.append("")
lines.append("Compatibility rule: every component below must satisfy the allow list in `about.toml` (mirroring")
lines.append("`deny.toml`). A license expression is accepted when at least one of its `OR` alternatives is allowed")
lines.append("and every `AND` part is allowed. The script exits with an error and writes nothing when a component")
lines.append("has no allowed alternative.")
lines.append("")
lines.append(f"Rust crates (excluding this workspace's own crates): {len(rust_packages)}")
lines.append("")
for name, version in sorted(rust_packages, key=lambda key: (key[0].lower(), version_key(key[1]), key[0])):
    info = rust_packages[(name, version)]
    entry = f"- `{name}` {version} — {info['license']}"
    if info["repository"]:
        entry += f" — {info['repository']}"
    lines.append(entry)
lines.append("")
lines.append(f"Console npm packages (direct and transitive, from `console/pnpm-lock.yaml`): {len(node_packages)}")
lines.append("")
for name, version in sorted(node_packages, key=lambda key: (key[0].lower(), version_key(key[1]), key[0])):
    info = node_packages[(name, version)]
    entry = f"- `{name}` {version} — {info['license'] or 'no license stated'}"
    if info["repository"]:
        entry += f" — {info['repository']}"
    lines.append(entry)
lines.append("")
lines.append("## ONNX Runtime")
lines.append("")
lines.append(f"- Rust crates: `ort` {ort_version}, `ort-sys` {ort_sys_version} (see the Rust list above)")
lines.append(f"- Bundled runtime: ONNX Runtime {onnx_version}, downloaded at build time by `ort-sys` (`download-binaries`) and statically linked")
lines.append("- License: MIT")
lines.append("- Source: https://github.com/microsoft/onnxruntime")
for target, url, sha in onnx_rows:
    lines.append(f"- {target} (`none` feature set): {url} (sha256 `{sha}`)")
lines.append("")
lines.append("## Embedded fonts")
lines.append("")
lines.append("- IBM Plex Sans and IBM Plex Mono, by IBM Corp. — SIL Open Font License 1.1 (OFL-1.1)")
lines.append("- License text: https://openfontlicense.org")
for folder in sorted(font_groups):
    lines.append(f"- `{folder}/`: {', '.join(font_groups[folder])}")
if document_font_folder in font_groups:
    lines.append(f"- `{document_font_folder}/IBMPlexSans-Regular.ttf` is subset and embedded in filled PDF documents; full license text in `{document_font_folder}/OFL.txt`")
lines.append("")
lines.append("## Embedding model")
lines.append("")
lines.append(f"- Model: `{model_name}` (multilingual MiniLM, int8 ONNX), installed on demand by `poph model install`")
lines.append("- License: Apache-2.0")
lines.append(f"- `{model_file}`: {model_url} (sha256 `{model_sha}`)")
lines.append(f"- `{tokenizer_file}`: {tokenizer_url} (sha256 `{tokenizer_sha}`)")
lines.append("")
lines.append("## License texts")
lines.append("")
lines.append("- AGPL-3.0: https://www.gnu.org/licenses/agpl-3.0.html")
lines.append("- Apache-2.0: https://www.apache.org/licenses/LICENSE-2.0")
lines.append("- MIT: https://opensource.org/license/mit")
lines.append("- BSD-2-Clause and BSD-3-Clause: https://opensource.org/license/bsd-2-clause and https://opensource.org/license/bsd-3-clause")
lines.append("- ISC: https://opensource.org/license/isc-license-text")
lines.append("- Zlib: https://opensource.org/license/zlib")
lines.append("- Unicode-3.0: https://www.unicode.org/licenses/license.txt")
lines.append("- CC0-1.0: https://creativecommons.org/publicdomain/zero/1.0/")
lines.append("- CC-BY-4.0: https://creativecommons.org/licenses/by/4.0/")
lines.append("- CDLA-Permissive-2.0: https://cdla.io/permissive-2-0/")
lines.append("- SIL Open Font License 1.1: https://openfontlicense.org")
lines.append("- Python-2.0: https://docs.python.org/3/license.html")
lines.append("")

output = root / "THIRD_PARTY_NOTICES.md"
temporary = output.with_suffix(".md.tmp")
temporary.write_text("\n".join(lines), encoding="utf-8")
temporary.replace(output)
print(f"third-party-notices: wrote {output.name} ({len(rust_packages)} Rust crates, {len(node_packages)} npm packages)")
PYEOF
