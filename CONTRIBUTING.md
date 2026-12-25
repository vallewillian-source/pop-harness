# Contributing to POP Harness

Thanks for wanting to help. This guide explains how to set up your environment, what to run before opening
a pull request, and what we expect from a contribution. If anything here is confusing or out of date, that
is already a useful contribution: open an issue or fix the text.

By taking part, you agree to the [Code of Conduct](CODE_OF_CONDUCT.md).

> **Language.** Documentation, code, identifiers, tests, product text (error messages, log text, prompts, test
> data) and the names the outside sees are in English; issues, pull requests and discussions are in English too.
> End-user text lives in locale catalogues: the Console (`console/src/i18n/pt-BR/`), the desktop app
> (`desktop/src/i18n/pt-BR/`), the mobile app in development (`mobile/src/i18n/pt-BR/`) and the model-facing
> prompt locales under `crates/*/src/locales/`, plus the vocabulary and external-contract files listed in the
> [Language policy](AGENTS.md#language-policy). Some published names and examples still use Portuguese today
> (for example the tool names `consultar_base` and `buscar_produto`, the provider identifier
> `openai_compativel` and slugs in the CLI samples) and will be renamed in a later release; do not add new
> Portuguese names outside those catalogues.

## Before you start

| I want to... | Do this |
|---|---|
| Report a bug | Open a [bug issue](https://github.com/vallewillian-source/pop-harness/issues/new/choose) with steps to reproduce. |
| Suggest an improvement | Open a proposal issue **before** writing code, so we can agree on the design. |
| Ask a usage question | Use [Discussions](https://github.com/vallewillian-source/pop-harness/discussions). See [`SUPPORT.md`](SUPPORT.md). |
| Report a security flaw | Do **not** open a public issue. Follow [`SECURITY.md`](SECURITY.md). |
| Fix something small (typo, test, docs) | Open the pull request directly. |
| Pick a task | Look for issues labelled `good first issue` and `help wanted`. Comment that you are taking it, so nobody duplicates the work. |

Changes that alter an **API contract, a file format, the database schema or the design of a module** need
an issue approved by a maintainer before the pull request. This is so you do not spend time in a direction
we cannot accept.

## Set up the environment

You need Linux, a C compiler (`gcc` or `clang`) and [rustup](https://rustup.rs). The Rust version
(`1.100.0`) is pinned in `rust-toolchain.toml`, and `rustup` installs it on first use.

```bash
git clone https://github.com/<your-user>/pop-harness.git
cd pop-harness
cargo build --workspace
```

Verification tools (once):

```bash
cargo install cargo-deny cargo-audit cargo-nextest --locked
```

To work on the Console (React and TypeScript) you also need Node 22.18 or newer and pnpm. See
[`DEVELOPMENT.md`](DEVELOPMENT.md).

## What to run before opening a pull request

The command is:

```bash
bash scripts/ci-fast.sh
```

It mirrors the job GitHub runs on the pull request. By default it runs in changed scope: `cargo fmt --check`,
the docs link checker and its test, and the guard that fails when the change adds a private product name,
always; `cargo clippy` with `-D warnings`, the Rust tests through `cargo nextest` (with no separate build
step), and the doc tests for the crates the change touched plus their dependents in the workspace; the
comments, glossary, names and English gates always run; and, only
when `console/**` or the API routes changed, the Console type check, component tests and API client check.
A manifest, lockfile, toolchain, or outside-a-crate change widens the Rust checks to the whole workspace, a
`console/**`-only change skips them, and a docs-only change runs only the formatting, docs, public-name and
gate checks. It ends with one line, `CI-FAST: OK (scope=changed, crates=N)` or the steps that failed. GitHub CI
always runs the full test run, split into six shards plus one job for the slowest test;
`bash scripts/ci-fast.sh --full` runs the same whole-workspace selection locally in one pass.

Before a release, and in the weekly workflow, run the full suite instead; it adds the Console bundle, the
comment, glossary, name and English gates with their tests, the model RAM measurement, the ARM64 check,
`cargo deny` and `cargo audit`:

```bash
bash scripts/ci.sh
```

To iterate faster, run only what you touched:

```bash
cargo test --locked -p poph-retention          # one crate
cargo fmt --all                                 # format
cargo clippy --workspace --all-targets -- -D warnings
```

Some contract tests depend on files from outside this repository (the Element frontend) and are ignored by
default. If you have those files, run `cargo test -p poph-matrix --test contract_frontend -- --ignored`
with `POPH_ELEMENT_CONTRACT` pointing to the Element contract module of the frontend.

## Project rules

These rules come from decisions already made and are explained in [`AGENTS.md`](AGENTS.md) and
[`docs/project/decisions.md`](docs/project/decisions.md).

- **Secrets never leak.** Keys come only from the environment and never go into a file, log, error
  message, API response or test with a real value. Use the `Sensitive` type for any sensitive value that
  passes through a log or error, and test with a canary value.
- **Isolation between orgs.** Every business table has `org_id` and every access filters by it. New code
  that reads or writes org data needs a test proving that org A cannot reach org B.
- **Layers.** `poph-types` depends on no internal crate; capability crates do not import `poph-server` or
  `poph`; `poph-agent` does not import `poph-matrix`. The table is in `AGENTS.md`. Cargo prevents cycles
  but not the direction of the layers: check it yourself when adding a dependency.
- **Database migrations.** Create a new file in `crates/poph-store/migrations/harness/NNNN_name.sql` and
  register it in `crates/poph-store/src/migrations.rs` with the next number. **Never edit a published
  migration.** Changes are additive.
- **API contract.** Do not edit `console/src/api/schema.d.ts` by hand: it is generated by `poph openapi`.
  After changing a route, run `bash console/gen-api.sh`. CI fails if the file diverges from the server.
- **No `unsafe`.** The workspace uses `unsafe_code = "forbid"`.
- **New dependencies.** Each new crate needs a justification in the pull request and must pass
  `cargo deny` (permissive licences, no OpenSSL, crates.io registry only). Fewer dependencies is better.
- **The Jev chooses, the code validates.** A Jev failure must never become an effect. See `docs/concepts/jev.md`.
- **Documentation with the code.** If your pull request changes a behaviour, update the matching document
  in `docs/` in the same commit. Follow the
  [documentation style guide](docs/contributing/documentation-style.md) and run
  `python3 scripts/check-docs.py` before opening the pull request: it fails on a broken relative link or
  heading anchor in any tracked Markdown file.
- **Console.** No card inside a card, loading, empty and error states on every screen, and action buttons
  disabled while the request runs. See `console/UX_SPEC.md`.

## Working on one module at a time

A module is the unit of change: one crate, the Console, `scripts/`, or the workspace root. One module
per pull request, and no unrelated fix riding along. Large modules are split by directory, not by taste.

**The contract is the gate.** Before asking for review, run:

```bash
bash scripts/contracts.sh compare
```

It has to print `0 differences` and exit `0`. It compares the external contract — the OpenAPI document,
the `--help` of every command, the schema of a fresh and of an upgraded database, the JSON of the read
routes, `poph.toml`, the metric names, the example flow scripts with their IR, the plugin protocol and
the backup format — against the baseline in `tests/contracts/base/`, whose `README.md` explains how to
recapture it. A difference fails the task even with the tests green: changing the contract is a decision
taken before the code, not after. When a published description cannot be reproduced as an attribute,
return the change instead of deleting the description.

Identifiers of a module are renamed in a single pass: the identifiers and the file and module names of that
module go in the same pull request, and that module leaves the pull request with the gates and the contract
green. Do not split the work into a names pass and a later pass.

Renaming a module:

1. `bash scripts/rename.sh --map <file>` applies a map (`old<TAB>new` or `old -> new`) through `rust-analyzer`
   for Rust and the TypeScript language service for the Console, including file and module names. A pair that the
   tool cannot finish is undone.
2. `bash scripts/check-names.sh <paths>` prints nothing when the module is clean, and
   `bash scripts/contracts.sh compare` prints `0 differences`.

`scripts/pending-names.txt` belongs to whoever closes the wave of modules, not to the author of one module: an
author leaves it alone. The closing commit regenerates it with `--update-pending`, together with CI and the
contract over the whole tree. A list only shrinks: a module that closes never comes back as pending.

The rule already applies to new code, including work in progress: a module that has not been renamed yet does
not license a new Portuguese identifier. When the tools cannot do a rename safely — a word of the flow language,
text inside a string, a name the language tool cannot rename — do not do it by hand: describe the case and
leave that rename out of the pull request.

## Code style

- Rust: `cargo fmt` and `clippy -D warnings`. Typed errors with `thiserror`; no `unwrap` or `expect` on a
  production path except for invariants documented in `docs/`.
- Domain names in English (`conversation`, `turn`, `org`). `docs/reference/glossary.md` defines the domain terms and
  `scripts/glossary-map.txt` is the Portuguese term dictionary the name gate reads.
- No comments. Code and configuration carry none: a decision that needs explaining goes into `docs/` and is linked
  from the pull request. The only exceptions are the shebang and a directive that breaks the tool if it goes
  (`# noqa`, `# type: ignore`, coverage ignore markers), each one listed in `scripts/allow-comments.txt` with the
  reason.
- `bash scripts/check-comments.sh` enforces it: a comment outside `scripts/allow-comments.txt` fails the gate,
  and so does an exception that no longer matches any comment. `bash scripts/check-comments.sh <paths>` checks one
  module and prints nothing when it is clean. A local file the repository does not publish (anything under
  `.git/info/exclude`) is out of the gate.
- `bash scripts/check-names.sh` enforces the identifier rule: a Portuguese word of `scripts/glossary-map.txt`
  (plural, feminine and verb forms included) fails the gate unless the identifier is a published name or one of the
  exceptions of `scripts/allow-names.txt`. A module not renamed yet stays in `scripts/pending-names.txt`, one line
  per file with its module and the number of identifiers, generated by
  `bash scripts/check-names.sh --update-pending` in the commit that closes the wave; a listed file that became clean fails, and so does one extra
  identifier in a listed file. Strings are not read, so product text never trips it.
- Tests live next to the code they cover. A new test must fail without your change.

## Commit messages

We use [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/), with the crate or area as
the scope:

```
feat(poph-store): filter conversations by customer
fix(poph-evolution): ignore message event without external id
docs(cluster): explain reloading the map without a restart
```

Prefer small commits that compile. A pull request should do one thing.

## Open the pull request

1. Fork and create a branch from `main` (`feat/short-name` or `fix/short-name`).
2. Run `bash scripts/ci-fast.sh` and confirm it passed.
3. Open the pull request and fill in the template. Say **what changes in practice**, **how you tested**
   and what you did **not** check.
4. Answer reviews in the thread. A maintainer may ask for changes or explain why we will not accept it;
   it is not personal.

We reply as maintainers have time. If a pull request sits for too long, feel free to nudge it in the thread.

### Origin and licence of contributions

The project is distributed under the [AGPL-3.0-or-later](LICENSE). By submitting a contribution you state
that you have the right to submit it and that it comes in under that licence. We use the
[Developer Certificate of Origin](https://developercertificate.org/) for this: sign off every commit with
`git commit -s`, which adds the line `Signed-off-by: Your Name <you@example.org>`.

## Contributions made with AI assistance

We accept them. You remain responsible for what you submit: read, run and understand what the tool wrote,
check that it did not copy code under an incompatible licence, and do not include anything you cannot
relicense under the AGPL. [`AGENTS.md`](AGENTS.md) describes the code map and working rules for agents and
people.

## Recognition

Contributors appear in the git history and in the release notes of each version in
[`CHANGELOG.md`](CHANGELOG.md).
