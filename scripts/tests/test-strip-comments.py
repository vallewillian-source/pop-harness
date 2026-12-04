#!/usr/bin/env python3
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

TOOL = Path(__file__).resolve().parent.parent / "strip-comments.py"

RUST_INPUT = """\
//! Module documentation: the URL http://example.test/a//b is not a comment.
use std::fmt;
/* block /* nested */ still inside the block */
fn main() {
    let url = "http://example.test/a//b";
    let raw = r#"text // is not a comment /* nor this */"#;
    let raw2 = r##"with "# inside and // inside"##;
    let quote = '/';
    let escaped = '\\'';
    let byte = b'\\n';
    let double_quotes = '"';
    let reference: &'static str = "// string continues";
    println!("{url} {raw} {raw2} {quote} {escaped} {byte} {double_quotes} {reference}");
}
// a real comment at the end
"""

RUST_EXPECTED = """\
use std::fmt;
fn main() {
    let url = "http://example.test/a//b";
    let raw = r#"text // is not a comment /* nor this */"#;
    let raw2 = r##"with "# inside and // inside"##;
    let quote = '/';
    let escaped = '\\'';
    let byte = b'\\n';
    let double_quotes = '"';
    let reference: &'static str = "// string continues";
    println!("{url} {raw} {raw2} {quote} {escaped} {byte} {double_quotes} {reference}");
}
"""

JS_INPUT = """\
const url = "http://a.test//b";
const template = `line ${value ? "a // b" : "c"} end`;
const nested = `${`${a}`} // inside`;
const regex = /https?:\\/\\/a\\.test\\/x/;
// removed line
/* removed block */
export const total = 1; // removed end-of-line comment
const marker = "# version";
"""

JS_EXPECTED = """\
const url = "http://a.test//b";
const template = `line ${value ? "a // b" : "c"} end`;
const nested = `${`${a}`} // inside`;
const regex = /https?:\\/\\/a\\.test\\/x/;
export const total = 1;
const marker = "# version";
"""

CSS_INPUT = """\
:root {
    --color: #121a24;
}
/* removed comment */
.box {
    content: "/* not sai */";
    background: url("http://a.test//b.png");
    margin: 0; /* removed too */
}
"""

CSS_EXPECTED = """\
:root {
    --color: #121a24;
}
.box {
    content: "/* not sai */";
    background: url("http://a.test//b.png");
    margin: 0;
}
"""

SQL_INPUT = """\
-- removed line
CREATE TABLE example (
    text TEXT DEFAULT 'a -- b' NOT NULL,
    other TEXT DEFAULT 'line with -- inside'
);
/* removed block */
INSERT INTO example (text) VALUES ('x -- y');
"""

SQL_EXPECTED = """\
CREATE TABLE example (
    text TEXT DEFAULT 'a -- b' NOT NULL,
    other TEXT DEFAULT 'line with -- inside'
);
INSERT INTO example (text) VALUES ('x -- y');
"""

SHELL_INPUT = """\
#!/usr/bin/env bash
# removed comment
set -uo pipefail

list=(a b c)
total=${#list[@]}
without_prefix=${1#*=}

usage() {
    sed -n '1,3p' "$0" | sed 's/^# \\{0,1\\}//'
}

echo "total ${total} ${without_prefix}"  # removed end-of-line comment

cat <<'TEXTO'
# this line is heredoc data, not a comment
key = "value"  # is data too
TEXTO

echo done;
"""

SHELL_EXPECTED = """\
#!/usr/bin/env bash
set -uo pipefail

list=(a b c)
total=${#list[@]}
without_prefix=${1#*=}

usage() {
    sed -n '1,3p' "$0" | sed 's/^# \\{0,1\\}//'
}

echo "total ${total} ${without_prefix}"

cat <<'TEXTO'
# this line is heredoc data, not a comment
key = "value"  # is data too
TEXTO

echo done;
"""

PYTHON_INPUT = """\
#!/usr/bin/env python3
\"\"\"Summary with # inside the docstring e http://a.test//b.
\"\"\"
import os

# removed comment
value = "# not removed"
query = f"{os.curdir!r} # not removed either"
text = r"# nor this"

print(value, query, text)  # removed end comment
"""

PYTHON_EXPECTED = """\
#!/usr/bin/env python3
\"\"\"Summary with # inside the docstring e http://a.test//b.
\"\"\"
import os

value = "# not removed"
query = f"{os.curdir!r} # not removed either"
text = r"# nor this"

print(value, query, text)
"""

TOML_INPUT = """\
# removed comment
[server]
address = "0.0.0.0"   # removed end comment
name = "value # not removed"
literal = 'other # too not'

[list]
items = [
    "a", # removed
    "b",
]
"""

TOML_EXPECTED = """\
[server]
address = "0.0.0.0"
name = "value # not removed"
literal = 'other # too not'

[list]
items = [
    "a",
    "b",
]
"""

YAML_INPUT = """\
# removed comment
name: value#with_hash_without_space
list:
  - Yes, I'll open the pull request
  - No, I'm only suggesting
text: "with # inside quotes"
other: 'with # inside single quotes'
key: value  # removed end comment
"""

YAML_EXPECTED = """\
name: value#with_hash_without_space
list:
  - Yes, I'll open the pull request
  - No, I'm only suggesting
text: "with # inside quotes"
other: 'with # inside single quotes'
key: value
"""

STAR_INPUT = """\
# removed comment
RESUMO = \"\"\"
text with # inside the triple string
\"\"\"
def stage(field):
    # removed too
    return field == "# not removed"
"""

STAR_EXPECTED = """\
RESUMO = \"\"\"
text with # inside the triple string
\"\"\"
def stage(field):
    return field == "# not removed"
"""

HTML_INPUT = """\
<!doctype html>
<!-- removed comment -->
<html lang="pt-BR">
    <body><div id="root"></div></body>
</html>
"""

HTML_EXPECTED = """\
<!doctype html>
<html lang="pt-BR">
    <body><div id="root"></div></body>
</html>
"""

DOCKERFILE_INPUT = """\
# removed comment
FROM ubuntu:24.04
RUN apt-get update \\
    && apt-get install -y --no-install-recommends ca-certificates
"""

DOCKERFILE_EXPECTED = """\
FROM ubuntu:24.04
RUN apt-get update \\
    && apt-get install -y --no-install-recommends ca-certificates
"""

FIXTURES = [
    ("example.rs", RUST_INPUT, RUST_EXPECTED),
    ("example.ts", JS_INPUT, JS_EXPECTED),
    ("example.tsx", JS_INPUT, JS_EXPECTED),
    ("example.css", CSS_INPUT, CSS_EXPECTED),
    ("example.sql", SQL_INPUT, SQL_EXPECTED),
    ("example.sh", SHELL_INPUT, SHELL_EXPECTED),
    ("example.py", PYTHON_INPUT, PYTHON_EXPECTED),
    ("example.toml", TOML_INPUT, TOML_EXPECTED),
    ("example.yaml", YAML_INPUT, YAML_EXPECTED),
    ("example.yml", YAML_INPUT, YAML_EXPECTED),
    ("example.star", STAR_INPUT, STAR_EXPECTED),
    ("example.html", HTML_INPUT, HTML_EXPECTED),
    ("Dockerfile", DOCKERFILE_INPUT, DOCKERFILE_EXPECTED),
]

ALLOW_LIST = """\
*.sh\tshebang\t\tprimeira line do script
*.py\tshebang\t\tprimeira line do script
*\tdirective\tnoqa\tdiretiva do linter
"""

failures = []


def check(name, condition, detail=""):
    if condition:
        print(f"  ok: {name}")
        return
    failures.append(name if not detail else f"{name}: {detail}")
    print(f"  FAILED: {name} {detail}")


def run(args, cwd):
    return subprocess.run(
        [sys.executable, str(TOOL), *args],
        cwd=str(cwd),
        capture_output=True,
        text=True,
    )


def write(base, name, text):
    path = base / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")
    return path


def test_removal(base, allow_list):
    print("removal per language")
    for name, source, expected in FIXTURES:
        path = write(base, name, source)
        result = run(["--allow-list", str(allow_list), name], base)
        check(f"{name} exits with 0", result.returncode == 0, result.stderr.strip())
        actual = path.read_text(encoding="utf-8")
        check(f"{name} keeps only what is not a comment", actual == expected, f"got={actual!r}")


def test_idempotent(base, allow_list):
    print("idempotence")
    path = write(base, "repeated.rs", RUST_INPUT)
    run(["--allow-list", str(allow_list), "repeated.rs"], base)
    first = path.read_text(encoding="utf-8")
    result = run(["--allow-list", str(allow_list), "repeated.rs"], base)
    check("second pass changes nothing", path.read_text(encoding="utf-8") == first)
    check("second pass reports 0 changed files", "0 file(s) changed" in result.stdout, result.stdout)


def test_check_mode(base, allow_list):
    print("modo --check")
    write(base, "dirty.rs", RUST_INPUT)
    write(base, "clean.rs", RUST_EXPECTED)
    write(base, "shebang.sh", "#!/usr/bin/env bash\necho ok\n")
    write(base, "directive.py", "import os\nvalor = 1  # noqa: E501\n")
    write(base, "without_directive.py", "value = 1  # explanation any\n")
    dirty = run(["--allow-list", str(allow_list), "--check", "dirty.rs"], base)
    check("a file with a comment exits non-zero", dirty.returncode == 1, str(dirty.returncode))
    check("lists the comment with path, line and column", "dirty.rs:1:1:" in dirty.stdout, dirty.stdout)
    clean = run(["--allow-list", str(allow_list), "--check", "clean.rs"], base)
    check("a clean file exits with 0", clean.returncode == 0, clean.stdout)
    shebang = run(["--allow-list", str(allow_list), "--check", "shebang.sh"], base)
    check("the shebang is accepted by the allowlist", shebang.returncode == 0, shebang.stdout)
    directive = run(["--allow-list", str(allow_list), "--check", "directive.py"], base)
    check("the noqa directive is accepted", directive.returncode == 0, directive.stdout)
    plain = run(["--allow-list", str(allow_list), "--check", "without_directive.py"], base)
    check("a plain comment is not taken for a directive", plain.returncode == 1, plain.stdout)
    without = run(["--no-allow-list", "--check", "shebang.sh"], base)
    check("without the allowlist the shebang is refused", without.returncode == 1, without.stdout)


def test_dry_run(base, allow_list):
    print("modo --dry-run")
    path = write(base, "dry.sql", SQL_INPUT)
    result = run(["--allow-list", str(allow_list), "--dry-run", "--diff", "dry.sql"], base)
    check("dry-run exits with 0", result.returncode == 0, result.stderr.strip())
    check("dry-run does not write the file", path.read_text(encoding="utf-8") == SQL_INPUT)
    check("dry-run counts what would go", "dry.sql: 2 comment(s)" in result.stdout, result.stdout)
    check("dry-run mostra o diff", "--- a/dry.sql" in result.stdout, result.stdout)


def test_skipped_paths(base, allow_list):
    print("generated files")
    schema = write(base, "console/src/api/schema.d.ts", "// gerado\nexport type A = 1;\n")
    lock = write(base, "Cargo.lock", "# gerado\n[[package]]\nname = \"x\"\n")
    result = run(["--allow-list", str(allow_list), "."], base)
    check("a run over the directory exits with 0", result.returncode == 0, result.stderr.strip())
    check("schema.d.ts stays intact", schema.read_text(encoding="utf-8") == "// gerado\nexport type A = 1;\n")
    check("Cargo.lock stays intact", lock.read_text(encoding="utf-8") == "# gerado\n[[package]]\nname = \"x\"\n")
    direct = run(["--allow-list", str(allow_list), "console/src/api/schema.d.ts"], base)
    check("a generated path passed directly is ignored", direct.returncode == 0 and schema.read_text(encoding="utf-8") == "// gerado\nexport type A = 1;\n", direct.stderr)


def test_allow_list_errors(base):
    print("invalid allowlist")
    path = write(base, "broken.txt", "scripts/*.sh shebang\n")
    result = run(["--allow-list", str(path), "--check", "example.rs"], base)
    check("an allowlist with an invalid line exits with 2", result.returncode == 2, result.stderr.strip())


def test_data_lines(base):
    print("data line that looks like a comment")
    source = "#!/usr/bin/env bash\n# usage: script.sh\nsed -n '2,3p' \"$0\"\n"
    write(base, "data/usage.sh", source)
    allow = write(base, "data/usage-allow.txt", "*.sh\tshebang\t\tprimeira line\n*.sh\tdata\tline:2\tbloco de usage lido por sed\n")
    result = run(["--allow-list", str(allow), "--check", "usage.sh"], base / "data")
    check("data line accepted by the allowlist", result.returncode == 0, result.stdout)
    removal = run(["--allow-list", str(allow), "usage.sh"], base / "data")
    check("data line is not removed", (base / "data" / "usage.sh").read_text(encoding="utf-8") == source, removal.stdout)


def test_language_of_directory_without_code(base, allow_list):
    print("directory without code")
    write(base, "without-code/note.md", "# title\n")
    write(base, "without-code/data.json", "{\n  \"a\": 1\n}\n")
    result = run(["--allow-list", str(allow_list), "--check", "."], base / "without-code")
    check("markdown and json stay out of the scan", result.returncode == 0, result.stdout)


def main():
    if not TOOL.exists():
        print(f"tool not found: {TOOL}")
        return 1
    root = Path(tempfile.mkdtemp(prefix="strip-comments-"))
    try:
        allow_list = root / "allow-comments.txt"
        allow_list.write_text(ALLOW_LIST, encoding="utf-8")
        test_removal(root, allow_list)
        test_idempotent(root, allow_list)
        test_check_mode(root, allow_list)
        test_dry_run(root, allow_list)
        test_skipped_paths(root, allow_list)
        test_allow_list_errors(root)
        test_data_lines(root)
        test_language_of_directory_without_code(root, allow_list)
    finally:
        shutil.rmtree(root, ignore_errors=True)
    if failures:
        print(f"\ncomment remover test: FAILED ({len(failures)} case(s))")
        for failure in failures:
            print(f"  - {failure}")
        return 1
    print("\ncomment remover test: OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
