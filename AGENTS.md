# AGENTS.md — POP Harness (Rust)

Code map for whoever (person or AI agent) is going to change this project. Also read
[`CONTRIBUTING.md`](CONTRIBUTING.md) for the contribution flow. To install, configure and run, read the
[`README.md`](README.md).

## Language policy

The rule is that every artifact in this repository is in English: the code and its identifiers, the
documentation, the product text the binary prints (error messages, log text, the Jev and agent prompts, test
data) and every published name (tables, columns, indexes, triggers, routes, `operationId`s, JSON fields,
`poph.toml` keys, CLI commands and flags, environment variables, metric names, plugin protocol terms and the
words of the flow language). The only Portuguese allowed is the Console translation catalogue,
`console/src/i18n/pt-BR/`, the desktop translation catalogue, `desktop/src/i18n/pt-BR/`, the mobile translation catalogue, `mobile/src/i18n/pt-BR/`, the
model-facing prompt locale catalogues under `crates/*/src/locales/`,
their fixtures under `crates/*/tests/fixtures/locales/` and `console/src/i18n/prompt/` (Portuguese and
Spanish product text for the assistant model lives only in those paths), plus the data sets that are not product text and are listed in
`scripts/check-english.py` as `EXCEPTION_PATHS` or `EXCLUDED_PREFIXES`: the rename dictionaries and the
gate tooling that reads them, the external Jev wire fixture, the Element UI automation selectors, the
frozen embedding fixture and the raw model output recorded as benchmark data under `bench/runs/gate/`.
Those files are vocabulary or external contract data; they are not a licence to write Portuguese prose
anywhere else. This section is the single statement of the policy; every other
document references it.

The names became English in one direction. There is no alias, no dual field and no compatibility shim: a
database created before the rename is not migrated, and a flow script (`.star`) written before it is not
migrated. Both are rebuilt against the current names. The release note is in [`CHANGELOG.md`](CHANGELOG.md),
and [`docs/reference/glossary.md`](docs/reference/glossary.md) defines the domain terms in English.

Two gates enforce the policy and track the remaining work. `bash scripts/check-english.sh` fails on Portuguese
outside the paths named above. `bash scripts/check-names.sh` fails on a Portuguese identifier: the words of
`scripts/glossary-map.txt`, with their inflections, are refused outside `scripts/allow-names.txt`, the closed
list of exceptions (words spelled the same in both languages, product names and the published examples), and
outside `scripts/pending-names.txt`, the files still to be renamed, one line per file with its module and the
count; each module task shrinks that list with `bash scripts/check-names.sh --update-pending` on the
commit that renames it. Strings are never read, so product text is out of it.

POP Harness is independent of POP Atende. Nothing in the workspace imports POP Atende code: mentions of it
are only in documentation and test names.

This directory is **its own Git repository** (`github.com/vallewillian-source/pop-harness`), used as a
submodule by whoever consumes it. Commit and push of POP Harness happen **in here**; the consuming
repository only stores a pointer to the commit. Before committing, run `bash scripts/ci-fast.sh` and check
that no customer data, machine path or internal document entered the diff.

## Before changing anything

1. Read the document for the subject in `docs/` (list in the "Business rules" section below). The docs
   describe the design and the limits. When the code changes a behaviour, update the document for the same
   subject.
2. Scope and base decisions: `docs/concepts/overview.md` and `docs/project/decisions.md`. Task and acceptance status:
   `ROADMAP.md`. Channel contract: `docs/reference/channel-contract.md`. Decisions about data, API contracts and
   architecture belong to the maintainer; whoever implements does not change them alone. References to
   "PRD §x", "D6" or "HR-xx" in the documents come from the specification removed on 2026-11-21; the
   equivalence is in `docs/concepts/overview.md` §10, and the commit that closed each task cites it.
3. There is no deploy from this project. There is no deploy script here: `scripts/build-dist.sh` only
   produces the local package. Sending to the ARM64 test machine or to production requires explicit
   authorization from the maintainer.

## Rules that apply here

- **The language rule is the policy above.** Documents, code, product text and published names follow the
  "Language policy" section; do not restate the rule elsewhere, reference it. Names keep their exact spelling
  inside code formatting; `docs/reference/glossary.md` defines the domain terms.
- **A published name is the name everywhere.** The English name of a table, route, CLI command, configuration
  key or flow language word is the only name it has: no Portuguese variant, no alias and no compatibility
  shim survives beside it. `scripts/english-names.tsv` records the rename that landed; it is a dictionary for
  the tools, not a table of aliases the product accepts.
- **Code is in English, with no comments.** Identifiers, log keys, test names and code file names are in English.
  Code and configuration carry no comment, so the code has to read on its own; an explanation that would have
  been a comment belongs in the matching document in `docs/`. The only exceptions are the shebang in the first
  line of a script and a directive that breaks the tool if it goes (`# noqa`, `# type: ignore`, coverage ignore
  markers and the like), each one in the versioned allowlist `scripts/allow-comments.txt`, one line per
  exception with the reason. `bash scripts/check-comments.sh` is the gate: a comment outside that list fails,
  and so does an exception that matches nothing. The gate reads what the repository publishes: a file kept only
  on this machine by `.git/info/exclude` is out.
- **Flows are pure in the engine.** `poph-flows` decides and `poph-store` writes. A flow transition is written once, in one transaction, through `Store::executions()` (`apply_transition`). Effects are queued and delivered by the server loop, never by the engine.
- **Secrets never leak.** Keys come only from the environment (`POPH_CIPHER_KEY`, the variable named by
  `llm.key_env`, `TYPESAFE_API_KEY`, `EVOLUTION_API_KEY`, `POPH_CLUSTER_SECRET`). They never go into a file, log, report
  or API response. The `Sensitive` type (in `crates/poph-types/src/secret.rs`) prints `[hidden]` in
  `Debug` and `Display`. Use it for any sensitive value that passes through a log or error.
- **Migrations.** A new migration is a file `crates/poph-store/migrations/harness/NNNN_name.sql`,
  registered in `crates/poph-store/src/migrations.rs` with the next number. Never edit a published migration:
  the file name, the tables, columns and indexes and the SQL itself stay exactly as they are. The runner stores
  the version and the file name, with no checksum of the content (`crates/poph-store/src/migrations.rs`), so a
  database already migrated sees no difference; the proof is the schema of a database migrated from scratch and
  of an old one, identical before and after. The English rename was the one deliberate exception: the migrations
  moved to the English names, and a database created before it is not migrated — build a new one with the server
  or with `poph migrate` (release note in [`CHANGELOG.md`](CHANGELOG.md)). It is applied by `poph migrate` **and
  also by the server** when it opens the database (verified: a new database, with the server starting, already
  came out at version 2 without `poph migrate`).
- **An org token cannot do global actions.** Creating an org, creating or revoking a global token and
  reloading the cluster require a global token. With an org token the API answers `403 forbidden`. With
  no token, `401`.
- **API contract.** Do not edit `console/src/api/schema.d.ts` by hand: it is generated from `poph openapi`
  by `bash console/gen-api.sh`. CI (`verify-api.sh`) fails if the file diverges from the server.
- **Git.** Local commits follow the repository's policy. Push and deploy only with the maintainer's
  authorization.

## Crates (`crates/`)

Names and dependencies come from `cargo metadata` for this workspace, not from memory.

| Crate | What it does | Imports (internal, normal dependencies) |
|---|---|---|
| `poph-types` | Domain types, IDs, errors, contracts, configuration (`config.rs`), `Sensitive` (`secret.rs`) | none (it is the base) |
| `poph-core` | LLM provider client (`llm/` module, OpenAI-compatible provider) | `poph-types` |
| `poph-store` | SQLite storage (`harness.db` and `rag.db`): one writer, WAL readers, migrations, per-org repositories, backup | `poph-types` |
| `poph-rag` | Local embedding (ONNX Runtime, int8), batch queue with a per-org limit, model installation | `poph-types` |
| `poph-files` | File intake: size limit, type from content, blob by hash, PDF/Office text extracted in an isolated process (`poph-extractor` binary) | `poph-types` |
| `poph-jev` | Jev client, gate framework, question batching, decision cache | `poph-types` |
| `poph-flows` | Flows and Cases module. Starlark script → structure (IR) compiler, validator, rules, execution engine, prompt block, diff between revisions and formatter. All pure, no database, no network: the tables live in `poph-store`, the turn wires the engine in `poph-agent`, and the API lives in `poph-server`. Language specification: `docs/reference/flow-language.md`. **Under construction** | `poph-types` and the Starlark library (`starlark`, `blake3` with `pure`). No internal crate other than `poph-types` |
| `poph-plugins` | Supervision of external-process plugins: JSON-lines protocol over stdio, handshake, timeout, restart with backoff | `poph-types` |
| `poph-evolution` | EvolutionAPI (WhatsApp) HTTP client: sending, received media, channel manifest | `poph-types` |
| `poph-media` | Media store for conversation attachments: S3/MinIO client with SigV4 (path-style or virtual-host, 30 s timeouts, no redirects) and the Disk or S3 store (`put`, `get`, `exists`, `delete`, `list`, `head_bucket` availability, object key `<prefix>orgs/<org>/attachments/<sha256>`) | `poph-types` |
| `poph-matrix` | Matrix module: Application Service configuration and secrets; Matrix API client (rooms, events, state, profile, virtual-user registration, `m.space.child`, alias resolution, space hierarchy); virtual users and profile (with `is_ghost`/`eh_bot` for anti-echo); per-conversation room provisioning (deterministic alias, Element metadata, `creating` → `ready`), with persistence injected through the `RoomsPort` port; per-department spaces (department resolution, space creation via the `#dep_<department>` alias, linking to an existing space with a permission check, `m.space.child`/`m.space.parent`/restricted join, batch invites and space swap on transfer), with persistence injected through the `SpacesPort` port; format of mirrored messages; classifier of events received from Synapse (agent reply, agent media or noise, with an enumerated reason). The module's tables live in `poph-store` (`matrix_*`) and `poph-server` implements the port. **`poph-agent` does not import this crate** | `poph-types` |
| `poph-mcp` | MCP server core: rmcp handler, typed tool catalogue with exclusions, OpenAPI-to-JSON-Schema derivation, result shaping, access policy, token-bucket rate limiter and upload validation | `poph-types` |
| `poph-agent` | Hot state: agent configuration cache, per-conversation actor, turn (`turn/`), context window, summary, limits, knowledge base, products, cart | `poph-core`, `poph-files`, `poph-jev`, `poph-rag`, `poph-store`, `poph-types` |
| `poph-retention` | Per-org retention sweep, orphan blobs, dry run (`--dry-run`), audit | `poph-store`, `poph-types` |
| `poph-server` | Admin API (axum), authentication, OpenAPI, embedded Console, cluster, turn input and output, WhatsApp, encryption, the Matrix Application Service receiver (`api/matrix_as.rs`), delivery of the agent's reply to the customer (`matrix_response.rs`, using the atomic operation in `poph-store`), the room notice when that reply fails for good (`matrix_failure_notice.rs`) and the module's composition root (`matrix_beginning.rs`: turns it on, degrades without taking the server down, honours `matrix_orgs` on every cycle and stops in order) | `poph-agent`, `poph-evolution`, `poph-files`, `poph-matrix`, `poph-media`, `poph-plugins`, `poph-rag`, `poph-store`, `poph-types`. `poph-core` only in tests |
| `poph` | The single binary: CLI (clap) and `serve`. One module per command group (`org.rs`, `agent.rs`, `cluster.rs`, `server.rs`...) | almost all of the above |
| `poph-plugin-eco` | Example plugin (reversed text) and template for new plugins | `poph-types`. Only in tests: `poph-agent`, `poph-plugins`, `poph-store` |

### Who may import what

The rule is this table. Cargo prevents cycles, but **there is no automatic check** of the direction of the
layers: there is no dependency-cruiser equivalent in this tree. When adding a dependency between crates,
check it against the table. Two rules the table makes clear:

- `poph-types` depends on no internal crate. Everything starts from it.
- Capability crates (`poph-store`, `poph-rag`, `poph-files`, `poph-jev`, `poph-plugins`,
  `poph-evolution`, `poph-matrix`, `poph-media`, `poph-core`, `poph-flows`) know neither the server nor the CLI.
  `poph-agent` (turn) and `poph-server` (HTTP) put the pieces together.
- `poph-agent` does **not** import `poph-matrix`: the Matrix module is wired by `poph-server` and reads what
  the turn already recorded. If the turn ever needs the module, that goes back to the maintainer first.
- `poph-mcp` depends on `poph-types` only: it never imports `poph-server` or `poph-store`.

## Business rules and where they are

| Subject | Code | Doc |
|---|---|---|
| Turn: from message to reply | `poph-agent/src/turn/`, `poph-server/src/turn_input.rs`, `whatsapp_output.rs` | `docs/concepts/turn.md`, `docs/concepts/input-and-output.md` |
| Concurrency: one actor per conversation, queues, limits | `poph-agent/src/actors.rs`, `limits.rs`, `config_hot.rs` | `docs/concepts/memory-and-concurrency.md` |
| Context and rolling summary | `poph-agent/src/context.rs`, `summary.rs` | `docs/concepts/conversation-summary.md` |
| Knowledge base and hybrid search | `poph-agent/src/knowledge_base.rs`, `poph-rag` | `docs/concepts/knowledge-base.md` |
| Products and `buscar_produto` | `poph-agent/src/products.rs`, `cart.rs` | `docs/concepts/products.md` |
| Files and the agent library | `poph-files`, `poph-agent/src/library.rs` | `docs/concepts/files.md` |
| Jev: gates and fast decisions | `poph-jev/` (`gates.rs`, `engine.rs`, `cache.rs`) | `docs/concepts/jev.md` |
| Authentication: global and org token | `poph-server/src/auth.rs` | `docs/reference/api.md` (Authentication section) |
| Encryption of stored secrets | `poph-server/src/cipher.rs` | `docs/reference/configuration.md` |
| Cluster: map, fingerprint, reload | `poph-server/src/cluster.rs`, `poph/src/cluster.rs`, `poph-types/src/config.rs` | `docs/concepts/cluster.md` |
| Forwarding between instances | `poph-server/src/forwarding.rs` | `docs/concepts/cluster.md` (Forwarding section) |
| History retention | `poph-retention/` | `docs/concepts/retention.md` |
| Automatic close | `poph-server/src/auto_close.rs`, `poph-store` (`auto_close`) | `docs/concepts/inbox.md` §13 |
| Automatic reopen | `poph-store` (`conversations`, `cases`, `boxes`, `messages`) | `docs/reference/data.md` |
| Org backup | `poph-store/src/backup.rs`, `poph-server/src/api/backup.rs` | `docs/reference/backup-format.md` |
| Integration plugins | `poph-plugins/`, `poph-plugin-eco/` | `docs/reference/plugin-protocol.md`, `docs/guides/channel-plugin-example.md` |
| WhatsApp (EvolutionAPI) | `poph-evolution/`, `poph-server/src/evolution.rs` | `docs/guides/whatsapp-evolution.md` |
| Channel contract and turn events | `poph-types/src/integration.rs`, `poph-agent/src/turn/mod.rs` | `docs/reference/channel-contract.md` |
| Matrix Application Service receiver (routes Synapse calls) | `poph-server/src/api/matrix_as.rs` | `docs/reference/api.md` (Application Service section) |
| Agent reply in Element → customer on WhatsApp | `poph-server/src/matrix_response.rs` (on top of `poph-matrix/src/events.rs` and the atomic operation in `poph-store`) | `docs/concepts/input-and-output.md` §10 |
| Room notice when the agent's reply fails for good on WhatsApp | `poph-server/src/matrix_failure_notice.rs` (`FailureNotice`, wired by `matrix_beginning`; table `matrix_failure_notices`, migration `0009`) | `docs/concepts/input-and-output.md` §14, `docs/reference/data.md` §11.6 |
| Per-department spaces (what the agent sees organised in Element) | `poph-matrix/src/spaces.rs` (`SpacesPort` port, implemented by `poph-server` over `store.matrix()`) | `docs/reference/data.md` §11.4 |
| Matrix module wiring in the server (starts, degrades, per-org on/off, ordered stop) | `poph-server/src/matrix_beginning.rs` (composition root; `SpaceStorePort` over `store.matrix()`) | `docs/concepts/input-and-output.md` §13, `docs/reference/api.md` |
| Overview, base decisions, status | (no code) | `docs/concepts/overview.md`, `docs/project/decisions.md`, `ROADMAP.md` |
| Flows and Cases (language, compiler, engine, effects, API and CLI) | `crates/poph-flows/`; `poph-store` (`cases`, `flows`, `flow_*`); `poph-agent` (`turn/flow*.rs`); `poph-server` (`api/cases.rs`, `api/flows.rs`) | `docs/concepts/flows-and-cases.md` (overview, operation, limits); `docs/reference/flow-language.md` (language, IR and diagnostics) |
| Databases, schema and migrations | `poph-store/` (`migrations.rs`, `migrations/harness/`, `writer.rs`) | `docs/reference/data.md` |
| Agents and instructions | `poph-agent/src/composer.rs`, `poph-server/src/api/instructions.rs` | `docs/concepts/agents-and-instructions.md` |
| Desktop app (Tauri 2 shell, local server, data folders, builds) | `desktop/` | `docs/guides/desktop-app.md`, `desktop/README.md` |

When changing the Jev: it chooses, ranks or abstains. The backend validates and executes. A Jev failure
must never become an effect. This principle is in `docs/concepts/jev.md`.

## Console (`console/`)

React, TypeScript, Vite. It is embedded in the binary: `console/dist` enters through `poph-server`'s
`build.rs`. It depends on the design-system package from the public npm registry through the alias in
`console/package.json` (see `ROADMAP.md`).

- `src/api/`: the API access layer. `client.ts` handles transport, the token and the error format
  `{ code, message, details }`. Each area has its own file (`agents.ts`, `operation.ts`...). Types come
  from the generated `schema.d.ts`. When the contract leaves a response body as `unknown` (as in
  `operation.ts`), the types are written by hand in that layer. Do not touch the generated schema.
- `src/screens/`: one screen per file. Each has its component test next to it
  (`AgentChatTest.test.tsx`).
- `src/components/`: dialogs, modals, side menu, top bar. `navigation.ts` has the menu list.
- `src/styles/`: CSS per screen.
- Required states: loading, empty and error. An action button is disabled while the request runs, to
  prevent double submission.
- Token: kept only in memory and in `sessionStorage`. `401` ends the session. `403` does not: it shows the
  call's error.
- Visual: `@sofacoding/sofa-ui`. Background `#151719`, which is what applies to the Console according to
  `console/UX_SPEC.md`. Avoid a card inside a card: it is the maintainer's preference for this Console.
- Adding a screen: an entry in `navigation.ts`, a route in `App.tsx`, and a component test next to it.
- `mobile/`: the Expo app for web and Android that reuses Console modules through the `@console/*`
  alias (single React copy via Metro `disableHierarchicalLookup`); the closed list of shared files is
  enforced by `mobile/scripts/check-shared-imports.mjs`. See [`mobile/README.md`](mobile/README.md).

## Desktop (`desktop/`)

Tauri 2 desktop app for Linux x64, macOS arm64 and Windows x64; it is the only desktop shell.
`core/` is the pure Rust crate (`poph-desktop-tauri-core`), `app/` is the Tauri binary crate
(`poph-desktop-tauri-app`, producing `pop-harness`), `web/` is the TypeScript bridge shims and
`products/<id>/product.json` supplies the identity and server mode. The folder is its own Cargo
workspace (`desktop/Cargo.toml`), excluded from the root workspace. Commands: `bash
desktop/scripts/typecheck.sh`, `bash desktop/scripts/test.sh`, `bash desktop/scripts/build.sh
--product desktop/products/pop-harness --server-bin <dir> --output <dir>` and `bash
desktop/scripts/smoke.sh`. CI jobs `Desktop` (Linux) and `desktop-portability` (macOS and Windows)
run on `desktop/**` changes; `desktop-release.yml` is manual and publishes nothing. Details:
`docs/guides/desktop-app.md` and `desktop/README.md`.

## Tests and CI

The proof of a pull request is the fast suite, the local mirror of the `fast` job of
`.github/workflows/ci.yml`:

```bash
bash scripts/ci-fast.sh          # changed scope by default
bash scripts/ci-fast.sh --full   # the whole workspace
```

The default scope runs the changed-path scope against the base commit, `cargo fmt --check`, the docs link
checker and its test, the comments, glossary, names and English gates, and the guard that fails on a private product name added by the change
(`scripts/check-private-names.sh`: its patterns come from the `PRIVATE_NAMES` repository secret or from
`~/.config/pop-harness/private-names.txt`, never from the repository, and without the list it prints one line
and passes, so a pull request from a fork is not blocked), always; `cargo clippy --all-targets -D warnings`,
the Rust tests with `cargo nextest` and no separate build step (the tests compile what they need), and the
doc tests only for the crates the change touched and their reverse dependents in the workspace; and, only
when `console/**` or `crates/poph-server/src/api/**` changed, the Console type check, the component tests
and the API client check. A change to a manifest, `Cargo.lock`, the toolchain, or a file outside a crate
widens the Rust checks to the whole workspace; a `console/**`-only change skips them, and a docs-only change
runs only the formatting, docs, public-name and gate checks. `--full` runs clippy, the tests and the doc tests
over the whole workspace, as CI does. It ends with one line: `CI-FAST: OK (scope=changed, crates=N)` (or
`scope=full`), or the steps that failed.

`cargo nextest` is what makes the suite fit the budget: the test bodies are the expensive part and nextest
runs the test binaries side by side instead of one binary at a time. `.config/nextest.toml` pins four test
threads, the same parallelism a four-core runner gives, so a workstation sees the same timing as CI; CI
splits the same run into six shards (`--partition count:N/6`), with the org-isolation sweep over every
published operation in a job of its own because it alone takes more than two minutes; every job must pass.

Before a release and once a week, the full suite:

```bash
bash scripts/ci.sh
```

Order: cache pruning (`clean-cache.sh`), Console bundle build, API client check, Console tests
(`console/scripts/test.sh`), the comment, glossary, name and English gates with their tests, formatting
(`cargo fmt --check`), clippy with `-D warnings`, build, Rust tests (`cargo test --workspace`), model RAM
test, aarch64 check of the crates without C, `cargo deny` and `cargo audit`. The same checks run in the
`CI Full` workflow (`.github/workflows/ci-full.yml`), on the weekly schedule, on `workflow_dispatch` and on a
pull request that touches `Cargo.lock` or `deny.toml`. That workflow also compiles the workspace once
(clippy targets and test binaries) to refresh the build cache the fast jobs restore: same `shared-key: rust`.

A pull request runs the fast job once and a new push cancels the run in progress; a push to `main` does not
re-run the checks.

Skips without the Console installed: the Console steps (bundle, type check, API client and tests) declare
themselves skipped when `console/node_modules` does not exist, and exit with 0. That is in the scripts.

Smaller commands:

- One crate: `cargo test --locked -p poph-retention`.
- One component test: `cd console && npx vitest run src/screens/Operation.test.tsx`.
- All Console tests: `cd console && pnpm run testar`.
- The Rust suite the CI way: `cargo nextest run --workspace --locked`.
- Model RAM measurement, which is `#[ignore]`: `cargo test --locked -p poph-rag --test ram -- --ignored --nocapture`.

ARM: x86_64 workstations have no cross compiler for aarch64, so `rusqlite` (in C) does not build there. The
workstation's ARM check covers only `cargo check` on the crates without C. The ARM binary is built on a
native ARM64 machine. See `DEVELOPMENT.md`.

How to prove a change: run the test of the crate you touched, plus `bash scripts/ci-fast.sh` before
delivering. A test that stays green without the changed code proves nothing: confirm that it fails when the
behaviour breaks.

## Known limits

- The Operation screen does not show the cluster map in use, because there is no read route. It only shows
  the result of reloads done in the session.
- No automatic check of the dependency rules between crates (see above).
- The embedding model is downloaded with `poph model install`. Until it runs with network access, search in
  the knowledge base and in products is off.
