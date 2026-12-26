#!/usr/bin/env python3
"""Measures the identifier terms of the tree, extracts the published names and validates the glossary.

The measurement and the published inventory are the inputs of the name gate
(`scripts/check-names.sh`) and of the rename tools. `docs/reference/glossary.md` is an English domain
glossary written by hand: it has no translation table, and this script only checks that the
document defines the terms the domain uses.

Commands:

- `--measure [--top N]`: counts the identifier terms of the code and configuration files, ordered by
  frequency. It is the measurement the term dictionary of `scripts/glossary-map.txt` rests on.
- `--published`: extracts the published names (contract) by kind: binary, environment variable,
  metric, table, column, index, trigger, route, `operationId`, JSON field, CLI command and flag,
  `poph.toml` key, plugin protocol term and backup format key.
- `--validate`: checks that `docs/reference/glossary.md` states every domain term, with a definition, and that
  it carries no Portuguese translation table. It exits non zero on the first problem.

The string and comment reader is the one of `scripts/strip-comments.py` (imported, not copied): it
knows where a Rust raw string, a TypeScript template, a shell heredoc and a Python docstring starts
and ends. Only the space between one and the other is used to read an identifier — a string and a
comment never become a term.

Classification: a term is Portuguese when it is in `scripts/glossary-map.txt`. The map covers the
Portuguese terms measured with high frequency; `--measure --candidates` lists the measured terms that
are not in the map yet, for the next translation round. Nothing here invents a term: a map line
whose term does not appear in the tree fails the validation.

Measurement scope: only what the repository publishes. The scan uses `git ls-files --cached
--others --exclude-standard`, so a file that `.git/info/exclude` hides on this machine is out of the
count — without that, the table generated here differs from the one a clean clone validates. The
published name extraction follows the same scope: an environment variable cited only in an internal
document is not in the inventory. Without `git` available, the scan falls back to the whole working
tree.

In `design_assets/` only the utility scripts count: `design_assets/<asset>/scripts/**` is measured,
and captures, images and visual artefacts stay out. The rule is the one of `in_code_scope`, used by
the identifier gate and the renamer as well, so the three never disagree on scope.
"""

import argparse
import importlib.util
import json
import re
import sqlite3
import subprocess
import sys
import tomllib
import unicodedata
from collections import Counter, defaultdict
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MAPPING = ROOT / "scripts" / "glossary-map.txt"
GLOSSARY = ROOT / "docs" / "reference" / "glossary.md"
READER = ROOT / "scripts" / "strip-comments.py"

GLOSSARY_SECTION = "## Terms"
GLOSSARY_TERMS = (
    "Case",
    "Flow",
    "Flow revision",
    "Flow execution",
    "Turn",
    "Org",
    "Handoff",
    "Knowledge base",
    "Channel contact",
    "Org contact",
    "Saved name",
    "Personal line",
)
GLOSSARY_LEGACY_HEADER = "termo_pt"
GLOSSARY_LEGACY_MARKER = "glossario:tabela"

MIGRATIONS = ROOT / "crates" / "poph-store" / "migrations" / "harness"
CONTRACTS_BASE = ROOT / "tests" / "contracts" / "base"
DEFAULT_TOML = ROOT / "tests" / "contracts" / "base" / "config" / "default.toml"

DESIGN_ASSETS = "design_assets/"
DESIGN_ASSETS_SCRIPTS = re.compile(r"^design_assets/[^/]+/scripts/")

IDENT_START = set("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ_$")
JSX_OPENS_AFTER = set("(,=:[!&|?{};") | {"=>"}
KEY_AFTER = {"{", ",", ";"}
FUNCTION_GENERIC = re.compile(r"<\s*[A-Za-z_$][\w$]*\s*(?:,|extends\b)")


def _next_visible(source, index):
    while index < len(source) and source[index].isspace():
        index += 1
    return source[index] if index < len(source) else ""

PUBLISHED_TYPES = (
    "flow_language",
    "binary",
    "environment_variable",
    "metric",
    "table",
    "column",
    "index",
    "trigger",
    "route",
    "operation_id",
    "openapi_schema",
    "json_field",
    "cli_command",
    "cli_flag",
    "toml_key",
    "plugin_protocol",
    "backup",
)


def load_reader():
    spec = importlib.util.spec_from_file_location("strip_comments", READER)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


reader = load_reader()


def without_accent(text):
    decomposed = unicodedata.normalize("NFD", text)
    return "".join(char for char in decomposed if not unicodedata.combining(char))


def split_term(word):
    """Splits `snake_case`, `kebab-case` and `camelCase` into lowercase terms."""
    parts = []
    for block in re.split(r"(\d+)", word):
        if not block or block.isdigit():
            continue
        current = ""
        for char in block:
            if not (char.isalnum()):
                if current:
                    parts.append(current)
                current = ""
                continue
            if char.isupper() and current and current[-1].islower():
                parts.append(current)
                current = ""
            elif char.isupper() and len(current) > 1 and current[-1].isupper():
                parts.append(current[:-1])
                current = current[-1]
            current += char
        if current:
            parts.append(current)
    terms = []
    for part in parts:
        term = without_accent(part).lower()
        if len(term) >= 2 and term.isalpha():
            terms.append(term)
    return terms


class TermReader:
    """Reads code identifiers, skipping strings and comments by the syntax of the language."""

    def __init__(self, module):
        self.m = module

    def _identifier(self, source, index):
        position = index
        while index < len(source) and (source[index].isalnum() or source[index] in "_$"):
            index += 1
        return source[position:index], index

    def rust(self, source):
        tokens = []
        size = len(source)
        index = 0
        while index < size:
            char = source[index]
            if char == "/" and source.startswith("//", index):
                stop = source.find("\n", index)
                index = size if stop < 0 else stop
                continue
            if char == "/" and source.startswith("/*", index):
                depth = 0
                cursor = index
                while cursor < size:
                    if source.startswith("/*", cursor):
                        depth += 1
                        cursor += 2
                        continue
                    if source.startswith("*/", cursor):
                        depth -= 1
                        cursor += 2
                        if depth == 0:
                            break
                        continue
                    cursor += 1
                index = cursor
                continue
            raw_end = self.m.scan_rust_raw(source, index)
            if raw_end is not None:
                index = raw_end
                continue
            if char == '"':
                index = self.m.scan_escaped(source, index + 1, '"')
                continue
            if char == "'":
                index = self.m.scan_rust_quote(source, index)
                continue
            if char in IDENT_START:
                token, index = self._identifier(source, index)
                tokens.append(token)
                continue
            index += 1
        return tokens

    def _names(self, snippet):
        names = []
        index = 0
        while index < len(snippet):
            if snippet[index] in IDENT_START:
                name, index = self._identifier(snippet, index)
                names.append(name)
            else:
                index += 1
        return names

    def _opens_jsx(self, source, index, previous):
        following = source[index + 1] if index + 1 < len(source) else ""
        if not (following in IDENT_START or following == ">"):
            return False
        if FUNCTION_GENERIC.match(source, index):
            return False
        return previous == "" or previous in JSX_OPENS_AFTER or previous in self.m.JS_REGEX_WORDS

    def _template(self, source, index):
        size = len(source)
        cursor = index + 1
        tokens = []
        while cursor < size:
            char = source[cursor]
            if char == "\\":
                cursor += 2
                continue
            if char == "`":
                return cursor + 1, tokens
            if char == "$" and source.startswith("${", cursor):
                stop = self.m.scan_js_code(source, cursor + 2, [], True)
                tokens.extend(self.javascript(source[cursor + 2 : max(cursor + 2, stop - 1)]))
                cursor = stop
                continue
            cursor += 1
        return size, tokens

    def javascript(self, source, jsx=False):
        tokens = []
        size = len(source)
        index = 0
        previous = ""
        stack = [["code", 0, False]]
        while index < size:
            frame = stack[-1]
            char = source[index]
            if frame[0] == "children":
                if char == "<":
                    if source.startswith("</", index):
                        stop = source.find(">", index)
                        stop = size if stop < 0 else stop + 1
                        tokens.extend(self._names(source[index:stop]))
                        stack.pop()
                        index = stop
                        previous = "jsx"
                        continue
                    stack.append(["tag", 0, False])
                    index += 1
                    previous = "<"
                    continue
                if char == "{":
                    stack.append(["code", 0, True])
                    index += 1
                    previous = "{"
                    continue
                index += 1
                continue
            if frame[0] == "tag":
                if char in IDENT_START:
                    token, index = self._identifier(source, index)
                    tokens.append(token)
                    previous = token
                    continue
                if char in "\"'":
                    index = self.m.scan_escaped(source, index + 1, char)
                    continue
                if char == "{":
                    stack.append(["code", 0, True])
                    index += 1
                    previous = "{"
                    continue
                if source.startswith("/>", index):
                    stack.pop()
                    index += 2
                    previous = "jsx"
                    continue
                if char == ">":
                    frame[0] = "children"
                    index += 1
                    previous = ">"
                    continue
                index += 1
                continue
            if char.isspace():
                index += 1
                continue
            if char == "/" and source.startswith("//", index):
                stop = source.find("\n", index)
                index = size if stop < 0 else stop
                continue
            if char == "/" and source.startswith("/*", index):
                stop = source.find("*/", index + 2)
                index = size if stop < 0 else stop + 2
                continue
            if char == "/":
                if previous == "" or previous in self.m.JS_REGEX_CHARS or previous in self.m.JS_REGEX_WORDS:
                    stop = self.m.scan_js_regex(source, index)
                    if stop is not None:
                        index = stop
                        previous = "regex"
                        continue
                previous = "/"
                index += 1
                continue
            if char == "`":
                index, model = self._template(source, index)
                tokens.extend(model)
                previous = "string"
                continue
            if char in "\"'":
                stop = self.m.scan_escaped(source, index + 1, char)
                if previous in KEY_AFTER and _next_visible(source, stop) == ":":
                    tokens.extend(self._names(source[index + 1 : max(index + 1, stop - 1)]))
                index = stop
                previous = "string"
                continue
            if char == "{":
                frame[1] += 1
                index += 1
                previous = "{"
                continue
            if char == "}":
                if frame[1] == 0 and frame[2]:
                    stack.pop()
                elif frame[1] > 0:
                    frame[1] -= 1
                index += 1
                previous = "}"
                continue
            if jsx and char == "<" and self._opens_jsx(source, index, previous):
                if source.startswith("<>", index):
                    stack.append(["children", 0, False])
                    index += 2
                    previous = "<"
                    continue
                stack.append(["tag", 0, False])
                index += 1
                previous = "<"
                continue
            if char in IDENT_START:
                token, index = self._identifier(source, index)
                tokens.append(token)
                previous = token
                continue
            if char == ">":
                previous = "=>" if index > 0 and source[index - 1] == "=" else ">"
                index += 1
                continue
            previous = char
            index += 1
        return tokens

    def css(self, source):
        tokens = []
        size = len(source)
        index = 0
        while index < size:
            char = source[index]
            if source.startswith("/*", index):
                stop = source.find("*/", index + 2)
                index = size if stop < 0 else stop + 2
                continue
            if char == "@":
                index += 1
                while index < size and (source[index].isalnum() or source[index] in "-_"):
                    index += 1
                continue
            if char in "\"'":
                index = self.m.scan_escaped(source, index + 1, char)
                continue
            if char in IDENT_START:
                token, index = self._identifier(source, index)
                tokens.append(token)
                continue
            index += 1
        return tokens

    def python(self, source):
        tokens = []
        size = len(source)
        index = 0
        while index < size:
            char = source[index]
            if char == "#":
                stop = source.find("\n", index)
                index = size if stop < 0 else stop
                continue
            if char in "'\"":
                index = self.m.scan_python_string(source, index, self.m.python_prefix(source, index))
                continue
            if char in IDENT_START:
                token, index = self._identifier(source, index)
                tokens.append(token)
                continue
            index += 1
        return tokens

    def shell(self, source):
        tokens = []
        size = len(source)
        frames = []
        depths = []
        heredocs = []
        index = 0

        def push(frame):
            frames.append(frame)
            depths.append(0)

        def pop():
            frames.pop()
            depths.pop()

        while index < size:
            char = source[index]
            frame = frames[-1] if frames else "root"
            if frame in ("single", "ansi"):
                if char == "\\" and frame == "ansi":
                    index += 2
                    continue
                if char == "'":
                    pop()
                index += 1
                continue
            if frame == "double":
                if char == "\\":
                    index += 2
                    continue
                if char == '"':
                    pop()
                    index += 1
                    continue
                if char == "$" and source.startswith("$(", index):
                    push("command")
                    index += 2
                    continue
                if char == "$" and source.startswith("${", index):
                    push("brace")
                    index += 2
                    continue
                if char == "$":
                    index += 1
                    token, index = self._identifier(source, index)
                    if token:
                        tokens.append(token)
                    continue
                index += 1
                continue
            if frame == "backtick":
                if char == "\\":
                    index += 2
                    continue
                if char == "`":
                    pop()
                    index += 1
                    continue
                if char in IDENT_START:
                    token, index = self._identifier(source, index)
                    tokens.append(token)
                    continue
                index += 1
                continue
            if frame == "brace":
                if char == "}":
                    pop()
                    index += 1
                    continue
                if char in IDENT_START:
                    token, index = self._identifier(source, index)
                    tokens.append(token)
                    continue
                index += 1
                continue
            if frame == "command":
                if char == ")":
                    if depths[-1] == 0:
                        pop()
                    else:
                        depths[-1] -= 1
                    index += 1
                    continue
                if char == "(":
                    depths[-1] += 1
                    index += 1
                    continue
            if char == "#":
                stop = source.find("\n", index)
                index = size if stop < 0 else stop
                continue
            if char == "<" and source.startswith("<<", index):
                parsed = self.m.parse_heredoc(source, index)
                if parsed is not None:
                    stop, delimiter, strip_tabs = parsed
                    heredocs.append((delimiter, strip_tabs))
                    index = stop
                    continue
            if char == "\n" and heredocs:
                index = self.m.skip_heredocs(source, index + 1, heredocs)
                heredocs = []
                continue
            if char == "$" and index + 1 < size and source[index + 1] == "(":
                push("command")
                index += 2
                continue
            if char == "'":
                push("single")
                index += 1
                continue
            if char == '"':
                push("double")
                index += 1
                continue
            if char == "`":
                push("backtick")
                index += 1
                continue
            if char == "$" and index + 1 < size and source[index + 1] == "'":
                push("ansi")
                index += 2
                continue
            if char in IDENT_START:
                token, index = self._identifier(source, index)
                tokens.append(token)
                continue
            index += 1
        return tokens

    def generic(self, source, block_markers=(), line_markers=()):
        tokens = []
        size = len(source)
        index = 0
        while index < size:
            char = source[index]
            matched_block = next(
                (marker for marker in block_markers if source.startswith(marker, index)), None
            )
            if matched_block is not None:
                stop = source.find("*/", index + len(matched_block))
                index = size if stop < 0 else stop + 2
                continue
            matched_line = next(
                (marker for marker in line_markers if source.startswith(marker, index)), None
            )
            if matched_line is not None:
                if char == "#" and index > 0 and not (source[index - 1].isspace() or source[index - 1] in ";"):
                    pass
                else:
                    stop = source.find("\n", index)
                    index = size if stop < 0 else stop
                    continue
            if char in "\"'`":
                if char == "`" and "`" in line_markers:
                    index += 1
                    continue
                index = self.m.scan_escaped(source, index + 1, char)
                continue
            if char in IDENT_START:
                token, index = self._identifier(source, index)
                tokens.append(token)
                continue
            index += 1
        return tokens

    def tokens(self, path, language):
        source = path.read_text(encoding="utf-8", errors="replace")
        if language == "rust":
            return self.rust(source)
        if language == "javascript":
            return self.javascript(source, jsx=path.suffix in (".jsx", ".tsx"))
        if language == "python":
            return self.python(source)
        if language == "shell":
            return self.shell(source)
        if language == "css":
            return self.css(source)
        if language == "sql":
            return self.generic(source, ("/*",), ("--",))
        if language in ("toml", "yaml", "hash", "dockerfile"):
            return self.generic(source, (), ("#",))
        return []


term_reader = TermReader(reader)


def area_of(path):
    parts = path.parts
    if parts[0] == "crates" and len(parts) > 1:
        return parts[1]
    if parts[0] == "console":
        return "console"
    if parts[0] == "scripts":
        return "scripts"
    return "raiz"


@dataclass
class Measurement:
    count: Counter = field(default_factory=Counter)
    areas: dict = field(default_factory=lambda: defaultdict(Counter))
    files: int = 0
    by_language: Counter = field(default_factory=Counter)

    def areas_of(self, term, limit=2):
        ranking = self.areas.get(term)
        if not ranking:
            return "-"
        ordered = sorted(ranking.items(), key=lambda item: (-item[1], item[0]))
        return ", ".join(name for name, _ in ordered[:limit])


def repository_paths():
    try:
        result = subprocess.run(
            ["git", "-C", str(ROOT), "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
            capture_output=True,
            check=True,
        )
    except (OSError, subprocess.CalledProcessError):
        return None
    names = result.stdout.decode("utf-8", "surrogateescape").split("\0")
    return {name for name in names if name}


def in_code_scope(path):
    """Whether a repository path is source this project writes, and so measured and gated.

    `design_assets/` holds rendered captures, images and binaries next to the scripts that produce
    them; only `design_assets/<asset>/scripts/` is source. Excluding the whole directory would
    leave that source ungated, so the rule is the narrow one and every gate shares it.
    """
    if not path.startswith(DESIGN_ASSETS):
        return True
    return bool(DESIGN_ASSETS_SCRIPTS.match(path))


def measure():
    measurement = Measurement()
    visible = repository_paths()
    for path in reader.collect_files([str(ROOT)]):
        relative = path.relative_to(ROOT).as_posix()
        if visible is not None and relative not in visible:
            continue
        if not in_code_scope(relative):
            continue
        if reader.is_skipped(path):
            continue
        language = reader.language_of(path)
        if language in (None, "html"):
            continue
        measurement.files += 1
        measurement.by_language[language] += 1
        area = area_of(path.relative_to(ROOT))
        for token in term_reader.tokens(path, language):
            for term in split_term(token):
                measurement.count[term] += 1
                measurement.areas[term][area] += 1
    return measurement


def read_mapping():
    mapping = {}
    duplicated = []
    if not MAPPING.exists():
        return mapping, ["scripts/glossary-map.txt does not exist"]
    for number, line in enumerate(MAPPING.read_text(encoding="utf-8").splitlines(), start=1):
        if not line.strip():
            continue
        fields = line.split("\t")
        if len(fields) != 2:
            duplicated.append(f"line {number}: expected two fields separated by TAB: {line!r}")
            continue
        term, english = fields[0].strip(), fields[1].strip()
        if not term or not english:
            duplicated.append(f"line {number}: empty term or translation")
            continue
        if term in mapping:
            duplicated.append(f"line {number}: repeated term: {term}")
            continue
        mapping[term] = english
    return mapping, duplicated


LEGACY_FLOW_CONSTANTS = {
    "DECLARATIONS": "DECLARACOES",
    "VALUES": "VALORES",
    "EFFECTS": "EFEITOS",
    "COMBINATORS": "COMBINADORES",
    "CONSTANTS": "CONSTANTES",
    "PURE_FUNCTIONS": "FUNCOES_PURAS",
}


def flow_language_names():
    source = (ROOT / "crates" / "poph-flows" / "src" / "language.rs")
    if not source.is_file():
        source = ROOT / "crates" / "poph-flows" / "src" / "linguagem.rs"
    source = source.read_text(encoding="utf-8")
    names = []
    for constant in (
        "DECLARATIONS",
        "VALUES",
        "EFFECTS",
        "COMBINATORS",
        "CONSTANTS",
        "PURE_FUNCTIONS",
    ):
        found = re.search(rf"pub const {constant}: &\[&str\] = &\[(.*?)\];", source, re.S)
        if found is None:
            legacy = LEGACY_FLOW_CONSTANTS.get(constant)
            if legacy is not None:
                found = re.search(rf"pub const {legacy}: &\[&str\] = &\[(.*?)\];", source, re.S)
        if found is None:
            raise SystemExit(f"language.rs: constant {constant} not found")
        names.extend(re.findall(r'"([^"]+)"', found.group(1)))
    return names


def database_schema():
    connection = sqlite3.connect(":memory:")
    for migration in sorted(MIGRATIONS.glob("*.sql")):
        connection.executescript(migration.read_text(encoding="utf-8"))
    objects = connection.execute(
        "select type, name from sqlite_master where name not like 'sqlite_%' order by type, name"
    ).fetchall()
    tables = [name for kind, name in objects if kind == "table"]
    indexes = [name for kind, name in objects if kind == "index"]
    triggers = [name for kind, name in objects if kind == "trigger"]
    columns = []
    for table in tables:
        lines = connection.execute(f'pragma table_info("{table}")').fetchall()
        columns.extend(line[1] for line in lines)
    connection.close()
    return tables, columns, indexes, triggers


def openapi():
    document = json.loads((CONTRACTS_BASE / "openapi" / "openapi.json").read_text(encoding="utf-8"))
    routes = sorted(document.get("paths", {}))
    operations = set()
    for item in document.get("paths", {}).values():
        for specification in item.values():
            if isinstance(specification, dict) and specification.get("operationId"):
                operations.add(specification["operationId"])
    fields = set()
    components = document.get("components", {}).get("schemas", {})
    for schema in components.values():
        fields.update((schema.get("properties") or {}).keys())
    return routes, sorted(operations), sorted(fields), sorted(components)


def cli():
    commands = set()
    flags = set()
    for file in sorted((CONTRACTS_BASE / "cli").glob("*.txt")):
        if file.stem.startswith("poph__version"):
            continue
        commands.add(" ".join(file.stem.split("__")).replace("_poph", "poph"))
        for flag in re.findall(r"(?<![\w-])(--?[A-Za-z][A-Za-z0-9-]*)", file.read_text(encoding="utf-8")):
            flags.add(flag)
    return sorted(commands), sorted(flags)


def toml_keys():
    with open(DEFAULT_TOML, "rb") as handle:
        data = tomllib.load(handle)
    keys = []

    def visit(prefix, value):
        for key_name, content in value.items():
            path = f"{prefix}.{key_name}" if prefix else key_name
            keys.append(path)
            if isinstance(content, dict):
                visit(path, content)

    visit("", data)
    return sorted(keys)


def environment_variables():
    pattern = re.compile(r"\b(?:POPH_[A-Z0-9_]+|[A-Z][A-Z0-9_]*_API_KEY)\b")
    visible = repository_paths()
    names = set()
    for file in sorted((ROOT / "docs").glob("**/*.md")) + [ROOT / "README.md"]:
        if not file.exists():
            continue
        if visible is not None and file.relative_to(ROOT).as_posix() not in visible:
            continue
        names.update(pattern.findall(file.read_text(encoding="utf-8")))
    return sorted(names)


def metrics():
    names = []
    for line in (CONTRACTS_BASE / "metrics" / "types.txt").read_text(encoding="utf-8").splitlines():
        found = re.match(r"# TYPE (\S+) ", line)
        if found:
            names.append(found.group(1))
    return names


def binaries():
    names = set()
    for manifest in sorted(ROOT.glob("crates/*/Cargo.toml")) + [ROOT / "Cargo.toml"]:
        text = manifest.read_text(encoding="utf-8")
        names.update(re.findall(r"\[\[bin\]\]\s*\nname = \"([^\"]+)\"", text))
    for main_file in sorted(ROOT.glob("crates/*/src/main.rs")):
        names.add(main_file.parent.parent.name)
    return sorted(names)


def json_keys(text):
    keys = set()

    def visit(value):
        if isinstance(value, dict):
            for key_name, content in value.items():
                keys.add(key_name)
                visit(content)
        elif isinstance(value, list):
            for item in value:
                visit(item)

    for block in re.findall(r"```json\n(.*?)```", text, re.S):
        try:
            visit(json.loads(block))
        except json.JSONDecodeError:
            continue
    return keys


def plugin_protocol():
    text = (ROOT / "docs" / "reference" / "plugin-protocol.md").read_text(encoding="utf-8")
    return sorted(json_keys(text))


def backup_format():
    text = (ROOT / "docs" / "reference" / "backup-format.md").read_text(encoding="utf-8")
    fields = set()
    for line in text.splitlines():
        if not line.startswith("| `"):
            continue
        first = line.split("|")[1]
        found = re.search(r"`([^`]+)`", first)
        if found:
            fields.add(found.group(1))
    return sorted(fields)


def published_inventory():
    tables, columns, indexes, triggers = database_schema()
    routes, operations, json_fields, openapi_schemas = openapi()
    commands, flags = cli()
    return {
        "flow_language": flow_language_names(),
        "binary": binaries(),
        "environment_variable": environment_variables(),
        "metric": metrics(),
        "table": tables,
        "column": columns,
        "index": indexes,
        "trigger": triggers,
        "route": routes,
        "operation_id": operations,
        "json_field": json_fields,
        "openapi_schema": openapi_schemas,
        "cli_command": commands,
        "cli_flag": flags,
        "toml_key": toml_keys(),
        "plugin_protocol": plugin_protocol(),
        "backup": backup_format(),
    }


def frozen_terms(inventory, mapping):
    """Portuguese term to the scopes where it is a published name.

    The flow language names are kept whole (the word `message_to_customer` is not split: it is the
    one stored in the database). The other published names come in through the terms that compose
    them, and only when the term is Portuguese: a published name in English needs no entry in the
    dictionary.
    """
    frozen = defaultdict(set)
    for name in inventory["flow_language"]:
        frozen[name].add("linguagem de fluxos")
    for kind in PUBLISHED_TYPES:
        if kind == "flow_language":
            continue
        for name in inventory[kind]:
            for term in split_term(name):
                if term not in mapping:
                    continue
                frozen[term].add(f"{kind} {name}")
    return {term: sorted(scopes) for term, scopes in frozen.items()}


def term_table(document):
    """Yields the lines of the table under `## Terms`, with their line numbers."""
    inside = False
    for number, line in enumerate(document.splitlines(), start=1):
        stripped = line.strip()
        if stripped.startswith("## "):
            if inside:
                return
            inside = stripped == GLOSSARY_SECTION
            continue
        if inside and stripped.startswith("|"):
            yield number, stripped


def validate(document):
    failures = []
    if GLOSSARY_LEGACY_HEADER in document or GLOSSARY_LEGACY_MARKER in document:
        failures.append("the document still carries the Portuguese term table")
    terms = {}
    header = False
    for number, line in term_table(document):
        cells = [cell.strip() for cell in line.strip("|").split("|")]
        if len(cells) != 2:
            failures.append(f"line {number}: expected two columns, term and definition: {line!r}")
            continue
        term = cells[0].strip("*").strip()
        definition = cells[1]
        if term.lower() == "term" or all(char in "-: " for char in term):
            header = True
            continue
        if not definition:
            failures.append(f"line {number}: the term {term} has no definition")
            continue
        if term in terms:
            failures.append(f"line {number}: repeated term: {term}")
            continue
        terms[term] = number
    if not header:
        failures.append(f"the '{GLOSSARY_SECTION}' section is missing its table")
    for term in GLOSSARY_TERMS:
        if term not in terms:
            failures.append(f"missing term: {term}")
    for term in terms:
        if term not in GLOSSARY_TERMS:
            failures.append(f"{term}: not a term of the glossary")
    return failures, terms


def print_measurement(measurement, mapping, top, candidates, minimum):
    portuguese = [
        (term, measurement.count[term]) for term in mapping if measurement.count.get(term, 0) > 0
    ]
    portuguese.sort(key=lambda item: (-item[1], item[0]))
    print(f"files read: {measurement.files}")
    print("by language: " + ", ".join(f"{name} {total}" for name, total in sorted(measurement.by_language.items())))
    print(f"distinct terms: {len(measurement.count)}")
    print(f"Portuguese terms in the map, measured: {len(portuguese)}")
    print()
    print("| occurrences | term | where |")
    print("| ---: | --- | --- |")
    for term, count in portuguese[:top]:
        print(f"| {count} | {term} | {measurement.areas_of(term)} |")
    if candidates:
        outside_mapping = [
            (term, count)
            for term, count in measurement.count.items()
            if term not in mapping and count >= minimum
        ]
        outside_mapping.sort(key=lambda item: (-item[1], item[0]))
        print()
        print(f"candidates outside the map (occurrences >= {minimum}): {len(outside_mapping)}")
        print(", ".join(f"{term}:{count}" for term, count in outside_mapping))


def print_published(inventory, mapping, frozen):
    for kind in PUBLISHED_TYPES:
        names = inventory[kind]
        terms = sorted({term for term in frozen if any(f"{kind} {name}" in frozen[term] for name in names)})
        print(f"== {kind}: {len(names)} name(s), {len(terms)} frozen Portuguese term(s)")
        examples = names[:6]
        print("   " + ", ".join(examples) + (" …" if len(names) > len(examples) else ""))
        if terms:
            print("   terms: " + ", ".join(terms))
    print()
    print(f"frozen terms in total: {len(frozen)}")
    print(f"translated terms: {len(mapping)}")


def main(argv):
    parser = argparse.ArgumentParser(
        prog="glossary-terms.py",
        description="Measures the identifier terms, extracts the published names and validates docs/reference/glossary.md.",
    )
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument(
        "--measure", dest="measure", action="store_true", help="counts the terms and lists the most frequent ones"
    )
    group.add_argument(
        "--published", dest="published", action="store_true", help="lists the published names by kind"
    )
    group.add_argument(
        "--validate", dest="validate", action="store_true", help="checks the domain terms of docs/reference/glossary.md"
    )
    parser.add_argument("--top", type=int, default=40, help="how many rows to show with --measure (default: 40)")
    parser.add_argument(
        "--minimum",
        dest="minimum",
        type=int,
        default=20,
        help="cut of the candidates with --measure (default: 20)",
    )
    parser.add_argument(
        "--candidates",
        dest="candidates",
        action="store_true",
        help="with --measure, lists the terms outside the map",
    )
    arguments = parser.parse_args(argv)

    if arguments.validate:
        failures, terms = validate(GLOSSARY.read_text(encoding="utf-8"))
        if failures:
            for failure in failures:
                print(f"glossary: {failure}", file=sys.stderr)
            print(f"glossary: {len(failures)} problem(s)", file=sys.stderr)
            return 1
        print(f"glossary: OK ({len(terms)} domain terms)")
        return 0

    mapping, mapping_errors = read_mapping()
    if mapping_errors and arguments.measure:
        for failure in mapping_errors:
            print(f"glossary: {failure}", file=sys.stderr)
        return 1
    if arguments.measure:
        measurement = measure()
        print_measurement(measurement, mapping, arguments.top, arguments.candidates, arguments.minimum)
        return 0

    inventory = published_inventory()
    frozen = frozen_terms(inventory, mapping)
    print_published(inventory, mapping, frozen)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
