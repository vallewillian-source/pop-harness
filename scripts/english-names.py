#!/usr/bin/env python3
"""Canonical English naming dictionary of the English-only mission: Portuguese name to English name.

The map is `scripts/english-names.tsv`, one row per Portuguese source, four tab-separated fields:

    source<TAB>target<TAB>class<TAB>where

`source` is the name as it exists today, written exactly as it appears in the tree (a table, a route
with its `/`, a flag with its dashes, a repository path). `target` is the English name the mission
applies; when it equals the source, the mission keeps that name as it is, because it is already
English or because it is a language builtin. `class` is one of the classes listed in
`docs/contributing/english-names.md` and decides which wave applies the row. `where` says where the name occurs
and, when two sources land on the same English name, says so with the other sources named.

The dictionary is one-way: no aliases, no second name, no compatibility column. A module wave renames
the source to the target and deletes the source.

Commands:

- `--validate`: checks the map against the tree — a row per published name, per OpenAPI route, field
  and `operationId`, per CLI command and flag, per `POPH_*` variable and `poph_*` metric, per flow
  word and IR key, per allowlisted name and per Portuguese file path. It fails on a duplicate source,
  an empty target, a target that does not fit its class, a Portuguese target, a reserved word as a
  flow word, a missing row and an empty `where`. Target collisions are legal and printed, because a
  Portuguese name merging into an English one is the point of the mission.
- `--lookup NAME`: the row of one source, exit code 1 when the map has no such source.
- `--classes`: the classes with their row count, for the document and for review.

Inputs are imported, not copied: `scripts/glossary-terms.py` owns the published inventory (tables,
columns, indexes, triggers, routes, `operationId`s, JSON fields, CLI commands and flags, `poph.toml`
keys, environment variables, metrics, plugin protocol terms and backup keys) and the term splitter,
and `scripts/glossary-map.txt` is the Portuguese dictionary the target is checked against. The scope
is the published tree: `git ls-files` decides which file exists, so a file hidden by
`.git/info/exclude` on one machine cannot change the verdict.
"""

import argparse
import importlib.util
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MAP_PATH = ROOT / "scripts" / "english-names.tsv"
ALLOW_PATH = ROOT / "scripts" / "allow-names.txt"
DICTIONARY_PATH = ROOT / "scripts" / "glossary-map.txt"
TERMS_TOOL = ROOT / "scripts" / "glossary-terms.py"
FLOWS_SRC = ROOT / "crates" / "poph-flows" / "src"

KINDS = (
    "term",
    "identifier",
    "table",
    "column",
    "index",
    "trigger",
    "route",
    "json_field",
    "operation_id",
    "error_code",
    "cli_command",
    "cli_flag",
    "env_var",
    "metric",
    "tracing_key",
    "flow_keyword",
    "config_key",
    "file_path",
)

SHAPES = {
    "term": re.compile(r"^[A-Za-z_$][A-Za-z0-9_$]*$"),
    "identifier": re.compile(r"^[A-Za-z_$][A-Za-z0-9_$]*$"),
    "table": re.compile(r"^[a-z][a-z0-9_]*$"),
    "column": re.compile(r"^[a-z][a-z0-9_]*$"),
    "index": re.compile(r"^[a-z][a-z0-9_]*$"),
    "trigger": re.compile(r"^[a-z][a-z0-9_]*$"),
    "route": re.compile(r"^/[A-Za-z0-9{}/_.-]*$"),
    "json_field": re.compile(r"^[a-z][a-z0-9_]*$"),
    "operation_id": re.compile(r"^[a-z][a-z0-9_]*$"),
    "error_code": re.compile(r"^[a-z][a-z0-9_]*$"),
    "cli_command": re.compile(r"^[a-z][a-z0-9-]*( [a-z][a-z0-9-]*)*$"),
    "cli_flag": re.compile(r"^--?[A-Za-z][A-Za-z0-9-]*$"),
    "env_var": re.compile(r"^[A-Z][A-Z0-9_]*$"),
    "metric": re.compile(r"^[a-z][a-z0-9_]*$"),
    "tracing_key": re.compile(r"^[a-z][a-z0-9_]*$"),
    "flow_keyword": re.compile(r"^[A-Za-z_][A-Za-z0-9_]*$"),
    "config_key": re.compile(r"^[a-z][a-z0-9_]*(\.[a-z0-9_]+)*$"),
    "file_path": re.compile(r"^[A-Za-z0-9._/-]+$"),
}

RESERVED = {
    "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif",
    "else", "except", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda",
    "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with", "yield",
    "True", "False", "None",
}

WORLD = re.compile(r"[A-Za-z][A-Za-z0-9]*")
CAMEL = re.compile(r"[A-Z]+(?![a-z])|[A-Z]?[a-z0-9]+")


def load_module(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    if spec is None or spec.loader is None:
        raise SystemExit(f"english-names: cannot load {path.as_posix()}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


terms = load_module(TERMS_TOOL, "glossary_terms")


def read_rows(path):
    rows = []
    problems = []
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), start=1):
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        fields = line.split("\t")
        if len(fields) != 4:
            problems.append(f"line {number}: expected 4 fields, found {len(fields)}")
            continue
        rows.append((number, fields[0], fields[1], fields[2], fields[3]))
    return rows, problems


def read_dictionary():
    mapping = {}
    for line in DICTIONARY_PATH.read_text(encoding="utf-8").splitlines():
        if not line.strip() or line.startswith("#"):
            continue
        fields = line.split("\t")
        if len(fields) >= 2:
            mapping[fields[0].strip()] = fields[1].strip()
    return mapping


def read_allow(path):
    entries = []
    for line in path.read_text(encoding="utf-8").splitlines():
        if not line.strip() or line.startswith("#"):
            continue
        fields = line.split("\t")
        if len(fields) >= 3:
            entries.append((fields[0], fields[1], fields[2]))
    return entries


def target_terms(target):
    found = []
    for word in WORLD.findall(target):
        found.extend(part.lower() for part in CAMEL.findall(word))
    return found


def ir_keys():
    keys = set()
    for path in sorted(FLOWS_SRC.rglob("*.rs")):
        keys.update(re.findall(r'serde\(rename = "([^"]+)"\)', path.read_text(encoding="utf-8")))
    form = (FLOWS_SRC / "compiler" / "form.rs").read_text(encoding="utf-8")
    for block in re.findall(r"const ARGS_[A-Z]+: &\[&str\] = &\[(.*?)\];", form, re.S):
        keys.update(re.findall(r'"([^"]+)"', block))
    return keys


def published_requirements():
    required = {}
    inventory = terms.published_inventory()
    for kind, names in inventory.items():
        label = kind.replace("_", " ")
        for name in names:
            required.setdefault(name, f"published {label}")
    for kind, value, reason in read_allow(ALLOW_PATH):
        required.setdefault(value, f"allowlist {kind}")
    for key in ir_keys():
        required.setdefault(key, "flow word or IR key")
    return required


def path_terms(relative):
    found = []
    for segment in re.split(r"[^A-Za-z0-9]+", relative):
        for word in CAMEL.findall(segment):
            found.append(word.lower())
        if segment.isalnum() and segment.lower() == segment:
            found.append(segment.lower())
    return found


def portuguese_paths(mapping, visible):
    return [
        relative
        for relative in sorted(visible)
        if any(word in mapping for word in path_terms(relative))
    ]


def validate():
    mapping = read_dictionary()
    same_words = {value for kind, value, _ in read_allow(ALLOW_PATH) if kind == "term"}
    rows, failures = read_rows(MAP_PATH)

    seen = {}
    by_target = defaultdict(list)
    kinds = Counter()
    changed = 0
    for number, source, target, kind, where in rows:
        if not source:
            failures.append(f"line {number}: empty source")
        if not target:
            failures.append(f"line {number}: empty target for {source!r}")
        if not where:
            failures.append(f"line {number}: empty where for {source!r}")
        if kind not in KINDS:
            failures.append(f"line {number}: unknown class {kind!r} for {source!r}")
            continue
        kinds[kind] += 1
        if source in seen:
            failures.append(
                f"line {number}: duplicate source {source!r}, already on line {seen[source]}"
            )
        seen[source] = number
        if not target:
            continue
        if not SHAPES[kind].match(target):
            failures.append(f"line {number}: {kind} target {target!r} does not fit the class shape")
        if target != source:
            changed += 1
            by_target[target].append(source)
            for term in target_terms(target):
                if term in mapping and term not in same_words:
                    failures.append(
                        f"line {number}: Portuguese term {term!r} in the target {target!r}"
                    )
                    break
            if kind == "flow_keyword" and target.lower() in RESERVED:
                failures.append(
                    f"line {number}: flow word {source!r} maps to the reserved word {target!r}"
                )

    collisions = {target: sources for target, sources in by_target.items() if len(sources) > 1}

    visible = terms.repository_paths()
    if visible is None:
        failures.append("cannot read the published file list from git")
        visible = set()
    requirements = published_requirements()
    for relative in portuguese_paths(mapping, visible):
        requirements.setdefault(relative, "Portuguese file path")
    unresolved = sorted(source for source in requirements if source not in seen)
    for source in unresolved:
        failures.append(f"no row for {source!r} ({requirements[source]})")

    for source in sorted(terms.published_inventory()["environment_variable"]):
        if source not in seen:
            failures.append(f"no row for the environment variable {source!r}")
    for source in sorted(terms.published_inventory()["metric"]):
        if source not in seen:
            failures.append(f"no row for the metric {source!r}")

    if failures:
        for failure in failures:
            print(f"english-names: {failure}", file=sys.stderr)
    print(
        f"english-names: {len(rows)} row(s), {len(kinds)} class(es), "
        f"{len(unresolved)} unresolved"
    )
    print(f"english-names: {changed} row(s) rename and {len(rows) - changed} keep the name")
    print(f"english-names: {len(collisions)} target collision(s) across different sources")
    for target, sources in sorted(collisions.items()):
        print(f"english-names:   {target} <- {', '.join(sorted(sources))}")
    for kind in KINDS:
        if kinds.get(kind):
            print(f"english-names:   class {kind}: {kinds[kind]}")
    if failures:
        print(f"english-names: {len(failures)} problem(s)", file=sys.stderr)
        return 1
    return 0


def lookup(name):
    rows, _ = read_rows(MAP_PATH)
    for _, source, target, kind, where in rows:
        if source == name:
            print(f"{source}\t{target}\t{kind}\t{where}")
            return 0
    print(f"english-names: no row for {name!r}", file=sys.stderr)
    return 1


def kinds():
    rows, _ = read_rows(MAP_PATH)
    counter = Counter(kind for _, _, _, kind, _ in rows)
    changed = Counter(kind for _, source, target, kind, _ in rows if source != target)
    for kind in KINDS:
        print(f"{kind}\t{counter.get(kind, 0)}\t{changed.get(kind, 0)}")
    return 0


def main(argv):
    parser = argparse.ArgumentParser(
        prog="english-names.py",
        description="Canonical English naming dictionary of the English-only mission.",
    )
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--validate", action="store_true", help="checks the map against the tree")
    action.add_argument("--lookup", metavar="NAME", help="prints the row of one source")
    action.add_argument("--classes", action="store_true", help="row count per class")
    arguments = parser.parse_args(argv)
    if arguments.validate:
        return validate()
    if arguments.lookup:
        return lookup(arguments.lookup)
    return kinds()


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
