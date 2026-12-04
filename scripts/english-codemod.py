#!/usr/bin/env python3
"""Applies the English name map to the places no language server reads.

`scripts/english-names.tsv` maps every Portuguese name to its English name.
`scripts/rename.sh` applies the identifier and module rows through rust-analyzer and the TypeScript
language service; this tool applies the same map where a name is text and no language server owns it:
SQL, JSON, TOML, YAML, shell, Python, HTML and the code spans and fenced blocks of the documentation.
Two kinds of row are left to another tool: a `term` row describes the words a language server renames
as part of an identifier, and a `file_path` row moves with `git mv`. A `flow_keyword` row is applied
here only inside a `.star` script, where the flow language lives, because its words are short
(`e`, `se`, `ou`) and would otherwise match prose everywhere.

Matching is by whole word. `_`, `-`, `.`, `/`, `:` and a camel-case boundary separate words, the
longest source wins at every position, so `ficha` never touches `fichas` and a row written with a
separator (`ficha_id`, `log.formato`, `poph ficha`) is replaced as a whole. A name is matched whatever
its case (`ficha`, `Ficha`, `FICHAS`) and the target follows the match: an all caps source gets an all
caps target, a capitalised one keeps its first letter, a camel-case one is joined from the target's
words and a single letter keeps the target as written. A match glued to a letter or digit of a longer
word is refused instead of producing a partial word, and a source that equals its target is not a
change.

What is renamed inside each kind of file:

- Python, shell and Starlark: identifiers, with strings and comments left alone.
- SQL: identifiers, with literals and comments left alone.
- TOML and YAML: names, with strings and comments left alone.
- JSON and JSON lines: object keys only.
- HTML: tag text, with text nodes and comments left alone.
- Markdown: inline code spans and fenced blocks only; prose is never read.

`console/src/i18n/pt-BR/` (the Portuguese of the product), `data/`, `.git/`, `target/`,
`node_modules/`, `dist/` and binaries are never read.

Commands:

- `python3 scripts/english-codemod.py --check`: lists the planned changes, writes nothing and exits 1
  when a change is pending.
- `python3 scripts/english-codemod.py --apply`: writes the changes.
- `--json` prints the same plan as JSON, and `--classes table,column` narrows it to some classes.
"""

import argparse
import importlib.util
import json
import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MAP_PATH = ROOT / "scripts" / "english-names.tsv"
COMMENTS_SCANNER = ROOT / "scripts" / "strip-comments.py"
ENGLISH_GATE = ROOT / "scripts" / "check-english.py"

EXIT_OK = 0
EXIT_PENDING = 1
EXIT_USAGE = 2

SKIP_PREFIXES = ("console/src/i18n/pt-BR/", "data/", "console/dist/")
CODE_SUFFIXES = {".py": "python", ".sh": "shell", ".bash": "shell", ".zsh": "shell", ".star": "python"}
QUOTED_SUFFIXES = {".sql": "sql", ".toml": "toml", ".yaml": "yaml", ".yml": "yaml", ".template": "yaml"}
JSON_SUFFIXES = (".json", ".jsonl")
HTML_SUFFIXES = (".html",)
DOC_SUFFIXES = (".md", ".markdown")

PUBLISHED_KINDS = frozenset(
    (
        "table",
        "column",
        "index",
        "trigger",
        "route",
        "operation_id",
        "json_field",
        "error_code",
        "cli_command",
        "cli_flag",
        "env_var",
        "config_key",
        "metric",
        "tracing_key",
        "identifier",
    )
)
SCRIPT_KINDS = frozenset(PUBLISHED_KINDS | {"flow_keyword"})

LEFT_BOUNDARY = r"(?:(?<![A-Za-z0-9])|(?<=[a-z0-9])(?=[A-Z]))"
RIGHT_BOUNDARY = r"(?:(?![A-Za-z0-9])|(?<=[a-z0-9])(?=[A-Z]))"
FENCE = re.compile(r"^ {0,3}(`{3,}|~{3,})")


def load_module(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    if spec is None or spec.loader is None:
        raise SystemExit(f"english-codemod: cannot load {path.as_posix()}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


scanner = load_module(COMMENTS_SCANNER, "strip_comments")
english = load_module(ENGLISH_GATE, "check_english")


def read_map(path):
    rows = []
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), start=1):
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        fields = line.split("\t")
        if len(fields) != 4:
            raise ValueError(f"line {number}: expected 4 fields, found {len(fields)}")
        source, target, kind, where = (field.strip() for field in fields)
        if not source or not target or not kind:
            raise ValueError(f"line {number}: empty source, target or class")
        rows.append({"source": source, "target": target, "class": kind, "where": where, "line": number})
    return rows


class Matcher:
    """The rows of one class set, as one regular expression with the longest source first."""

    def __init__(self, rows, kinds):
        chosen = {}
        for row in rows:
            if row["class"] not in kinds or row["source"] == row["target"]:
                continue
            chosen.setdefault(row["source"].lower(), row)
        self.rows = chosen
        ordered = sorted(chosen.values(), key=lambda row: (-len(row["source"]), row["source"]))
        alternatives = "|".join(re.escape(row["source"]) for row in ordered)
        self.pattern = re.compile(LEFT_BOUNDARY + "(?:" + alternatives + ")" + RIGHT_BOUNDARY, re.IGNORECASE)

    def changes(self, masked, path):
        found = []
        for match in self.pattern.finditer(masked):
            source = match.group(0)
            row = self.rows.get(source.lower())
            if row is None:
                continue
            if not complete_word(masked, match.start(), match.end()):
                continue
            target = cased(source, row["target"])
            if source == target:
                continue
            found.append(
                {
                    "path": path,
                    "line": masked.count("\n", 0, match.start()) + 1,
                    "start": match.start(),
                    "end": match.end(),
                    "source": source,
                    "target": target,
                    "class": row["class"],
                }
            )
        return found


def complete_word(text, start, end):
    """Whether the span is a whole word: nothing alphanumeric glues it to a longer word."""
    before = text[start - 1] if start else ""
    after = text[end] if end < len(text) else ""
    left = not before or not before.isalnum() or (before.islower() and text[start].isupper())
    right = not after or not after.isalnum() or (after.isupper() and text[end - 1].islower())
    return left and right


def cased(source, target):
    """The target written with the case of the match, so `Ficha` and `FICHAS` read as words do."""
    letters = [char for char in source if char.isalpha()]
    if len(letters) < 2:
        return target
    if all(char.isupper() for char in letters):
        return target.upper()
    if any(char.isupper() for char in source[1:]):
        return "".join(piece[:1].upper() + piece[1:] for piece in re.split(r"[_-]+", target) if piece)
    if source[:1].isupper():
        return target[:1].upper() + target[1:]
    return target


def blank(text):
    return re.sub(r"[^\n]", " ", text)


def span_pairs(spans):
    return sorted((span.start, span.end) if hasattr(span, "start") else tuple(span) for span in spans)


def keep_only(source, spans):
    parts = []
    cursor = 0
    for start, end in span_pairs(spans):
        start, end = max(start, cursor), max(end, cursor)
        if start > cursor:
            parts.append(blank(source[cursor:start]))
        parts.append(source[start:end])
        cursor = end
    parts.append(blank(source[cursor:]))
    return "".join(parts)


def drop_spans(source, spans):
    parts = []
    cursor = 0
    for start, end in span_pairs(spans):
        start, end = max(start, cursor), max(end, cursor)
        if start > cursor:
            parts.append(source[cursor:start])
        parts.append(blank(source[start:end]))
        cursor = end
    parts.append(source[cursor:])
    return "".join(parts)


def comment_spans(source, language):
    return scanner.normalize_spans(source, scanner.SCANNERS[language](source))


def toml_literals(source):
    spans = []
    index, size = 0, len(source)
    while index < size:
        if source.startswith('"""', index) or source.startswith("'''", index):
            quote = source[index : index + 3]
            end = source.find(quote, index + 3)
            end = size if end < 0 else end + 3
            spans.append((index, end))
            index = end
            continue
        char = source[index]
        if char == '"':
            end = scanner.scan_escaped(source, index + 1, char)
            spans.append((index, end))
            index = end
            continue
        if char == "'":
            end = source.find("'", index + 1)
            end = size if end < 0 else end + 1
            spans.append((index, end))
            index = end
            continue
        index += 1
    return spans


def yaml_literals(source):
    spans = []
    index, size = 0, len(source)
    while index < size:
        char = source[index]
        if char not in "\"'":
            index += 1
            continue
        end = scanner.scan_escaped(source, index + 1, char)
        while end + 1 < size and source[end] == char and source[end + 1] == char:
            end = scanner.scan_escaped(source, end + 2, char)
        spans.append((index, end))
        index = end
    return spans


def literal_spans(source, language):
    if language == "toml":
        return toml_literals(source)
    if language == "yaml":
        return yaml_literals(source)
    return english.LITERALS[language](source)


def html_tags(source):
    spans = []
    index, size = 0, len(source)
    while index < size:
        if source[index] == "<":
            end = source.find(">", index)
            end = size if end < 0 else end + 1
            spans.append((index, end))
            index = end
            continue
        index += 1
    return spans


def html_attribute_values(source):
    spans = []
    for start, end in html_tags(source):
        index = start
        while index < end:
            char = source[index]
            if char not in "\"'":
                index += 1
                continue
            close = min(scanner.scan_escaped(source, index + 1, char), end)
            spans.append((index, close))
            index = close
    return spans


def json_keys(source):
    spans = []
    index, size = 0, len(source)
    while index < size:
        if source[index] != '"':
            index += 1
            continue
        end = scanner.scan_escaped(source, index + 1, '"')
        cursor = end
        while cursor < size and source[cursor] in " \t\r\n":
            cursor += 1
        if cursor < size and source[cursor] == ":":
            spans.append((index, max(index + 1, end - 1)))
        index = end
    return spans


def inline_code(line, base):
    spans = []
    index = 0
    while index < len(line):
        if line[index] != "`":
            index += 1
            continue
        run = 1
        while index + run < len(line) and line[index + run] == "`":
            run += 1
        closing = line.find("`" * run, index + run)
        if closing < 0:
            index += run
            continue
        spans.append((base + index, base + closing + run))
        index = closing + run
    return spans


def markdown_code(source):
    spans = []
    fence = None
    start = 0
    offset = 0
    for line in source.splitlines(keepends=True):
        marker = FENCE.match(line)
        if fence is None and marker:
            fence = marker.group(1)
            start = offset
        elif fence is None:
            spans.extend(inline_code(line, offset))
        elif marker and marker.group(1)[0] == fence[0] and line.strip() == marker.group(1):
            spans.append((start, offset + len(line)))
            fence = None
        offset += len(line)
    if fence is not None:
        spans.append((start, len(source)))
    return spans


def renameable(source, language):
    """The file text with everything this tool may not touch blanked, offsets unchanged."""
    if language in ("python", "shell"):
        return drop_spans(source, list(comment_spans(source, language)) + list(literal_spans(source, language)))
    if language == "sql":
        return drop_spans(source, list(comment_spans(source, "sql")) + list(literal_spans(source, "sql")))
    if language in ("toml", "yaml"):
        comments = comment_spans(source, "toml" if language == "toml" else "yaml")
        return drop_spans(source, list(comments) + list(literal_spans(source, language)))
    if language == "html":
        tags = html_tags(source)
        return drop_spans(keep_only(source, tags), html_attribute_values(source))
    if language == "json":
        return keep_only(source, json_keys(source))
    return keep_only(source, markdown_code(source))


def language_of(relative):
    suffix = Path(relative).suffix.lower()
    if suffix in CODE_SUFFIXES:
        return CODE_SUFFIXES[suffix]
    if suffix in QUOTED_SUFFIXES:
        return QUOTED_SUFFIXES[suffix]
    if suffix in JSON_SUFFIXES:
        return "json"
    if suffix in HTML_SUFFIXES:
        return "html"
    if suffix in DOC_SUFFIXES:
        return "markdown"
    return None


def published_paths(root):
    try:
        result = subprocess.run(
            ["git", "-C", str(root), "ls-files", "-z", "--cached", "--others", "--exclude-standard"],
            capture_output=True,
            check=True,
        )
    except (OSError, subprocess.CalledProcessError):
        return None
    return {name for name in result.stdout.decode("utf-8", "surrogateescape").split("\0") if name}


def candidate_files(root):
    visible = published_paths(root)
    files = []
    for base, directories, names in os.walk(root):
        directories[:] = sorted(name for name in directories if name not in scanner.SKIP_DIRS)
        for name in sorted(names):
            path = Path(base) / name
            if not path.is_file():
                continue
            relative = path.relative_to(root).as_posix()
            if scanner.is_skipped(path):
                continue
            if visible is not None and relative not in visible:
                continue
            if any(relative.startswith(prefix) for prefix in SKIP_PREFIXES):
                continue
            if language_of(relative) is None:
                continue
            files.append((relative, path))
    return sorted(files)


def plan(root, rows, kinds=None):
    matchers = {
        "published": Matcher(rows, PUBLISHED_KINDS if kinds is None else kinds),
        "script": Matcher(rows, SCRIPT_KINDS if kinds is None else kinds | {"flow_keyword"}),
    }
    changes = []
    for relative, path in candidate_files(root):
        language = language_of(relative)
        try:
            source = path.read_text(encoding="utf-8")
        except (OSError, UnicodeError):
            continue
        masked = renameable(source, language)
        matcher = matchers["script"] if relative.endswith(".star") else matchers["published"]
        changes.extend(matcher.changes(masked, relative))
    changes.sort(key=lambda change: (change["path"], change["start"]))
    return changes


def rewritten(source, changes):
    parts = []
    cursor = 0
    for change in changes:
        parts.append(source[cursor : change["start"]])
        parts.append(change["target"])
        cursor = change["end"]
    parts.append(source[cursor:])
    return "".join(parts)


def summarise(changes):
    by_class = {}
    for change in changes:
        by_class[change["class"]] = by_class.get(change["class"], 0) + 1
    return dict(sorted(by_class.items(), key=lambda item: (-item[1], item[0])))


def report_json(mode, root, changes):
    by_file = {}
    for change in changes:
        by_file[change["path"]] = by_file.get(change["path"], 0) + 1
    return json.dumps(
        {
            "mode": mode,
            "root": str(root),
            "total": len(changes),
            "files": len(by_file),
            "by_class": summarise(changes),
            "by_file": [{"path": path, "changes": count} for path, count in sorted(by_file.items())],
            "changes": [
                {
                    "path": change["path"],
                    "line": change["line"],
                    "source": change["source"],
                    "target": change["target"],
                    "class": change["class"],
                }
                for change in changes
            ],
        },
        indent=2,
    )


def parse_kinds(text):
    return {name.strip() for name in text.split(",") if name.strip()}


def main(argv):
    parser = argparse.ArgumentParser(
        prog="english-codemod.py",
        description="Applies the English name map to SQL, JSON, TOML, YAML, shell, Python, HTML and docs.",
    )
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--check", action="store_true", help="lists the planned changes and writes nothing")
    action.add_argument("--apply", action="store_true", help="writes the planned changes")
    parser.add_argument("--map", dest="map_path", default=str(MAP_PATH), help="name map (default: scripts/english-names.tsv)")
    parser.add_argument("--root", default=str(ROOT), help="repository root")
    parser.add_argument(
        "--classes",
        dest="kinds",
        help="comma separated classes this run applies (default: every published class)",
    )
    parser.add_argument("--json", action="store_true", help="machine-readable report")
    arguments = parser.parse_args(argv)

    root = Path(arguments.root).resolve()
    if not root.is_dir():
        print(f"english-codemod: root not found: {root.as_posix()}", file=sys.stderr)
        return EXIT_USAGE
    map_path = Path(arguments.map_path)
    if not map_path.is_absolute():
        map_path = root / map_path
    if not map_path.is_file():
        print(f"english-codemod: map not found: {map_path.as_posix()}", file=sys.stderr)
        return EXIT_USAGE
    try:
        rows = read_map(map_path)
    except (OSError, ValueError) as error:
        print(f"english-codemod: {map_path.name}: {error}", file=sys.stderr)
        return EXIT_USAGE
    if not rows:
        print(f"english-codemod: the map is empty: {map_path.as_posix()}", file=sys.stderr)
        return EXIT_USAGE

    kinds = parse_kinds(arguments.kinds) if arguments.kinds else None
    changes = plan(root, rows, kinds)
    mode = "apply" if arguments.apply else "check"

    if arguments.json:
        print(report_json(mode, root, changes))
    else:
        print(f"english-codemod: {len(changes)} change(s) in {len({change['path'] for change in changes})} file(s)")
        for kind, count in summarise(changes).items():
            print(f"english-codemod:   {kind}: {count}")
        for change in changes:
            print(f"{change['path']}:{change['line']}: {change['source']} -> {change['target']} ({change['class']})")

    if not arguments.apply:
        if not arguments.json:
            if changes:
                print("english-codemod: check: pending changes, nothing written")
            else:
                print("english-codemod: check: nothing to change")
        return EXIT_PENDING if changes else EXIT_OK

    by_file = {}
    for change in changes:
        by_file.setdefault(change["path"], []).append(change)
    written = 0
    for relative, items in sorted(by_file.items()):
        path = root / relative
        source = path.read_text(encoding="utf-8")
        path.write_text(rewritten(source, items), encoding="utf-8")
        written += len(items)
    if not arguments.json:
        print(f"english-codemod: apply: {written} change(s) written to {len(by_file)} file(s)")
    return EXIT_OK


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
