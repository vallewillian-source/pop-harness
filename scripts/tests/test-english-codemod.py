#!/usr/bin/env python3
"""Checks of `scripts/english-codemod.py` that need no language tool.

The tool applies `scripts/english-names.tsv` to the texts no language server reads: SQL, JSON, TOML,
YAML, shell, Python, HTML and the code spans of the documentation. This file proves the decisions this
repository owns: the whole-word match (the longest source wins, a source glued to a longer word is
refused), the case of the target, what is renamed inside each kind of file (a string, a comment, a
prose line and a text node are not), the exclusions (`console/src/i18n/pt-BR/`, `data/`), `--check`
without a write, `--apply`, idempotence and the machine-readable report.

Run: `python3 scripts/tests/test-english-codemod.py`.
"""

import importlib.util
import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

TOOL = Path(__file__).resolve().parent.parent / "english-codemod.py"

failures = []


def check(name, condition, detail=""):
    if condition:
        print(f"  ok: {name}")
        return
    failures.append(name if not detail else f"{name}: {detail}")
    print(f"  FALHOU: {name} {detail}")


def load_tool():
    spec = importlib.util.spec_from_file_location("english_codemod_tool", TOOL)
    module = importlib.util.module_from_spec(spec)
    sys.modules["english_codemod_tool"] = module
    spec.loader.exec_module(module)
    return module


def run(args, root):
    return subprocess.run([sys.executable, str(TOOL), *args], cwd=str(root), capture_output=True, text=True)


def write(root, name, text):
    path = root / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")
    return path


NOTES = """# Notes

The prose keeps fichas as it is, and so does the URL https://example.test/admin/v1/fichas.

The code span keeps `fichas`, `ficha_id`, `Ficha`, `FICHAS` and `FichaId`.

```json
{"itens_de_carrinho": 1}
```
"""

SCHEMA = """CREATE TABLE fichas (ficha_id TEXT NOT NULL);
CREATE TABLE itens_de_carrinho (id TEXT);
CREATE TABLE fichas2 (id TEXT);
CREATE TABLE myfichas (id TEXT);
-- the comment keeps fichas
INSERT INTO fichas VALUES ('fichas');
"""

SCRIPT = '''URL = "https://example.test/admin/v1/fichas"


def load_fichas():
    return fichas
'''

CONFIG = """[fichas]
endereco = "fichas"
"""

PAGE = """<html>
  <body>
    <p class="fichas">fichas</p>
    <button aria-label="Mostrar fichas" data-fichas="fichas">Enviar</button>
  </body>
</html>
"""


def fixture(root):
    work = root / "fixture"
    write(work, "docs/notes.md", NOTES)
    write(work, "db/schema.sql", SCHEMA)
    write(work, "scripts/tool.py", SCRIPT)
    write(work, "conf/poph.toml", CONFIG)
    write(work, "site/page.html", PAGE)
    write(work, "console/src/i18n/pt-BR/strings.json", '{"fichas": "fichas"}\n')
    write(work, "data/cache.json", '{"fichas": "fichas"}\n')
    write(work, "media/picture.png", "\x89PNG fichas\n")
    return work


def test_word_match(tool):
    print("word match:")
    text = "um fichas e um fichas2 e myfichas e FichaId e ficha.fichas"

    def span(piece, last=False):
        start = text.rindex(piece) if last else text.index(piece)
        return start, start + len(piece)

    check("a whole word is accepted", tool.complete_word(text, *span("fichas")), text)
    glued_to_digit = text.index("fichas2")
    check("a word glued to a digit is refused", not tool.complete_word(text, glued_to_digit, glued_to_digit + 6), text)
    glued_to_letter = text.index("myfichas") + len("my")
    check("a word glued to a letter is refused", not tool.complete_word(text, glued_to_letter, glued_to_letter + 6), text)
    check("a camel-case boundary ends a word", tool.complete_word(text, *span("FichaId")), text)
    check("a dot ends a word", tool.complete_word(text, *span("fichas", last=True)), text)


def test_case(tool):
    print("case of the target:")
    check("lower case stays lower", tool.cased("ficha", "case") == "case", tool.cased("ficha", "case"))
    check("capitalised keeps the first letter", tool.cased("Ficha", "case") == "Case", tool.cased("Ficha", "case"))
    check("all caps keeps all caps", tool.cased("FICHAS", "cases") == "CASES", tool.cased("FICHAS", "cases"))
    check("camel case joins the words", tool.cased("FichaId", "case_id") == "CaseId", tool.cased("FichaId", "case_id"))
    check("a single letter keeps the target", tool.cased("E", "all_of") == "all_of", tool.cased("E", "all_of"))


def test_longest_first(tool):
    print("longest source first:")
    rows = tool.read_map(tool.MAP_PATH)
    matcher = tool.Matcher(rows, tool.PUBLISHED_KINDS)
    changes = matcher.changes("itens_de_carrinho ficha_id fichas", "x.sql")
    targets = [(change["source"], change["target"]) for change in changes]
    check(
        "a row with a separator wins over its words",
        ("itens_de_carrinho", "cart_items") in targets,
        str(targets),
    )
    check("the row of the whole word wins", ("fichas", "cases") in targets, str(targets))
    check("the column row wins", ("ficha_id", "case_id") in targets, str(targets))
    check("nothing else is produced", len(targets) == 3, str(targets))


def test_check_writes_nothing(tool, root):
    print("check:")
    work = fixture(root)
    before = {relative: (work / relative).read_text(encoding="utf-8") for relative in ("docs/notes.md", "db/schema.sql")}
    result = run(["--check", "--root", str(work), "--json"], work)
    check("a pending change exits 1", result.returncode == 1, result.stderr.strip())
    report = json.loads(result.stdout)
    check("the report says check", report["mode"] == "check", report["mode"])
    check("the report counts the changes", report["total"] == len(report["changes"]) and report["total"] > 0, str(report["total"]))
    check("the report has a class summary", report["by_class"].get("table", 0) > 0, str(report["by_class"]))
    after = {relative: (work / relative).read_text(encoding="utf-8") for relative in ("docs/notes.md", "db/schema.sql")}
    check("check wrote nothing", before == after)


def test_apply(tool, root):
    print("apply:")
    work = fixture(root)
    result = run(["--apply", "--root", str(work)], work)
    check("apply exits 0", result.returncode == 0, result.stderr.strip())

    notes = (work / "docs/notes.md").read_text(encoding="utf-8")
    check("a code span is renamed and prose is not", "The prose keeps fichas as it is" in notes, notes)
    check("the URL in prose is left alone", "https://example.test/admin/v1/fichas" in notes, notes)
    check("the code span table becomes the English table", "`cases`" in notes, notes)
    check("the code span column becomes the English column", "`case_id`" in notes, notes)
    check("a capitalised name follows the case", "`Case`" in notes, notes)
    check("an all caps name follows the case", "`CASES`" in notes, notes)
    check("a camel-case name follows the case", "`CaseId`" in notes, notes)
    check("the fenced block is read as code", '{"cart_items": 1}' in notes, notes)

    schema = (work / "db/schema.sql").read_text(encoding="utf-8")
    check("the DDL is renamed", "CREATE TABLE cases (case_id TEXT NOT NULL);" in schema, schema)
    check("a row with a separator wins", "CREATE TABLE cart_items (id TEXT);" in schema, schema)
    check("a source glued to a digit is kept", "CREATE TABLE fichas2 (id TEXT);" in schema, schema)
    check("a source glued to a letter is kept", "CREATE TABLE myfichas (id TEXT);" in schema, schema)
    check("a comment is kept", "-- the comment keeps fichas" in schema, schema)
    check("a literal is kept", "INSERT INTO cases VALUES ('fichas');" in schema, schema)

    script = (work / "scripts/tool.py").read_text(encoding="utf-8")
    check("a Python identifier is renamed", "def load_cases():" in script and "return cases" in script, script)
    check("a string is kept", 'URL = "https://example.test/admin/v1/fichas"' in script, script)

    config = (work / "conf/poph.toml").read_text(encoding="utf-8")
    check("a TOML section is renamed", "[cases]" in config, config)
    check("a TOML string is kept", 'endereco = "fichas"' in config, config)

    page = (work / "site/page.html").read_text(encoding="utf-8")
    check("an attribute name is not a name to rename", 'class="fichas"' in page, page)
    check("a text node is kept", ">fichas</p>" in page, page)
    check("an attribute value is kept", 'aria-label="Mostrar fichas"' in page, page)

    i18n = (work / "console/src/i18n/pt-BR/strings.json").read_text(encoding="utf-8")
    check("the product catalogue is not read", i18n == '{"fichas": "fichas"}\n', i18n)
    data = (work / "data/cache.json").read_text(encoding="utf-8")
    check("the data directory is not read", data == '{"fichas": "fichas"}\n', data)
    binary = (work / "media/picture.png").read_text(encoding="utf-8")
    check("a binary is not read", binary == "\x89PNG fichas\n", binary)


def test_idempotent(tool, root):
    print("idempotence:")
    work = fixture(root)
    run(["--apply", "--root", str(work)], work)
    first = {path.relative_to(work).as_posix(): path.read_text(encoding="utf-8") for path in work.rglob("*") if path.is_file()}
    second = run(["--check", "--root", str(work)], work)
    check("a second check finds nothing", second.returncode == 0, second.stdout.strip())
    again = run(["--apply", "--root", str(work)], work)
    check("a second apply exits 0", again.returncode == 0, again.stderr.strip())
    after = {path.relative_to(work).as_posix(): path.read_text(encoding="utf-8") for path in work.rglob("*") if path.is_file()}
    check("the second apply changes no file", first == after)


def test_kind_filter(tool, root):
    print("class filter:")
    work = fixture(root)
    result = run(["--check", "--root", str(work), "--classes", "table"], work)
    check("the filter keeps the table", "cases" in result.stdout, result.stdout.strip())
    check("the filter drops the column", "case_id" not in result.stdout, result.stdout.strip())
    unknown = run(["--check", "--root", str(root / "nao-existe")], root)
    check("a missing root exits 2", unknown.returncode == 2, unknown.stderr.strip())
    missing = run(["--check", "--root", str(work), "--map", str(root / "nao-existe.tsv")], work)
    check("a missing map exits 2", missing.returncode == 2, missing.stderr.strip())
    neither = run(["--root", str(work)], work)
    check("an action is required", neither.returncode == 2, neither.stderr.strip())


def main():
    if not TOOL.exists():
        print(f"tool not found: {TOOL}")
        return 1
    tool = load_tool()
    root = Path(tempfile.mkdtemp(prefix="english-codemod-test-"))
    try:
        test_word_match(tool)
        test_case(tool)
        test_longest_first(tool)
        test_check_writes_nothing(tool, root)
        test_apply(tool, root)
        test_idempotent(tool, root)
        test_kind_filter(tool, root)
    finally:
        shutil.rmtree(root, ignore_errors=True)
    if failures:
        print(f"\nenglish-codemod test: FAILED ({len(failures)} case(s))")
        for failure in failures:
            print(f"  - {failure}")
        return 1
    print("\nenglish-codemod test: OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
