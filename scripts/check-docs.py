#!/usr/bin/env python3
"""Check relative links, heading anchors and the docs/ tree structure.

Default mode checks every tracked Markdown file (git ls-files): each relative
link and image target exists, and each anchor on a Markdown target matches a
GitHub heading slug (duplicated headings take a -1, -2 suffix) or an explicit
<a id="..."> / <a name="..."> alias. Fenced code blocks and inline code are
ignored.

--structure also checks the docs/ tree: docs/README.md exists, every
docs/**/*.md is reachable from it, no other .md sits at the docs/ root,
names under docs/ are kebab-case, and every file under docs/images/ is
referenced.

--map prints the reachable tree from docs/README.md. --inbound FILE lists
the links into FILE as origin:line -> #anchor. --external (manual only,
never in CI) probes https links and reports without failing. --root DIR
points the checker at another tree (used by the tests); without it the
repository root is detected with git.
"""

import argparse
import os
import re
import subprocess
import sys
import unicodedata
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

FENCE_RE = re.compile(r"^(\s{0,3})(`{3,}|~{3,})(.*)$")
ATX_RE = re.compile(r"^\s{0,3}(#{1,6})\s+(.*?)\s*$")
SETEXT_RE = re.compile(r"^\s{0,3}(=+|-+)\s*$")
CODE_SPAN_RE = re.compile(r"(`+)(.+?)\1")
MD_LINK_RE = re.compile(r"(!?)\[[^\]]*\]\(((?:[^()\\]|\\.|\([^()]*\))*)\)")
HTML_IMG_RE = re.compile(r"<img\b[^>]*\bsrc\s*=\s*(?:\"([^\"]*)\"|'([^']*)')", re.IGNORECASE)
HTML_A_RE = re.compile(r"<a\b[^>]*\bhref\s*=\s*(?:\"([^\"]*)\"|'([^']*)')", re.IGNORECASE)
EXPLICIT_ANCHOR_RE = re.compile(r"<a\b[^>]*(?:\bid|\bname)\s*=\s*(?:\"([^\"]*)\"|'([^']*)')", re.IGNORECASE)
SCHEME_RE = re.compile(r"^[a-zA-Z][a-zA-Z0-9+.-]*:")
KEBAB_RE = re.compile(r"^[a-z0-9]+(-[a-z0-9]+)*$")
KEBAB_FILE_RE = re.compile(r"^[a-z0-9]+(-[a-z0-9]+)*(\.[a-z0-9]+)?$")


def slugify(text):
    kept = []
    for char in text.lower():
        category = unicodedata.category(char)
        if char in ("-", " ") or char == "_" or category[0] in ("L", "M", "N") or category == "Pc":
            kept.append(char)
    return "".join(kept).replace(" ", "-")


def plain_text(raw):
    text = re.sub(r"!\[([^\]]*)\]\([^)]*\)", r"\1", raw)
    text = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", text)
    text = re.sub(r"<[^>]+>", "", text)
    text = re.sub(r"(`+)(.+?)\1", r"\2", text)
    text = re.sub(r"(?<![A-Za-z0-9_])_+|_+(?![A-Za-z0-9_])", "", text)
    text = text.replace("*", "").replace("~", "")
    return text.strip()


def anchors_for_headings(headings):
    anchors = set()
    used = set()
    for heading in headings:
        base = slugify(plain_text(heading))
        candidate = base
        counter = 0
        while candidate in used:
            counter += 1
            candidate = f"{base}-{counter}"
        used.add(candidate)
        anchors.add(candidate)
    return anchors


def strip_inline_code(line):
    return CODE_SPAN_RE.sub("", line)


def link_target(inner):
    inner = inner.strip()
    if not inner:
        return ""
    if inner.startswith("<"):
        end = inner.find(">")
        if end == -1:
            return inner[1:]
        return inner[1:end]
    return inner.split()[0]


def extract_links(clean_line):
    found = []
    for match in MD_LINK_RE.finditer(clean_line):
        found.append((link_target(match.group(2)), bool(match.group(1))))
    for pattern in (HTML_IMG_RE, HTML_A_RE):
        for match in pattern.finditer(clean_line):
            target = match.group(1) if match.group(1) is not None else match.group(2)
            found.append((target or "", pattern is HTML_IMG_RE))
    return found


def scan_page(text):
    headings = []
    explicit = []
    links = []
    fence_char = ""
    fence_len = 0
    previous = ""
    for number, raw_line in enumerate(text.splitlines(), start=1):
        line = raw_line.rstrip("\r\n")
        fence = FENCE_RE.match(line)
        if fence_char:
            if fence and fence.group(2)[0] == fence_char and len(fence.group(2)) >= fence_len and not fence.group(3).strip():
                fence_char = ""
            previous = ""
            continue
        if fence and not (fence.group(2)[0] == "`" and "`" in fence.group(3)):
            fence_char = fence.group(2)[0]
            fence_len = len(fence.group(2))
            previous = ""
            continue
        clean = strip_inline_code(line)
        atx = ATX_RE.match(line)
        if atx and atx.group(2).strip():
            headings.append(re.sub(r"\s+#+\s*$", "", atx.group(2)))
        elif SETEXT_RE.match(line) and previous.strip() and not previous.lstrip().startswith(("#", "-", "*", ">", "|")):
            headings.append(previous.strip())
        for match in EXPLICIT_ANCHOR_RE.finditer(clean):
            anchor = match.group(1) if match.group(1) is not None else match.group(2)
            if anchor:
                explicit.append(anchor)
        for target, is_image in extract_links(clean):
            links.append((number, target, is_image))
        previous = line
    return headings, explicit, links


def detect_root(argument):
    if argument:
        return Path(argument).resolve()
    try:
        result = subprocess.run(
            ["git", "rev-parse", "--show-toplevel"],
            capture_output=True,
            text=True,
            timeout=15,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired):
        result = None
    if result is not None and result.returncode == 0 and result.stdout.strip():
        return Path(result.stdout.strip()).resolve()
    return Path(__file__).resolve().parent.parent


def tracked_pages(root):
    try:
        result = subprocess.run(
            ["git", "ls-files"],
            cwd=str(root),
            capture_output=True,
            text=True,
            timeout=60,
            check=False,
        )
    except (OSError, subprocess.TimeoutExpired):
        result = None
    if result is not None and result.returncode == 0:
        return sorted(line for line in result.stdout.splitlines() if line.lower().endswith(".md"))
    pages = []
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = [name for name in dirnames if name != ".git"]
        for name in filenames:
            if name.lower().endswith(".md"):
                pages.append(Path(dirpath, name).relative_to(root).as_posix())
    return sorted(pages)


def norm_absolute(path):
    return Path(os.path.normpath(str(path)))


def classify(raw_target, source_abs, root):
    target = raw_target.strip()
    if not target:
        return ("skip", None, "")
    if SCHEME_RE.match(target) or target.startswith("//"):
        return ("external", None, "")
    path_part, _, fragment = target.partition("#")
    path_part = path_part.split("?", 1)[0]
    fragment = urllib.parse.unquote(fragment)
    decoded = urllib.parse.unquote(path_part)
    if decoded == "":
        return ("relative", source_abs, fragment)
    if decoded.startswith("/"):
        resolved = norm_absolute(root / decoded.lstrip("/"))
    else:
        resolved = norm_absolute(source_abs.parent / decoded)
    return ("relative", resolved, fragment)


def load_pages(root, pages):
    records = []
    anchors = {}
    findings = []
    for rel in pages:
        path = root / rel
        try:
            text = path.read_text(encoding="utf-8", errors="replace")
        except OSError as error:
            findings.append(f"{rel}:1: cannot read file ({error})")
            continue
        headings, explicit, links = scan_page(text)
        page_anchors = anchors_for_headings(headings) | set(explicit)
        anchors[norm_absolute(path)] = page_anchors
        records.append({"rel": rel, "abs": norm_absolute(path), "links": links})
    return records, anchors, findings


def resolve_links(root, records):
    resolved_all = []
    relative_count = 0
    for record in records:
        for number, raw_target, is_image in record["links"]:
            kind, resolved, fragment = classify(raw_target, record["abs"], root)
            if kind != "relative":
                resolved_all.append((record, number, raw_target, kind, resolved, fragment, is_image))
                continue
            relative_count += 1
            resolved_all.append((record, number, raw_target, kind, resolved, fragment, is_image))
    return resolved_all, relative_count


def check_links(root, resolved_all, anchors):
    findings = []
    for record, number, raw_target, kind, resolved, fragment, is_image in resolved_all:
        if kind != "relative":
            continue
        if not resolved.exists():
            findings.append(f"{record['rel']}:{number}: broken link to {raw_target}")
            continue
        if fragment and resolved.suffix.lower() == ".md" and resolved.is_file():
            if fragment not in anchors.get(resolved, set()):
                findings.append(f"{record['rel']}:{number}: broken anchor {raw_target}")
    return findings


def docs_pages(root, records):
    docs_dir = norm_absolute(root / "docs")
    return [record for record in records if record["abs"].is_relative_to(docs_dir)]


def reachable_pages(root, records, resolved_all):
    by_abs = {record["abs"]: record for record in records}
    outgoing = {}
    for record, number, raw_target, kind, resolved, fragment, is_image in resolved_all:
        if kind != "relative" or is_image:
            continue
        dest = resolved
        if dest.is_dir():
            candidate = norm_absolute(dest / "README.md")
            if candidate in by_abs:
                dest = candidate
        if dest in by_abs:
            outgoing.setdefault(record["abs"], []).append(dest)
    cover = norm_absolute(root / "docs" / "README.md")
    seen = []
    visited = set()
    stack = [cover] if cover in by_abs else []
    while stack:
        current = stack.pop()
        if current in visited:
            continue
        visited.add(current)
        seen.append(current)
        for following in outgoing.get(current, []):
            if following not in visited:
                stack.append(following)
    return visited, outgoing, by_abs


def walk_docs(root):
    docs_dir = root / "docs"
    dirs = []
    files = []
    if docs_dir.is_dir():
        for dirpath, dirnames, filenames in os.walk(docs_dir):
            dirnames.sort()
            for name in sorted(dirnames):
                dirs.append(Path(dirpath, name).relative_to(root).as_posix())
            for name in sorted(filenames):
                files.append(Path(dirpath, name).relative_to(root).as_posix())
    return dirs, files


def check_structure(root, records, resolved_all):
    findings = []
    docs_dir = root / "docs"
    cover = docs_dir / "README.md"
    if not cover.is_file():
        findings.append("docs/README.md:1: missing docs/README.md")
    for record in docs_pages(root, records):
        rel = record["rel"]
        if "/" not in rel[len("docs/"):] and rel != "docs/README.md":
            findings.append(f"{rel}:1: markdown file at the docs root (only README.md belongs there)")
    dirs, files = walk_docs(root)
    for rel in dirs:
        part = rel.split("/")[-1]
        if not KEBAB_RE.match(part):
            findings.append(f"{rel}:1: name is not kebab-case: {part}")
    for rel in files:
        name = rel.split("/")[-1]
        if name != "README.md" and not KEBAB_FILE_RE.match(name):
            findings.append(f"{rel}:1: name is not kebab-case: {name}")
    visited, outgoing, by_abs = reachable_pages(root, records, resolved_all)
    orphans = 0
    if cover.is_file():
        for record in docs_pages(root, records):
            if record["abs"] not in visited:
                orphans += 1
                findings.append(f"{record['rel']}:1: unreachable from docs/README.md")
    referenced = set()
    for record, number, raw_target, kind, resolved, fragment, is_image in resolved_all:
        if kind == "relative" and resolved is not None:
            referenced.add(resolved)
    images_dir = docs_dir / "images"
    if images_dir.is_dir():
        for dirpath, dirnames, filenames in os.walk(images_dir):
            dirnames.sort()
            for name in sorted(filenames):
                path = Path(dirpath, name)
                if norm_absolute(path) not in referenced:
                    orphans += 1
                    rel = path.relative_to(root).as_posix()
                    findings.append(f"{rel}:1: unreferenced image")
    return findings, orphans, visited, outgoing, by_abs


def print_map(root, records, resolved_all):
    cover = norm_absolute(root / "docs" / "README.md")
    if not cover.is_file():
        print("docs/README.md:1: missing docs/README.md")
        return 1
    visited, outgoing, by_abs = reachable_pages(root, records, resolved_all)
    printed = set()

    def show(path, depth):
        if path in printed:
            return
        printed.add(path)
        rel = by_abs[path]["rel"] if path in by_abs else path.relative_to(root).as_posix()
        print("  " * depth + rel)
        for following in outgoing.get(path, []):
            show(following, depth + 1)

    show(cover, 0)
    return 0


def print_inbound(root, records, resolved_all, argument):
    wanted = Path(argument)
    target = norm_absolute(wanted if wanted.is_absolute() else root / wanted)
    for record, number, raw_target, kind, resolved, fragment, is_image in resolved_all:
        if kind == "relative" and resolved == target:
            print(f"{record['rel']}:{number} -> #{fragment}")
    return 0


def probe_external(url):
    request = urllib.request.Request(url, method="HEAD", headers={"User-Agent": "check-docs"})
    try:
        with urllib.request.urlopen(request, timeout=10) as response:
            return str(response.status)
    except urllib.error.HTTPError as error:
        if error.code not in (405, 501):
            return str(error.code)
    except Exception as error:
        return f"error: {error}"
    try:
        get_request = urllib.request.Request(url, method="GET", headers={"User-Agent": "check-docs"})
        with urllib.request.urlopen(get_request, timeout=10) as response:
            response.read(1024)
            return str(response.status)
    except urllib.error.HTTPError as error:
        return str(error.code)
    except Exception as error:
        return f"error: {error}"


def check_external(resolved_all):
    for record, number, raw_target, kind, resolved, fragment, is_image in resolved_all:
        target = raw_target.strip()
        if target.lower().startswith(("https://", "http://")):
            print(f"{record['rel']}:{number}: {target} -> {probe_external(target)}")


def main(argv=None):
    parser = argparse.ArgumentParser(description="Check relative links, heading anchors and the docs/ tree.")
    parser.add_argument("--root", help="tree to check (default: the git repository root)")
    parser.add_argument("--structure", action="store_true", help="also check the docs/ tree structure")
    parser.add_argument("--map", action="store_true", help="print the reachable tree from docs/README.md")
    parser.add_argument("--inbound", metavar="FILE", help="list the links into FILE as origin:line -> #anchor")
    parser.add_argument("--external", action="store_true", help="probe https links (manual only, never fails)")
    args = parser.parse_args(argv)
    root = detect_root(args.root)
    pages = tracked_pages(root)
    records, anchors, findings = load_pages(root, pages)
    resolved_all, relative_count = resolve_links(root, records)
    if args.inbound:
        return print_inbound(root, records, resolved_all, args.inbound)
    if args.map:
        return print_map(root, records, resolved_all)
    findings = findings + check_links(root, resolved_all, anchors)
    orphans = 0
    if args.structure:
        structure_findings, orphans, visited, outgoing, by_abs = check_structure(root, records, resolved_all)
        findings = findings + structure_findings
    if args.external:
        check_external(resolved_all)
    if findings:
        for finding in findings:
            print(finding)
        return 1
    line = f"docs: OK ({len(records)} pages, {relative_count} relative links, 0 broken"
    if args.structure:
        line += ", 0 orphans"
    print(line + ")")
    return 0


if __name__ == "__main__":
    sys.exit(main())
