#!/usr/bin/env python3
import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
TOOL = ROOT / "scripts" / "check-english.py"

PORTUGUESE_SAMPLE = "Não é português"
PORTUGUESE_SENTENCE = "O agente responde ao cliente quando a mensagem chega."
ENGLISH_SAMPLE = "The agent replies to the customer when the message arrives."
RUST_STRING = 'fn main() {\n    let text = "Não é português";\n}\n'
RUST_URL = 'fn main() {\n    let url = "https://example.com/para/com";\n}\n'
RUST_IDENTIFIER = "fn contador() -> u8 {\n    1\n}\n"
RUST_ALLOWED = "fn consultar_base() -> u8 {\n    1\n}\n"
RUST_ENGLISH = "fn customer_message() -> u8 {\n    1\n}\n"

failures = []


def check(name, condition, detail=""):
    if condition:
        print(f"  ok: {name}")
        return
    failures.append(name if not detail else f"{name}: {detail}")
    print(f"  FALHOU: {name} {detail}")


def run(root, args):
    return subprocess.run(
        [sys.executable, str(TOOL), "--root", str(root), *args],
        cwd=str(root),
        capture_output=True,
        text=True,
    )


def write(root, name, text):
    path = root / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")
    return path


def baseline_lines(path):
    return [line for line in path.read_text(encoding="utf-8").splitlines() if line and not line.startswith("#")]


def test_prose(root):
    print("prose")
    write(root, "sample.md", PORTUGUESE_SAMPLE + "\n")
    result = run(root, ["--strict", "sample.md"])
    check("a Portuguese sentence in a document fails", result.returncode == 1, result.stdout + result.stderr)
    check("the class and count are reported", "docs\t3\tsample.md" in result.stdout, result.stdout)
    write(root, "notes.md", ENGLISH_SAMPLE + "\n")
    result = run(root, ["--strict", "notes.md"])
    check("an English document passes", result.returncode == 0, result.stdout + result.stderr)
    write(root, "links.md", "Visit https://example.com/para/com and the .com page.\n")
    result = run(root, ["--strict", "links.md"])
    check("a word inside a URL does not count", result.returncode == 0, result.stdout)


def test_code(root):
    print("code")
    write(root, "string.rs", RUST_STRING)
    result = run(root, ["--strict", "string.rs"])
    check("a Portuguese string literal counts", result.returncode == 1, result.stdout)
    write(root, "url.rs", RUST_URL)
    result = run(root, ["--strict", "url.rs"])
    check("a URL inside a string does not count", result.returncode == 0, result.stdout)
    write(root, "identifier.rs", RUST_IDENTIFIER)
    result = run(root, ["--strict", "identifier.rs"])
    check("a Portuguese identifier counts", result.returncode == 1, result.stdout)
    write(root, "allowed.rs", RUST_ALLOWED)
    result = run(root, ["--strict", "allowed.rs"])
    check("a published name in the allowlist does not count", result.returncode == 0, result.stdout)
    write(root, "english.rs", RUST_ENGLISH)
    result = run(root, ["--strict", "english.rs"])
    check("an English identifier does not count", result.returncode == 0, result.stdout)
    write(root, "comment.rs", "// " + PORTUGUESE_SENTENCE + "\n" + RUST_ENGLISH)
    result = run(root, ["--strict", "comment.rs"])
    check("a Portuguese comment counts", result.returncode == 1, result.stdout)


def test_exclusions(root):
    print("exclusions")
    write(root, "console/src/i18n/pt-BR/agent.ts", 'export const label = "' + PORTUGUESE_SAMPLE + '";\n')
    result = run(root, ["--strict", "console/src/i18n/pt-BR/agent.ts"])
    check("the Portuguese catalogue is out of scope", result.returncode == 0, result.stdout)
    write(root, "logo.png", PORTUGUESE_SAMPLE)
    result = run(root, ["--strict", "logo.png"])
    check("a binary suffix is out of scope", result.returncode == 0, result.stdout)


def test_locale_catalogues(root):
    print("locale catalogues")
    write(root, "crates/poph-agent/src/locales/tools.rs", RUST_STRING)
    result = run(root, ["--strict", "crates/poph-agent/src/locales/tools.rs"])
    check("Portuguese in a prompt locale catalogue is out of scope", result.returncode == 0, result.stdout)
    write(root, "crates/poph-flows/tests/fixtures/locales/flow.txt", PORTUGUESE_SAMPLE + "\n")
    result = run(root, ["--strict", "crates/poph-flows/tests/fixtures/locales/flow.txt"])
    check("Portuguese in a prompt locale fixture is out of scope", result.returncode == 0, result.stdout)
    write(root, "console/src/i18n/prompt/pt-BR.ts", 'export const label = "' + PORTUGUESE_SAMPLE + '";\n')
    result = run(root, ["--strict", "console/src/i18n/prompt/pt-BR.ts"])
    check("Portuguese in the Console prompt catalogue is out of scope", result.returncode == 0, result.stdout)
    write(root, "crates/poph-agent/src/other.rs", RUST_STRING)
    result = run(root, ["--strict", "crates/poph-agent/src/other.rs"])
    check("Portuguese outside the locale paths still fails", result.returncode == 1, result.stdout)
    write(root, "crates/poph-agent/src/locales2/tools.rs", RUST_STRING)
    result = run(root, ["--strict", "crates/poph-agent/src/locales2/tools.rs"])
    check("a path that only looks like a locale catalogue still fails", result.returncode == 1, result.stdout)
    write(root, "crates/poph-agent/tests/fixtures/other.txt", PORTUGUESE_SAMPLE + "\n")
    result = run(root, ["--strict", "crates/poph-agent/tests/fixtures/other.txt"])
    check("Portuguese in a non-locale fixture still fails", result.returncode == 1, result.stdout)


def test_baseline(root):
    print("baseline")
    write(root, "note.md", PORTUGUESE_SAMPLE + "\n")
    write(root, "source.rs", RUST_STRING)
    baseline = root / "scripts" / "pending-english.txt"
    result = run(root, ["--baseline"])
    check("--baseline writes the baseline", result.returncode == 0, result.stderr)
    check("the baseline exists", baseline.is_file())
    lines = baseline_lines(baseline)
    check("one line per dirty file", len(lines) == 2, repr(lines))
    check("the lines have class, count and path", all(len(line.split("\t")) == 3 for line in lines), repr(lines))
    check("the lines are sorted", lines == sorted(lines), repr(lines))
    check("the classes are recorded", {line.split("\t")[0] for line in lines} == {"docs", "code"}, repr(lines))
    result = run(root, [])
    check("the tree passes against the baseline", result.returncode == 0, result.stdout)
    result = run(root, ["--strict"])
    check("--strict passes against an exact baseline", result.returncode == 0, result.stdout)
    temporary = write(root, "temporary.md", PORTUGUESE_SAMPLE + "\n")
    result = run(root, ["--strict"])
    check("a new Portuguese file fails --strict", result.returncode == 1, result.stdout)
    check("the new file is named", "+ temporary.md" in result.stdout, result.stdout)
    result = run(root, [])
    check("a new Portuguese file fails the default gate", result.returncode == 1, result.stdout)
    temporary.unlink()
    result = run(root, ["--strict"])
    check("removing the file restores the gate", result.returncode == 0, result.stdout)
    write(root, "note.md", ENGLISH_SAMPLE + "\n")
    result = run(root, [])
    check("progress below the baseline passes", result.returncode == 0, result.stdout)
    result = run(root, ["--strict"])
    check("--strict asks for a regenerated baseline", result.returncode == 1, result.stdout)


def test_json(root):
    print("json")
    write(root, "sample.md", PORTUGUESE_SAMPLE + "\n")
    result = run(root, ["--json", "sample.md"])
    check("--json exits with 0 in report mode", result.returncode == 0, result.stderr)
    try:
        document = json.loads(result.stdout)
    except json.JSONDecodeError:
        check("--json prints valid JSON", False, result.stdout)
        return
    check("--json counts the occurrences", document["total"] == 3, repr(document))
    check("--json names the file", document["files"][0]["path"] == "sample.md", repr(document))


def test_usage(root):
    print("usage")
    write(root, "sample.md", PORTUGUESE_SAMPLE + "\n")
    result = run(root, ["--baseline", "sample.md"])
    check("--baseline with paths is a usage error", result.returncode == 2, result.stderr)
    result = run(root, ["--baseline", "--strict"])
    check("--baseline with --strict is a usage error", result.returncode == 2, result.stderr)
    result = run(root, ["missing.md"])
    check("a missing path is a usage error", result.returncode == 2, result.stderr)


def main():
    if not TOOL.exists():
        print(f"tool not found: {TOOL}")
        return 1
    base = Path(tempfile.mkdtemp(prefix="check-english-"))
    try:
        for name, test in (
            ("prose", test_prose),
            ("code", test_code),
            ("exclusions", test_exclusions),
            ("locale catalogues", test_locale_catalogues),
            ("baseline", test_baseline),
            ("json", test_json),
            ("usage", test_usage),
        ):
            root = base / name
            root.mkdir()
            test(root)
    finally:
        shutil.rmtree(base, ignore_errors=True)
    if failures:
        print(f"\nenglish gate test: FALHOU ({len(failures)} case(s))")
        for failure in failures:
            print(f"  - {failure}")
        return 1
    print("\nenglish gate test: OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
