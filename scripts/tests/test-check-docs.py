#!/usr/bin/env python3
"""Test for the docs checker: every failure class on fixtures in a temp git tree."""

import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
TOOL = ROOT / "scripts" / "check-docs.py"

failures = []


def check(name, condition, detail=""):
    if condition:
        print(f"  ok: {name}")
        return
    failures.append(name if not detail else f"{name}: {detail}")
    print(f"  FAIL: {name} {detail}")


def git(root, *args):
    result = subprocess.run(["git", "-C", str(root), *args], capture_output=True, text=True)
    if result.returncode != 0:
        raise SystemExit(f"git {' '.join(args)} failed in the fixture: {result.stderr}")


def make_repo(base, name, files):
    root = base / name
    root.mkdir(parents=True)
    for rel, content in files.items():
        path = root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        if isinstance(content, bytes):
            path.write_bytes(content)
        else:
            path.write_text(content, encoding="utf-8")
    git(root, "init", "-q")
    git(root, "config", "user.email", "test@example.com")
    git(root, "config", "user.name", "Docs Test")
    git(root, "add", "-A")
    git(root, "commit", "-qm", "fixture")
    return root


def run(root, *args):
    return subprocess.run(
        [sys.executable, str(TOOL), "--root", str(root), *args],
        cwd=str(root),
        capture_output=True,
        text=True,
    )


def valid_files():
    return {
        "README.md": "# Fixture\n\nSee [the guide](docs/guide/page.md#hello-world).\n",
        "docs/guide/page.md": (
            "# Page\n\n## Hello world\n\n## Second\n\n## Second\n\n"
            "Back to [the second copy](#second-1) and [the alias](#old-name).\n\n"
            '<a id="old-name"></a>\n\n## Renamed heading\n\n'
            "Pic: ![shot](images/shot.png)\n"
        ),
        "docs/guide/images/shot.png": b"png",
    }


def valid_structure_files():
    return {
        "README.md": "# Fixture\n",
        "docs/README.md": "# Docs\n\n- [Page](guide/page.md#hello-world)\n- [Section](guide/)\n",
        "docs/guide/README.md": "# Guide\n\n- [Page](page.md)\n",
        "docs/guide/page.md": "# Page\n\n## Hello world\n\n![shot](../images/shot.png)\n",
        "docs/images/shot.png": b"png",
    }


def test_valid_tree(base):
    print("valid tree")
    root = make_repo(base, "valid", valid_files())
    result = run(root)
    check("a valid tree passes", result.returncode == 0, result.stdout + result.stderr)
    check("the success line reports zero broken", "docs: OK (" in result.stdout and "0 broken" in result.stdout, result.stdout)
    result = run(root, "--inbound", "docs/guide/page.md")
    check("--inbound lists the incoming anchor link", "README.md:3 -> #hello-world" in result.stdout, result.stdout)


def test_broken_file_link(base):
    print("broken file link")
    files = valid_files()
    files["README.md"] = "# Fixture\n\nSee [missing](docs/missing.md).\n"
    root = make_repo(base, "broken-file", files)
    result = run(root)
    check("a missing file fails", result.returncode == 1, result.stdout + result.stderr)
    check("the broken target is named", "broken link to docs/missing.md" in result.stdout, result.stdout)


def test_broken_anchor(base):
    print("broken anchor")
    files = valid_files()
    files["README.md"] = "# Fixture\n\nSee [guide](docs/guide/page.md#no-such-heading).\n"
    root = make_repo(base, "broken-anchor", files)
    result = run(root)
    check("a missing anchor fails", result.returncode == 1, result.stdout + result.stderr)
    check("the broken anchor is named", "broken anchor docs/guide/page.md#no-such-heading" in result.stdout, result.stdout)
    files = valid_files()
    files["docs/guide/page.md"] = "# Page\n\n[self](#gone)\n"
    root = make_repo(base, "broken-self-anchor", files)
    result = run(root)
    check("a missing same-file anchor fails", result.returncode == 1, result.stdout + result.stderr)
    check("the same-file anchor is named", "broken anchor #gone" in result.stdout, result.stdout)


def test_duplicate_heading_anchor(base):
    print("duplicate heading anchor")
    files = valid_files()
    files["README.md"] = "# Fixture\n\nSee [copy](docs/guide/page.md#second-2).\n"
    root = make_repo(base, "duplicate-heading", files)
    result = run(root)
    check("an anchor past the last duplicate fails", result.returncode == 1, result.stdout + result.stderr)
    check("the duplicate anchor is named", "#second-2" in result.stdout, result.stdout)


def test_code_is_ignored(base):
    print("code is ignored")
    files = valid_files()
    files["README.md"] = (
        "# Fixture\n\n```\n[hidden](docs/missing.md)\n```\n\n~~~\n[also hidden](docs/missing.md)\n~~~\n\n"
        "Inline `[hidden](docs/missing.md)` code.\n"
    )
    root = make_repo(base, "code-ignored", files)
    result = run(root)
    check("links in fenced and inline code are ignored", result.returncode == 0, result.stdout + result.stderr)


def test_structure_valid(base):
    print("structure: valid tree")
    root = make_repo(base, "structure-valid", valid_structure_files())
    result = run(root, "--structure")
    check("a valid structure passes", result.returncode == 0, result.stdout + result.stderr)
    check("the success line reports zero orphans", "0 orphans" in result.stdout, result.stdout)
    result = run(root, "--map")
    check("--map starts at the cover", result.stdout.splitlines()[:1] == ["docs/README.md"], result.stdout)
    check("--map reaches the page", "docs/guide/page.md" in result.stdout, result.stdout)


def test_structure_missing_cover(base):
    print("structure: missing cover")
    root = make_repo(base, "structure-no-cover", valid_files())
    result = run(root, "--structure")
    check("a tree without docs/README.md fails", result.returncode == 1, result.stdout + result.stderr)
    check("the missing cover is named", "missing docs/README.md" in result.stdout, result.stdout)


def test_structure_orphan(base):
    print("structure: orphan page")
    files = valid_structure_files()
    files["docs/guide/orphan.md"] = "# Orphan\n"
    root = make_repo(base, "structure-orphan", files)
    result = run(root, "--structure")
    check("an unreachable page fails", result.returncode == 1, result.stdout + result.stderr)
    check("the orphan is named", "docs/guide/orphan.md:1: unreachable from docs/README.md" in result.stdout, result.stdout)


def test_structure_unreferenced_image(base):
    print("structure: unreferenced image")
    files = valid_structure_files()
    files["docs/images/unused.png"] = b"png"
    root = make_repo(base, "structure-image", files)
    result = run(root, "--structure")
    check("an unreferenced image fails", result.returncode == 1, result.stdout + result.stderr)
    check("the image is named", "docs/images/unused.png:1: unreferenced image" in result.stdout, result.stdout)


def test_structure_uppercase_name(base):
    print("structure: uppercase name")
    files = valid_structure_files()
    files["docs/guide/Upper.md"] = "# Upper\n"
    files["docs/guide/README.md"] = "# Guide\n\n- [Page](page.md)\n- [Upper](Upper.md)\n"
    root = make_repo(base, "structure-uppercase", files)
    result = run(root, "--structure")
    check("an uppercase name under docs/ fails", result.returncode == 1, result.stdout + result.stderr)
    check("the name is named", "name is not kebab-case: Upper.md" in result.stdout, result.stdout)


def test_structure_root_markdown(base):
    print("structure: markdown at the docs root")
    files = valid_structure_files()
    files["docs/extra.md"] = "# Extra\n"
    files["docs/README.md"] = "# Docs\n\n- [Page](guide/page.md#hello-world)\n- [Extra](extra.md)\n"
    root = make_repo(base, "structure-root", files)
    result = run(root, "--structure")
    check("a markdown file at the docs root fails", result.returncode == 1, result.stdout + result.stderr)
    check("the file is named", "docs/extra.md:1: markdown file at the docs root" in result.stdout, result.stdout)


def main():
    if not TOOL.exists():
        print(f"tool not found: {TOOL}")
        return 1
    base = Path(tempfile.mkdtemp(prefix="check-docs-"))
    try:
        for test in (
            test_valid_tree,
            test_broken_file_link,
            test_broken_anchor,
            test_duplicate_heading_anchor,
            test_code_is_ignored,
            test_structure_valid,
            test_structure_missing_cover,
            test_structure_orphan,
            test_structure_unreferenced_image,
            test_structure_uppercase_name,
            test_structure_root_markdown,
        ):
            test(base)
    finally:
        shutil.rmtree(base, ignore_errors=True)
    if failures:
        print(f"\ndocs checker test: FAIL ({len(failures)} case(s))")
        for failure in failures:
            print(f"  - {failure}")
        return 1
    print("\ndocs checker test: OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
