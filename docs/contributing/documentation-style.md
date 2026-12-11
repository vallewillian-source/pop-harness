# Documentation style guide

This guide is the convention set for everything under `docs/`: where a page goes, how it is shaped, and
how links and headings stay valid. It applies to new pages and to any page a pull request rewrites. The
checker `scripts/check-docs.py` enforces the parts that can be checked by a program; this guide covers the
rest. See [`CONTRIBUTING.md`](../../CONTRIBUTING.md) for the repository rules around it.

## Placement

Pick the section by the reader's need, following the Diataxis model:

| Need | Section | For whom |
|---|---|---|
| Learn by doing a first run | `getting-started/` | evaluator |
| Do a task step by step | `guides/` | operator, integrator |
| Look a fact up | `reference/` | integrator, contributor |
| Understand how it works and why | `concepts/` | architect, operator |
| Maintain the project | `contributing/` | contributor |
| Decisions, measurements, retired material | `project/` | architect, maintainer |

A page is assigned by its dominant content; mixed pages are not split for purity. Add a new page to its
section `README.md` index in the same pull request, so no page is unreachable from `docs/README.md`.

## Names

- File and folder names under `docs/` are lowercase kebab-case (`channel-contract.md`, `images/console/`).
- A folder index is `README.md`; GitHub renders it as the folder view, so folders need no other index file.
- Do not use tool-reserved names such as `SUMMARY.md`.
- Root community files keep their upper-case names (`README.md`, `CONTRIBUTING.md`, `CHANGELOG.md`).

## Page shape

- One `#` title, in sentence case.
- An opening of one to three sentences that says what the page covers and for whom.
- An optional one-line `Code:` pointer to the source of truth.
- No YAML front matter: GitHub renders it as a table and nothing consumes it.
- No hand-written table of contents: GitHub's outline button and the section `README.md` files are the
  navigation.
- A "Limitations" section closes the page when there are limitations.

## Headings and anchors

- Headings are in sentence case and carry no task IDs. A task ID may appear once in a history note or a
  commit reference, never as the identifying part of a heading.
- A page that already has numbered sections keeps its numbers, because other documents cite them as
  "section N". New pages do not number their sections, and numbering is never duplicated.
- GitHub turns a heading into an anchor by lowercasing it, removing punctuation and replacing spaces with
  hyphens; a duplicated heading takes a `-1`, `-2` suffix. Links use that anchor form.
- A heading that other pages link to is renamed only together with its inbound links in the same change,
  or it keeps an alias on the line above it: `<a id="old-anchor"></a>`. Run
  `python3 scripts/check-docs.py --inbound <file>` to list the links into a file before renaming a heading.

## Links

- Relative links carry the `.md` extension and, when they point at a section, the heading anchor.
- Link to a heading instead of writing a section number in new text. Existing section numbers stay valid
  citations for old text.
- Absolute `https://` links are only for external sites. Code is cited as a repository path in backticks
  or as a relative link.
- Every relative link and image target must exist, and every anchor must resolve. The checker verifies
  both on every pull request.

## Images

- Images live under `docs/images/<section>/` with kebab-case names, and every image is referenced by at
  least one page.
- Alt text describes what the image shows. PNG or WebP, normally under 500 KB.
- Task evidence such as regression captures belongs in the pull request description, not in the tree.

## Facts

- A measured number carries its date, commit and environment. When something was not verified, the page
  says so explicitly instead of implying a result.
- Documentation changes in the same pull request as the behaviour it describes, with a code reference for
  factual corrections.

## Language

- English only, with the domain terms of [`docs/reference/glossary.md`](../reference/glossary.md). Product text in another
  language lives only in the Console translation catalogue.
- Terms are used with the spelling the glossary defines; a new term is added to the glossary with its
  definition.

## Public repository

- No private hostnames, credentials, customer data or private product names in new or rewritten lines.
- Local throwaway paths are not evidence and are not published; a measurement is cited by date, commit and
  environment instead.

## Review and the checker

- Run `python3 scripts/check-docs.py` before opening the pull request. It checks every tracked Markdown
  file and exits non-zero on the first broken link or anchor class it finds, printing `path:line` for
  each finding.
- `python3 scripts/check-docs.py --structure` also checks the `docs/` tree: the cover page exists, every
  page is reachable from it, only `README.md` sits at the `docs/` root, names are kebab-case, and every
  image is referenced.
- `python3 scripts/check-docs.py --map` prints the reachable tree for a one-glance review.
- `python3 scripts/check-docs.py --external` probes `https://` links with a timeout and only reports; it
  is manual and never runs in CI.
- The checker's own test is `python3 scripts/tests/test-check-docs.py`.
- Reviewers check placement, the section index entry, and that no page became unreachable.
