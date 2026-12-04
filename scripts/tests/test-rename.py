#!/usr/bin/env python3
"""Checks of `scripts/rename.sh` that need no language tool.

The live half (rust-analyzer and the TypeScript language service actually renaming a symbol) is
the rehearsed run reported with the task: it is too expensive for the CI, which needs seconds, so
this file stubs the language tool and proves the parts this repository owns: map parsing (with and
without the anchor), the refusals of the contract, the published-name break that `--allow-published`
accepts, the refusal of a name declared in more than one module, the anchored rename that must leave
a same-named symbol in another crate alone, the order of the candidates, the code scope shared with
the two gates, the edit applier in both protocol units, the leftover decision and that `--dry-run`
writes nothing.

Run: `python3 scripts/tests/test-rename.py`.
"""

import contextlib
import importlib.util
import io
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

TOOL = Path(__file__).resolve().parent.parent / "rename.py"

failures = []


def check(name, condition, detail=""):
    if condition:
        print(f"  ok: {name}")
        return
    failures.append(name if not detail else f"{name}: {detail}")
    print(f"  FAILED: {name} {detail}")


def load_tool():
    spec = importlib.util.spec_from_file_location("rename_tool", TOOL)
    module = importlib.util.module_from_spec(spec)
    sys.modules["rename_tool"] = module
    spec.loader.exec_module(module)
    return module


def run(args, cwd):
    return subprocess.run([sys.executable, str(TOOL), *args], cwd=str(cwd), capture_output=True, text=True)


def write(root, name, text):
    path = root / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")
    return path


class StubTool:
    """Stands in for the language tool: renames `old` in the files it is told to touch."""

    def __init__(self, root, old, new, files):
        self.root = root
        self.old = old
        self.new = new
        self.files = set(files)
        self.calls = []

    def can_rename(self, hit):
        return hit["relative"] in self.files

    def rename(self, hit, new_name):
        self.calls.append(hit["relative"])
        changes = []
        for relative in self.files:
            path = self.root / relative
            source = path.read_text(encoding="utf-8")
            position = source.find(self.old)
            if position < 0:
                continue
            prefix = source[:position]
            line = prefix.count("\n")
            character = len(prefix.split("\n")[-1].encode("utf-8"))
            changes.append(
                {
                    "file": str(path),
                    "range": {
                        "start": {"line": line, "character": character},
                        "end": {"line": line, "character": character + len(self.old)},
                    },
                    "newText": new_name,
                }
            )
        return changes

    def close_documents(self):
        pass


class StubTools:
    def __init__(self, rust):
        self.rust = rust
        self.rust_error = "stub has no rust-analyzer"
        self.typescript_error = "stub has no TypeScript"

    def get_typescript(self):
        return None

    def stop(self):
        pass


def test_map_parsing(tool, root):
    print("map:")
    path = write(
        root,
        "map.txt",
        "# comment\n"
        "VarreduraBanco -> DatabaseScan   # fim de linha\n"
        "\n"
        "crates/a/src/armazem.rs -> crates/a/src/warehouse.rs\n"
    )
    pairs, errors = tool.read_map(path)
    check("reads two lines and ignores the comment", not errors and len(pairs) == 2, str(errors))
    check("identifier recognised", pairs[0]["kind"] == "identifier", str(pairs[0]))
    check("path recognised", pairs[1]["kind"] == "path", str(pairs[1]))
    check("translation read", pairs[0]["new"] == "DatabaseScan", pairs[0]["new"])
    broken = write(root, "broken.txt", "VarreduraBanco DatabaseScan\n")
    pairs, errors = tool.read_map(broken)
    check("a line without an arrow is refused", not pairs and len(errors) == 1, str(errors))


def test_refusals(tool, root):
    print("refusals:")
    published = tool.published_names()
    dictionary = tool.portuguese_terms()
    cases = [
        ("published name (table)", {"old": "cases", "new": "case_records", "line": 1}),
        ("word of the flow language", {"old": "message_to_customer", "new": "message_to_client", "line": 2}),
        ("invalid identifier", {"old": "VarreduraBanco", "new": "2Bad", "line": 3}),
        ("Portuguese term in the target", {"old": "VarreduraBanco", "new": "banco", "line": 4}),
        ("equal to the original", {"old": "VarreduraBanco", "new": "VarreduraBanco", "line": 5}),
    ]
    for label, pair in cases:
        try:
            tool.check_identifier_pair(pair, published, dictionary)
            check(f"refuses {label}", False, "accepted")
        except tool.Refused as error:
            check(f"refuses {label}", bool(str(error)), str(error))
    try:
        tool.check_identifier_pair({"old": "VarreduraBanco", "new": "DatabaseScan", "line": 6}, published, dictionary)
        check("accepts an English name", True)
    except tool.Refused as error:
        check("accepts an English name", False, str(error))


def test_apply_changes(tool, root):
    print("edit application:")
    path = write(root, "utf8.txt", "um VarreduraBanco dois VarreduraBanco\n")
    source = path.read_text(encoding="utf-8")
    positions = []
    cursor = 0
    while True:
        position = source.find("VarreduraBanco", cursor)
        if position < 0:
            break
        positions.append(position)
        cursor = position + 1
    changes = [{"file": str(path), "start": position, "length": len("VarreduraBanco"), "newText": "DatabaseScan"} for position in positions]
    tool.apply_changes(changes, "utf8")
    check("utf-8 applies every edit", path.read_text(encoding="utf-8").count("DatabaseScan") == 2)

    astral = write(root, "utf16.txt", "a😀VarreduraBanco fim\n")
    text = astral.read_text(encoding="utf-8")
    offset = len("a😀".encode("utf-16-le")) // 2
    tool.apply_changes(
        [{"file": str(astral), "start": offset, "length": len("VarreduraBanco"), "newText": "DatabaseScan"}], "utf16"
    )
    check("utf-16 respects an out-of-plane character", astral.read_text(encoding="utf-8") == "a😀DatabaseScan fim\n", astral.read_text(encoding="utf-8"))

    untouched = write(root, "untouched.txt", "VarreduraBanco\n")
    tool.apply_changes([{"file": str(untouched), "start": 0, "length": 13, "newText": "DatabaseScan"}], "utf8", dry_run=True)
    check("dry-run writes nothing", untouched.read_text(encoding="utf-8") == "VarreduraBanco\n")


def test_leftover_decision(tool):
    print("leftover of the old name:")
    found = [{"relative": "a.rs", "line": 3}, {"relative": "docs/b.star", "line": 7}]
    leftover, accepted = tool.leftover_findings(found, [])
    check("without an exception, everything blocks", len(leftover) == 2 and not accepted)
    leftover, accepted = tool.leftover_findings(found, ["docs/"])
    check("a path exception excuses only it", len(leftover) == 1 and len(accepted) == 1, str(leftover))


def test_stub_run(tool, root):
    print("run with a stubbed tool:")
    work = root / "stub"
    write(work, "a.rs", "pub struct VarreduraBanco;\n")
    write(work, "b.rs", "use crate::a::VarreduraBanco;\n")
    pair = {"kind": "identifier", "old": "VarreduraBanco", "new": "DatabaseScan", "line": 1}

    both = StubTool(work, "VarreduraBanco", "DatabaseScan", ["a.rs", "b.rs"])
    tally = tool.rename_identifier(work, pair, True, StubTools(both), [])
    check("dry-run reports both edits", sum(tally.values()) == 2, str(tally))
    check(
        "dry-run does not touch the file",
        (work / "a.rs").read_text(encoding="utf-8") == "pub struct VarreduraBanco;\n",
        (work / "a.rs").read_text(encoding="utf-8"),
    )

    both = StubTool(work, "VarreduraBanco", "DatabaseScan", ["a.rs", "b.rs"])
    tally = tool.rename_identifier(work, pair, False, StubTools(both), [])
    check("the application renames both files", sum(tally.values()) == 2, str(tally))
    check("a.rs renamed", "DatabaseScan" in (work / "a.rs").read_text(encoding="utf-8"))
    check("b.rs renamed", "DatabaseScan" in (work / "b.rs").read_text(encoding="utf-8"))

    write(work, "a.rs", "pub struct VarreduraBanco;\n")
    write(work, "b.rs", "use crate::a::VarreduraBanco;\n")
    partial = StubTool(work, "VarreduraBanco", "DatabaseScan", ["a.rs"])
    try:
        tool.rename_identifier(work, pair, False, StubTools(partial), [])
        check("refuses when an occurrence is left", False, "accepted")
    except tool.Leftover as error:
        check("refuses when an occurrence is left", "left outside strings and comments" in str(error), str(error))

    write(work, "a.rs", "pub struct VarreduraBanco;\n")
    write(work, "b.rs", "use crate::a::VarreduraBanco;\n")
    partial = StubTool(work, "VarreduraBanco", "DatabaseScan", ["a.rs"])
    tally = tool.rename_identifier(work, pair, False, StubTools(partial), ["b.rs"])
    check("a path exception accepts the leftover", sum(tally.values()) == 1, str(tally))

    write(work, "c.star", "VarreduraBanco = 1\n")
    write(work, "a.rs", "pub struct OutraCoisa;\n")
    write(work, "b.rs", "use crate::a::OutraCoisa;\n")
    only_data = {"kind": "identifier", "old": "VarreduraBanco", "new": "DatabaseScan", "line": 1}
    try:
        tool.rename_identifier(work, only_data, False, StubTools(None), [])
        check("refuses a name no tool sees", False, "accepted")
    except tool.Refused as error:
        check("refuses a name no tool sees", "no language tool owns" in str(error), str(error))


class UnitStubTool:
    """Stands in for a language tool that renames one symbol: it moves every hit of its unit.

    `StubTool` renames a fixed list of files; this one reads the position it is asked about and
    renames the occurrences of that directory only, which is what rust-analyzer does for a symbol
    declared in one crate. It is what lets the test tell "renamed the anchored symbol" apart from
    "renamed something else that happened to have the same name".
    """

    def __init__(self, root, old):
        self.root = root
        self.old = old
        self.calls = []

    def can_rename(self, hit):
        return True

    def rename(self, hit, new_name):
        self.calls.append(hit["relative"])
        changes = []
        directory = (self.root / hit["relative"]).parent
        for path in sorted(directory.rglob("*.rs")):
            source = path.read_text(encoding="utf-8")
            cursor = 0
            while True:
                position = source.find(self.old, cursor)
                if position < 0:
                    break
                cursor = position + len(self.old)
                prefix = source[:position]
                line = prefix.count("\n")
                character = len(prefix.split("\n")[-1].encode("utf-8"))
                changes.append(
                    {
                        "file": str(path),
                        "range": {
                            "start": {"line": line, "character": character},
                            "end": {"line": line, "character": character + len(self.old)},
                        },
                        "newText": new_name,
                    }
                )
        return changes

    def close_documents(self):
        pass


def two_crates(root):
    """Two crates declaring the same name: the map has to say which symbol it means."""
    work = root / "two"
    write(work, "Cargo.toml", "[workspace]\n")
    write(work, "alfa/Cargo.toml", "[package]\nname = \"alfa\"\n")
    write(work, "alfa/src/lib.rs", "pub struct VarreduraBanco;\n\npub fn usar() -> VarreduraBanco {\n    VarreduraBanco\n}\n")
    write(work, "zebra/Cargo.toml", "[package]\nname = \"zebra\"\n")
    write(work, "zebra/src/lib.rs", "pub struct VarreduraBanco;\n")
    write(work, "zebra/src/uso.rs", "use crate::VarreduraBanco;\n\npub fn chamar(valor: VarreduraBanco) -> VarreduraBanco {\n    valor\n}\n")
    return work


def test_anchor_parsing(tool, root):
    print("map anchor:")
    path = write(
        root,
        "map-anchor.txt",
        "VarreduraBanco -> DatabaseScan\n"
        "VarreduraBanco @ crates/zebra/src/lib.rs -> DatabaseScan\n"
        "VarreduraBanco @ crates/zebra:12 -> DatabaseScan\n"
        "crates/a/src/armazem.rs -> crates/a/src/warehouse.rs\n",
    )
    pairs, errors = tool.read_map(path)
    check("four lines read", not errors and len(pairs) == 4, str(errors))
    check("without an anchor the scope is null", pairs[0]["scope"] is None, str(pairs[0]))
    check("file anchor", pairs[1]["scope"] == {"path": "crates/zebra/src/lib.rs", "line": None}, str(pairs[1]))
    check("directory anchor with a line", pairs[2]["scope"] == {"path": "crates/zebra", "line": 12}, str(pairs[2]))
    check("a path line is still a path", pairs[3]["kind"] == "path", str(pairs[3]))
    check("a name without an anchor comes out clean", pairs[1]["old"] == "VarreduraBanco", pairs[1]["old"])
    broken = write(root, "map-anchor-broken.txt", "@ crates/zebra/src/lib.rs -> DatabaseScan\n")
    _, errors = tool.read_map(broken)
    check("an anchor without a name is refused", len(errors) == 1, str(errors))


def test_ambiguous_name(tool, root):
    print("name declared in two modules:")
    work = two_crates(root)
    pair = {"kind": "identifier", "old": "VarreduraBanco", "new": "DatabaseScan", "line": 1, "scope": None}
    tool_ = UnitStubTool(work, "VarreduraBanco")
    try:
        tool.rename_identifier(work, pair, False, StubTools(tool_), [])
        check("without an anchor, refuses a name declared in two modules", False, "renamed")
    except tool.Refused as error:
        check("without an anchor, refuses a name declared in two modules", "declared in 2 modules" in str(error), str(error))
        check("the refusal teaches the anchor", "@ <path>" in str(error), str(error))
    check("the refusal touched no file", not tool_.calls, str(tool_.calls))
    check(
        "alfa stays in Portuguese",
        "VarreduraBanco" in (work / "alfa/src/lib.rs").read_text(encoding="utf-8"),
    )


def test_anchored_rename(tool, root):
    print("anchored rename:")
    work = two_crates(root)
    pair = {
        "kind": "identifier",
        "old": "VarreduraBanco",
        "new": "DatabaseScan",
        "line": 1,
        "scope": {"path": "zebra", "line": None},
    }
    tool_ = UnitStubTool(work, "VarreduraBanco")
    tally = tool.rename_identifier(work, pair, False, StubTools(tool_), [])
    check("only the anchored unit is renamed", all(call.startswith("zebra/") for call in tool_.calls), str(tool_.calls))
    zebra = (work / "zebra/src/lib.rs").read_text(encoding="utf-8") + (work / "zebra/src/uso.rs").read_text(encoding="utf-8")
    check("zebra in English", "DatabaseScan" in zebra and "VarreduraBanco" not in zebra, zebra)
    untouched = (work / "alfa/src/lib.rs").read_text(encoding="utf-8")
    check("alfa untouched", "VarreduraBanco" in untouched and "DatabaseScan" not in untouched, untouched)
    check("edits counted only in the scope", sum(tally.values()) == 4, str(tally))

    wrong = dict(pair)
    wrong["scope"] = {"path": "nao-existe", "line": None}
    try:
        tool.rename_identifier(work, wrong, False, StubTools(UnitStubTool(work, "DatabaseScan")), [])
        check("an anchor without an occurrence is refused", False, "accepted")
    except tool.Refused as error:
        check("an anchor without an occurrence is refused", "holds no occurrence" in str(error), str(error))


def test_declaration_ranking(tool, root):
    print("order of the candidates:")
    work = root / "ranking"
    write(work, "a.rs", "pub fn usar() -> VarreduraBanco {\n    VarreduraBanco\n}\n")
    write(work, "b.rs", "pub struct VarreduraBanco;\n")
    found = tool.occurrences(work, "VarreduraBanco")
    ordered = tool.ordered_candidates(work, found, "rust", "VarreduraBanco")
    check("the declaration comes first, not the file with the same name", ordered[0]["relative"] == "b.rs", str(ordered[0]))
    scoped = tool.ordered_candidates(work, found, "rust", "VarreduraBanco", {"path": "a.rs", "line": None})
    check(
        "the anchor trims the candidates",
        {hit["relative"] for hit in scoped} == {"a.rs"} and len(scoped) == 2,
        str(scoped),
    )


def test_code_scope(tool, root):
    print("scope of the gates:")
    work = root / "scope"
    write(work, "design_assets/captura/scripts/seed.py", "valor = 1\n")
    write(work, "design_assets/captura/scripts/capture.sh", "echo 1\n")
    write(work, "design_assets/captura/01-tela.html", "<html></html>\n")
    write(work, "design_assets/captura/tela.png", "\x89PNG\n")
    write(work, "design_assets/captura/capture.mjs", "const a = 1;\n")
    write(work, "crates/a/src/lib.rs", "pub struct A;\n")
    seen = sorted(relative for relative, _ in tool.scanned_files(work))
    check("the design_assets script is read", "design_assets/captura/scripts/seed.py" in seen, str(seen))
    check("the design_assets shell is read", "design_assets/captura/scripts/capture.sh" in seen, str(seen))
    check("the html capture is not read", "design_assets/captura/01-tela.html" not in seen, str(seen))
    check("the image is not read", "design_assets/captura/tela.png" not in seen, str(seen))
    check("the script outside scripts/ is not read", "design_assets/captura/capture.mjs" not in seen, str(seen))
    check("the product code is still read", "crates/a/src/lib.rs" in seen, str(seen))
    check("the rule is the one of the measuring tool", tool.glossary.in_code_scope("design_assets/x/scripts/a.py"))
    check("the rule excludes the image", not tool.glossary.in_code_scope("design_assets/x/a.png"))
    write(work, "design_assets/captura/scripts/capture.mjs", "const VarreduraBanco = 1;\n")
    written = tool.occurrences(work, "VarreduraBanco")
    check("the capture script is seen", any("capture.mjs" in hit["relative"] for hit in written), str(written))
    units = tool.declared_units(work, written, {"old": "VarreduraBanco"})
    check("a declaration outside Rust and TypeScript is not a unit", not units, str(units))


def test_path_refusals(tool, root):
    print("file rename refusal:")
    work = root / "paths"
    write(work, "a.rs", "pub struct A;\n")
    write(work, "dir/b.rs", "pub struct B;\n")
    cases = [
        ("missing file", "nao_existe.rs", "zz.rs"),
        ("another directory", "a.rs", "dir/c.rs"),
        ("different extension", "a.rs", "a.txt"),
    ]
    for label, old, new in cases:
        try:
            tool.rename_path(work, {"old": old, "new": new, "line": 1}, True, StubTools(None))
            check(f"refuses {label}", False, "accepted")
        except tool.Refused as error:
            check(f"refuses {label}", bool(str(error)), str(error))
    try:
        tool.rename_path(work, {"old": "a.rs", "new": "zz.rs", "line": 1}, True, StubTools(None))
        check("without a tool, the file rename stops with a tool error", False, "accepted")
    except tool.ToolMissing:
        check("without a tool, the file rename stops with a tool error", True)


def test_cli(tool, root):
    print("command line:")
    result = run(["--map", str(root / "nao-existe.txt")], root)
    check("a missing map exits 2", result.returncode == 2, result.stderr.strip())
    empty = write(root, "empty.txt", "# comment only\n")
    result = run(["--map", str(empty)], root)
    check("an empty map exits 2", result.returncode == 2, result.stderr.strip())
    published = write(root, "published.txt", "cases -> case_records\n")
    result = run(["--map", str(published)], root)
    check("a published name exits 3 before touching anything", result.returncode == 3, result.stderr.strip())
    check("the message explains the reason", "published name" in result.stderr, result.stderr.strip())
    result = run(["--map", str(root / "nao-existe.txt"), "--help"], root)
    check("--help exits 0", result.returncode == 0)


def command(tool, arguments, stub):
    original = tool.Tools
    tool.Tools = lambda root, verbose: stub
    out, err = io.StringIO(), io.StringIO()
    try:
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = tool.main(arguments)
    finally:
        tool.Tools = original
    return code, out.getvalue(), err.getvalue()


def test_allow_published(tool, root):
    print("published names with --allow-published:")
    published = tool.published_names()
    dictionary = tool.portuguese_terms()
    pair = {"kind": "identifier", "old": "cases", "new": "case_records", "line": 1}
    try:
        tool.check_identifier_pair(pair, published, dictionary)
        check("refuses the published pair without the flag", False, "accepted")
    except tool.Refused as error:
        check("refuses the published pair without the flag", "published name" in str(error), str(error))
    record = tool.check_identifier_pair(pair, published, dictionary, True)
    check("accepts the published pair with the flag", bool(record), str(record))
    check("the record names the class", record.get("class") == "table", str(record))
    check(
        "the record names the reason",
        "published" in record.get("reason", "") and "cases" in record.get("reason", ""),
        str(record),
    )
    for new_name, label in (("banco", "a Portuguese target"), ("2Bad", "an invalid identifier")):
        try:
            tool.check_identifier_pair(dict(pair, new=new_name), published, dictionary, True)
            check(f"still refuses {label}", False, "accepted")
        except tool.Refused as error:
            check(f"still refuses {label}", bool(str(error)), str(error))

    work = root / "published-break"
    write(work, "notes.star", "cases = 1\n")
    map_path = write(work, "map.tsv", "cases -> case_records\n")
    code, out, err = command(tool, ["--map", str(map_path), "--root", str(work), "--allow-published"], StubTools(None))
    check("the command line accepts the flag", code == 3, f"{code} {err.strip()}")
    check("the refusal is no longer the published one", "published name" not in err, err.strip())
    check("the accepted break is printed with its class", "(table:" in out, out.strip())
    check(
        "the accepted break says why it was accepted",
        "--allow-published accepted the deliberate break" in out,
        out.strip(),
    )
    portuguese = write(work, "map-pt.tsv", "cases -> banco\n")
    code, out, err = command(tool, ["--map", str(portuguese), "--root", str(work), "--allow-published"], StubTools(None))
    check("the flag still refuses a Portuguese target", code == 3 and "Portuguese term" in err, f"{code} {err.strip()}")
    check("the break is not printed when the pair is refused", "(table:" not in out, out.strip())


def main():
    if not TOOL.exists():
        print(f"tool not found: {TOOL}")
        return 1
    tool = load_tool()
    root = Path(tempfile.mkdtemp(prefix="rename-test-"))
    try:
        test_map_parsing(tool, root)
        test_refusals(tool, root)
        test_apply_changes(tool, root)
        test_leftover_decision(tool)
        test_stub_run(tool, root)
        test_anchor_parsing(tool, root)
        test_ambiguous_name(tool, root)
        test_anchored_rename(tool, root)
        test_declaration_ranking(tool, root)
        test_code_scope(tool, root)
        test_path_refusals(tool, root)
        test_cli(tool, root)
        test_allow_published(tool, root)
    finally:
        shutil.rmtree(root, ignore_errors=True)
    if failures:
        print(f"\nrenamer test: FAILED ({len(failures)} case(s))")
        for failure in failures:
            print(f"  - {failure}")
        return 1
    print("\nrenamer test: OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
