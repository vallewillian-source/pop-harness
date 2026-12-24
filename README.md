<div align="center">

# POP Harness

**An AI customer-service engine that runs many companies' agents on one instance.**
One Rust binary, backed by SQLite. No Redis, no Postgres, no agent framework.

[![CI](https://github.com/vallewillian-source/pop-harness/actions/workflows/ci.yml/badge.svg)](https://github.com/vallewillian-source/pop-harness/actions/workflows/ci.yml)
[![License: AGPL-3.0](https://img.shields.io/badge/license-AGPL--3.0--or--later-blue.svg)](LICENSE)
[![Rust 1.100](https://img.shields.io/badge/rust-1.100-orange.svg)](rust-toolchain.toml)
[![PRs welcome](https://img.shields.io/badge/PRs-welcome-brightgreen.svg)](CONTRIBUTING.md)
[![Featured on Product Hunt](https://api.producthunt.com/widgets/embed-image/v1/featured.svg?post_id=1370500&theme=neutral)](https://www.producthunt.com/posts/pop-harness)

[Quick start](#quick-start) ·
[What it does](#what-it-does) ·
[Flows and Cases](#flows-and-cases) ·
[Human handoff](#human-handoff-with-matrix-and-element) ·
[Documentation](#documentation) ·
[Contributing](#contributing)

</div>

> **Language.** Everything here is in English: the code and its identifiers, the documentation, the error
> messages and log text, the agent prompts, the names the outside sees and the examples. The only Portuguese is
> the Console translation catalogue (`console/src/i18n/pt-BR/`). The policy is stated in [`AGENTS.md`](AGENTS.md),
> and [`docs/reference/glossary.md`](docs/reference/glossary.md) defines the domain terms. Issues and pull requests are welcome in
> English.

---

## What it is

POP Harness receives a customer's message, decides what to do, looks things up in the company's knowledge
base and catalog, writes the reply with a language model, delivers it through the channel the message came
from, and records every step so the answer can be explained later.

It is designed for people who need to **run many companies' support agents on the same server**, keeping each
company isolated from the others, and hand the conversation to a person when needed.

In practice you get:

- **One installation, many companies.** Each company (an *org*) has its own agents, knowledge base, products,
  files, integrations and tokens. Nothing is shared between orgs.
- **One process.** The `poph` binary contains the CLI, the admin API, the web Console (React, embedded) and
  the server. Data lives in two SQLite files and one folder of attachments.
- **Answers you can explain.** Every turn records what the agent looked up, which tools it called, what the
  Jev decided and how long each stage took. The Console shows it in a "why" panel.
- **Human handoff.** A transferred conversation stops being answered by the agent. Your team replies in
  Element (Matrix) and the reply reaches the customer on the original channel.
- **Step-by-step service.** Flows written as plain-text scripts that both an AI agent and a person can read,
  and one *Case* (record) per conversation with the history of what happened.
- **MCP server.** The same administrative API is exposed as a Model Context Protocol endpoint
  (`POST /mcp`) with per-org enablement, leveled MCP keys and toolsets, so an AI client can operate
  an organization with Console permissions and a full audit trail. See
  [`docs/guides/mcp.md`](docs/guides/mcp.md).

> The project is at `0.x`: the API, file formats and commands may change before `1.0`. Read
> [Known limitations](#known-limitations) before going to production.

> **Status as of 2026-12-21: parts of this page describe what is being built.** Already working in the code:
> multi-org, agents, knowledge base, WhatsApp, files, Jev, Matrix/Element (text and media) and Flows and
> Cases (`poph flow`, `poph case`). **Still in development:** the Console screens for Flows and Cases. Status
> per item is in [ROADMAP.md](ROADMAP.md). Where this page disagrees with the binary, trust the binary and
> `ROADMAP.md`.

## Who it is for

**A good fit if you:**

- have an engineering team and want to host AI support with your own data and your own keys;
- serve several companies (agency, software house, SaaS) and need isolation between them;
- want control over what the agent can do: per-agent enabled tools, sending only files from the agent's
  library, configurable handoff to humans;
- care about memory use and about having few moving parts to operate.

**Probably not what you need if you:**

- want a finished product with sign-up and billing for a company without technical staff. Harness is the
  engine: the Console is administrative, not a customer-facing area;
- need audio, video, e-mail or a website widget. Today the native channel is WhatsApp (through EvolutionAPI)
  and there is a contract for writing other channels as plugins;
- need a ready-made catalog of LLM providers. Today the model client talks to an OpenAI-compatible endpoint
  (see [Known limitations](#known-limitations)).

## What it does

### Service

| Feature | How it works |
|---|---|
| **Orgs (tenants)** | Isolation by `org_id` in every table, in the search index and in the caches. An org token only sees its own org; a global token administers all of them. |
| **Agents and instructions** | Structured instructions (identity, rules, scope, steps, tone, tools) composed into a stable prompt, or a hand-written prompt. The per-agent tool list **really filters** what the agent may call. An inactive agent does not answer. |
| **Knowledge base** | Hybrid search (vector + text) over short chunks, with a per-agent relevance cutoff. Embeddings run **locally** (multilingual MiniLM, ONNX, int8): no knowledge-base text goes to an embedding service. |
| **Products and quotes** | Catalog by category, product lookup by name, alias or tag, and a quote cart per conversation. The agent looks prices up instead of making them up. |
| **Files** | Incoming images (seen by the model) and PDF/Office files (read as text, in an isolated process with memory and time limits). The agent only sends files from its own library, never an arbitrary path. |
| **Conversation memory** | Context window sized by token budget, with a rolling summary. Idle conversations leave memory and come back from the database. |
| **Grouping** | The turn starts on arrival and answers every customer message still without a reply in one reply: no wait before the model. |
| **Model failure** | The message is retried later, with a retry limit. The customer gets no error notice and the message is never left unanswered. |

### Jev: optional fast decisions

The **Jev** is an external service that answers choose-among-known-options questions (transfer or continue,
wait or process now, which product). It avoids spending the text model on decisions a classification can
make. The principle is fixed: **the Jev chooses, the code validates and executes, and a Jev failure falls
back to the behavior without it.**

| Gate | Decides | Default |
|---|---|---|
| G1 | transfer to a person now | off |
| G3 | the message needs knowledge base, product lookup or nothing | on |
| G4 | which department receives the transfer | off |
| G5 | which product the customer wants | on |
| G6 | the reply may be sent or must be rewritten | off |
| G7 | prompt injection or abuse | off |
| G8 | the customer ended the conversation | on |
| G9 | start a flow (see [Flows and Cases](#flows-and-cases)) | on when the agent has a flow granted |

The Jev itself is off by default (`jev.active = false`) and each gate can be switched globally or per agent.
Details, measurements and calibration: [`docs/concepts/jev.md`](docs/concepts/jev.md).

### Channels

| Channel | Status |
|---|---|
| **WhatsApp** through [EvolutionAPI](https://github.com/EvolutionAPI/evolution-api) | Native: deduplicated webhook, QR-code pairing in the Console, text and file sending, incoming images and documents. |
| **External-process plugin** | Any program that speaks JSON-lines over stdio, with manifest, secrets and configuration described by JSON Schema. The server supervises the process with timeouts and restarts. Template: [`crates/poph-plugin-eco`](crates/poph-plugin-eco). |
| **Console test chat and `poph chat`** | Talk to the agent without a real channel, with streaming. |

Every message is delivered **at least once**: it is stored before the channel gets its OK, and output goes
through a durable queue. If the process dies mid-send the message is resent, so a duplicate is the only
possible failure. Full contract: [`docs/reference/channel-contract.md`](docs/reference/channel-contract.md).

### Operations

| Feature | How it works |
|---|---|
| **Web Console** | Organizations, structure (categories and departments), products, agents, knowledge base, files, routing, integrations, model and Jev, test chat with a "why" panel, instance health, org export/import, Matrix. |
| **Admin API** | `/admin/v1`, documented as OpenAPI 3.1 (`/admin/v1/openapi.json`). Edits use `If-Match` (optimistic concurrency), cursor pagination and a single error format. |
| **`poph` CLI** | Everything the Console does is also available from the terminal, with a stable `--json` format. |
| **Cluster** | Several instances with static per-org routing, in a `cluster.toml` identical on all of them. A webhook, admin call or live chat that lands on the wrong instance is forwarded, signed, to the owning one. |
| **Backup** | A whole org in a single file, with restore. Importing over existing data is refused by default. Secrets are never stored in clear text in the file. |
| **Retention** | History expires per org (default 30 days; `0` keeps everything). The sweep has `--dry-run`. |
| **Observability** | `/healthz`, Prometheus metrics at `/metrics`, human-readable or JSON logs, `poph doctor`. Secrets never reach the logs; the Matrix and Flows modules also keep customer text and phone numbers out of them. |
| **Secrets** | Environment only. Integration secrets are encrypted at rest. The `Sensitive` type prints `[hidden]` in logs and errors. Admin tokens are stored as Argon2id hashes. |

## How it works

```mermaid
flowchart LR
    C([Customer]) -->|message| CH[Channel<br/>WhatsApp · plugin · chat]
    CH -->|stored in the inbox<br/>then OK is returned| IN[(harness.db)]
    IN --> T{Agent turn}
    T -->|in parallel| J[Jev<br/>gates]
    T -->|in parallel| R[(rag.db<br/>knowledge and products)]
    J --> L[Language model<br/>with tools]
    R --> L
    L --> OUT[Outbox]
    OUT --> CH
    IN -. observes .-> MX[Matrix module]
    MX <--> EL([Team in Element])
    EL -->|agent reply| OUT
```

1. **Input.** The channel delivers the message. It is stored in the `inbox` under a unique channel + external
   id key, so duplicates are dropped. If the org lives on another instance, the request is forwarded.
2. **Per-conversation queue.** One actor per conversation, one turn at a time.
3. **Grouping.** The turn starts when the message arrives and answers the unanswered tail — every
   consecutive customer message still without a reply — in one reply. The optional `[turn] inbound_quiet_ms`
   (default `0`, off) waits for a burst of messages to end before dispatching it.
4. **In parallel:** one Jev call with the questions of every enabled gate, and the knowledge-base and product
   search. If G1 says transfer, the turn ends without calling the model.
5. **Agent loop.** A prompt with a stable prefix (to benefit from provider-side caching) and a volatile block
   after it. Streaming model with the enabled tools: knowledge-base search (`consultar_base`), product search
   (`buscar_produto`), file sending (`enviar_arquivo`), quote cart and the flow tools. File text and retrieved
   passages enter marked as **data**, never as instructions.
6. **Output.** The reply goes to the `outbox`, idempotent per turn and sequence, and the channel sends it.
7. **Record.** The turn stores Jev decisions, retrieved passages, tools, timings and tokens.

Design priorities, in order: deliver the message as fast as possible; use little memory; scale vertically
(thousands of agents) and horizontally (several instances); keep dependencies and processes few. Details:
[`docs/concepts/overview.md`](docs/concepts/overview.md) and [`docs/concepts/turn.md`](docs/concepts/turn.md).

## Quick start

You will build the project, check that it runs without a model key, connect a model, create an org with an
agent, and chat with it from the terminal and the Console.

**Desktop app.** Install the Tauri 2 desktop app for Linux x64, macOS arm64 or Windows x64 and choose **Use this computer as the server** to run a local server without a terminal, or connect to an existing server: see the [desktop install guide](docs/getting-started/desktop.md) and the [desktop app guide](docs/guides/desktop-app.md). Coming from 0.3, uninstall it first: local-server data from 0.3 is not migrated and stays in the old folders; remote-server users reconnect once.

### Requirements

- Linux (x86_64 or ARM64) with a C compiler (`gcc` or `clang`): SQLite and TLS compile C code. The release
  build takes several minutes — about 13 minutes measured on a loaded 12-core machine.
- [Rust](https://rustup.rs). The version (`1.100.0`) is pinned in [`rust-toolchain.toml`](rust-toolchain.toml)
  and `rustup` installs it for you.
- For the Console: Node 22.18 or newer and [pnpm](https://pnpm.io). Node 22 ships `corepack`: run
  `corepack enable` to put `pnpm` on your `PATH`; if the global shims are not writable, prefix the commands
  with `corepack pnpm` (for example `corepack pnpm install`), or install pnpm with `npm install -g pnpm`.
  Without the Console bundle the server starts with a minimal placeholder page instead of the Console.
- A language-model endpoint compatible with the OpenAI chat API, with streaming and tool calls. Without it
  everything starts and the Console works, but the agent cannot answer.
- Optional runtime tool: `ffmpeg` at `/usr/bin`, `/usr/local/bin` or `/opt/homebrew/bin`. The server extracts the
  first frame of a WhatsApp GIF with it (GIFs arrive as MP4 `videoMessage`s); it is not bundled with the binaries and
  is not needed for any other feature. Without it, a GIF keeps the existing video notice instead of becoming an image.

### 1. Build

The Console must be built **before** `cargo build` so its bundle (`console/dist`) is embedded in the binary.
Rebuilding the Console means rebuilding the binary.

```bash
git clone https://github.com/vallewillian-source/pop-harness.git
cd pop-harness
(cd console && pnpm install && pnpm build)   # build the Console first
cargo build --release --workspace
```

It produces `target/release/poph` and `target/release/poph-extractor`. Keep both in the same folder: the
second one reads PDF and Office files in an isolated process. In the commands below `poph` means
`target/release/poph`: copy both into a folder on your `PATH` or use the full path. The release package
(`scripts/build-dist.sh`) and the production container image do not bundle `ffmpeg`; install it on the
server for WhatsApp GIF first-frame extraction, or the GIFs keep the video notice.

### 2. Check it runs (about 2 minutes, no model key)

Create a minimal `poph.toml`:

```toml
[server]
port = 7480

[data]
directory = "data"
```

Port 7480 may already be taken, for example by the desktop app's local server, which picks a port in
7480–7499; if so, change `[server] port` here and in the URLs below.

The encryption key lives only in the environment:

```bash
export POPH_CIPHER_KEY="$(head -c 32 /dev/urandom | base64)"   # keep it: it encrypts stored secrets
```

Run the checks and create the databases:

```bash
poph --config poph.toml doctor          # checks config, data folder, databases and variables
poph --config poph.toml migrate         # creates harness.db and rag.db; safe to repeat
```

At this point `poph doctor` reports no errors: the `llm` line is a warning that the model endpoint is not
configured, and it becomes `ok` once the endpoint and key are configured in
[Connect a model](#3-connect-a-model). The database lines are warnings until `poph migrate` creates the files.

Create the global admin token:

```bash
poph --config poph.toml token global --label console
```

The token value is shown **once**; keep it. The command also prints an `[admin]` block with its hash: paste
that block into `poph.toml`, because the configuration stores only the hash.

Start the server and check it answers:

```bash
poph --config poph.toml serve
```

In another terminal:

```bash
curl -fsS http://127.0.0.1:7480/healthz
```

It answers `{"status":"ok",...}`. Open `http://127.0.0.1:7480/` and sign in with the token value printed by
`poph token global`.

### 3. Connect a model

Add the `[llm]` block to `poph.toml`:

```toml
[llm]
provider = "openai_compativel"
url_base = "https://api.openai.com/v1"   # any OpenAI-compatible endpoint with streaming and tool calls
model    = "<your-model>"
key_env  = "LLM_API_KEY"                 # name of the variable that holds the key
```

Put the key in the environment:

```bash
export LLM_API_KEY='<the key for your model endpoint>'
```

The endpoint must speak the OpenAI chat API with streaming and tool calls. Local alternatives: Ollama at
`url_base = "http://127.0.0.1:11434/v1"` with a pulled model and any non-empty `LLM_API_KEY`, or LM Studio at
`url_base = "http://127.0.0.1:1234/v1"`. Existing installations whose environment provides
`ANTIGRAVITY_API_KEY` keep it by setting `key_env = "ANTIGRAVITY_API_KEY"` in `[llm]`.

Restart `poph serve` after changing `poph.toml` or the environment. Then install the embedding model:

```bash
poph --config poph.toml model install   # downloads the embedding model (needs internet)
```

The model is about 118 MB, its checksum is verified on download, and it takes about 45 seconds on a normal
connection. Without the embedding model the server starts and warns you, but `consultar_base` and
`buscar_produto` stay off.

Secrets live only in the environment:

| Variable | Purpose | Required |
|---|---|---|
| `POPH_CIPHER_KEY` | encryption key for stored secrets | always |
| the variable named by `llm.key_env` (`LLM_API_KEY` in the examples) | key for the model endpoint | for the agent to answer |
| `TYPESAFE_API_KEY` | Jev | only with the Jev on |
| `EVOLUTION_API_KEY` | WhatsApp through EvolutionAPI | only with an `[evolution]` section |
| `POPH_CLUSTER_SECRET` | signing between instances | only with instances declared in `cluster.toml` |
| `POPH_MATRIX_AS_TOKEN`, `POPH_MATRIX_HS_TOKEN` | Matrix Application Service | only with `[matrix]` enabled |

All fields and variables: [`docs/reference/configuration.md`](docs/reference/configuration.md).

#### Identity modes

`[auth].mode` selects how `/admin/v1` authenticates. The default, `token`, is the single local user with an
administrative token created by `poph token ...` and stored in `[admin]`; an existing installation keeps working
without any change. `mode = "external"` accepts only JWTs from an issuer that publishes a JWKS and refuses
administrative tokens (the server also refuses to start with global tokens configured). `mode = "token+external"`
accepts both while an installation migrates.

In external mode the organization comes from the token claim and must match the organization in the path through
`orgs.external_tenant_id`; permission is denied by default and `[auth.external.levels]` maps each external role to
one of four levels: `read`, `write`, `admin` or `platform`. The keys, the accepted claims, the errors `401` and
`403` and the audit actor are in [`docs/reference/api.md`](docs/reference/api.md#authentication).

### 4. Create the first org and agent

```bash
cat > prompt.md <<'EOF'
# Bia, assistant at Example Clinic

Answer questions about appointments, exams and prices in the customer's language, briefly and politely.
Use the knowledge base and the catalog before answering. If you do not know, say you will
ask the team to confirm.
EOF

poph --config poph.toml org create --name "Example Clinic" --slug clinica-exemplo --offline
poph --config poph.toml --org clinica-exemplo department create --name "Support" --offline
poph --config poph.toml --org clinica-exemplo agent create --name "Bia" --offline
poph --config poph.toml --org clinica-exemplo instructions create bia --markdown-file prompt.md --offline
```

A department is the handoff target: when a conversation is transferred to a person, it goes to a department.

### 5. Chat

```bash
poph --config poph.toml --org clinica-exemplo chat bia      # from the terminal, with streaming
poph --config poph.toml serve                                # API + Console at http://127.0.0.1:7480
```

Restart `poph serve` if it is still running from the smoke check. Open `http://127.0.0.1:7480/`, sign in with
the token and use the agent's **Test chat** tab. From the terminal or the Console, the conversation works
without WhatsApp.

<p align="center">
  <img src="docs/images/console/console-model-and-jev.png" alt="POP Harness Console: an agent's Model and Jev tab" width="880">
</p>

To connect a WhatsApp number, add an `[evolution]` section (and `EVOLUTION_API_KEY`) and pair by QR code in
the agent's **Integrations** tab: [`docs/guides/whatsapp-evolution.md`](docs/guides/whatsapp-evolution.md).

### The final `poph.toml`

After the steps above, the configuration looks like this (replace the hash with the one `poph token global`
printed):

```toml
[server]
port = 7480

[data]
directory = "data"

[llm]
provider = "openai_compativel"
url_base = "https://api.openai.com/v1"
model    = "<your-model>"
key_env  = "LLM_API_KEY"

[admin]
global_tokens = [
  { label = "console", hash = "<hash printed by poph token global>" },
]
```

## The Console

The Console is embedded in the binary and is for administering and testing. You sign in with a global or
org admin token, or with an external identity token when `[auth]` enables that mode.

<table>
  <tr>
    <td width="50%"><img src="docs/images/console/console-orgs.png" alt="Organization list"></td>
    <td width="50%"><img src="docs/images/console/console-products.png" alt="An organization's product catalog"></td>
  </tr>
  <tr>
    <td align="center"><sub>Organizations: each one is an isolated tenant.</sub></td>
    <td align="center"><sub>The catalog the agent looks up to quote prices.</sub></td>
  </tr>
</table>

The screenshots use demo data. To develop the Console with hot reload: `cd console && pnpm dev` (opens at
`http://localhost:5199` and proxies the API to port 7480). Screens and behavior: [`docs/reference/console.md`](docs/reference/console.md).

## CLI commands

All commands accept `--config <file>`. Those that touch an org's data require `--org <slug>` and, in several
cases, `--offline` (they operate directly on the database). `poph <command> --help` lists the options.

| Command | Purpose |
|---|---|
| `doctor`, `migrate`, `model install` | environment, databases and embedding model |
| `org`, `token` | orgs and admin tokens (`token global` creates the global one) |
| `actor-profile import --file <members.json>` | one-time backfill of colleague display names from a members JSON exported by the identity service |
| `agent`, `instructions` | agents and instructions |
| `department`, `category`, `product` | departments, categories and catalog |
| `kb`, `rag`, `file` | knowledge base, search index and the agent's file library |
| `flow`, `case` | flows (validate, publish, diff, format) and Cases |
| `chat <agent>` | chat from the terminal |
| `matrix` | Application Service registration and, per org, enable, disable and spaces |
| `cluster show`, `cluster check` | show and check the map between instances |
| `retention show`, `retention run --dry-run` | history retention |
| `backup export`, `backup import` | export and restore an org |
| `jev eval` | measure a Jev gate against a labeled set |
| `openapi` | print the OpenAPI document |
| `serve` | start the server, the API and the Console (`serve --stop-on-stdin-eof` stops gracefully when stdin reaches EOF; on Unix, SIGTERM also stops it gracefully) |

`poph actor-profile import` is the one-time backfill of colleague names: it reads a JSON file in the shape of
the members response of the external identity (`{"members":[{"user_id","email","display_name","roles"}]}`), maps each member
to `actor_id = "user:" + user_id` and records the display name in `actor_profiles` for one org, so a colleague
who has not logged in since the name claim shipped still shows a name. Blank display names are skipped, a name
is written only when it differs from the stored one, and a second run reports everything unchanged.

```bash
poph --org clinica-exemplo actor-profile import --file members.json --dry-run   # reports, writes nothing
poph --org clinica-exemplo actor-profile import --file members.json
```

## Flows and Cases

### Case: the record of each conversation

Every conversation is born with a **Case**. It accumulates the messages, turns and flow executions of that
conversation, and it closes only when the conversation closes: by whoever is serving it, by an agent
(`atendimento_encerrar`), through the API, or by a flow that ends the conversation. After that, a new
customer message opens **another conversation and another Case**. A closed Case never changes.

> **Naming:** the record is a **Case** in prose, the tables are `cases` and `case_events` and the command is
> `poph case`. See the [glossary](docs/reference/glossary.md).

### Flow: a plain-text script

A flow describes steps, fields, actions and decisions. It is a text file in Starlark (a subset of Python)
with top-level declarations. The script **describes**; the state (current step, filled fields, history) lives
in the database. That is why a customer can disappear and come back days later, and why a server crash does
not lose the flow.

```python
flow(
    id = "support_triage",
    name = "Support triage",
    description = "Finds out the problem, classifies the urgency and forwards the service.",
    start = "report",
    trigger = trigger(
        when = "The customer reports a technical problem and needs help to solve it.",
        not_when = "The customer wants to buy, book a visit or talk about billing.",
        examples = ["my system does not open", "it failed when issuing the invoice"],
    ),
)

step(
    id = "report",
    name = "Hear the report",
    instruction = "Ask what happened and whether the work is stopped right now. One question at a time.",
    fields = [
        field("summary", "What happened", kind = "text", required = True),
        field("affects_now", "Is it stopped right now?", kind = "option", options = ["yes", "no"], required = True),
    ],
    actions = [
        action("recorded", "Report recorded", requires = ["summary", "affects_now"], goes_to = "classify"),
        action("not_support", "Not support", goes_to = end("out_of_scope", result = "Outside support")),
    ],
)

decision(
    id = "classify",
    condition = equal("report.affects_now", "yes"),
    then = "urgent",
    otherwise = "normal",
)
```

The three complete examples, validated on every round, are in [`tests/flows/examples`](tests/flows/examples).

What this gives you in practice:

- **Flows belong to the org; agents only get permission.** A new flow is used by no agent until someone
  grants it. Switching agents does not lose the flow.
- **The Jev decides to start; the code starts.** The Jev picks a flow among those granted to the agent, the
  code checks it (active flow, granted, open Case, published revision) and only then starts it, before the
  model writes anything. If the Jev fails, the model gets the `fluxo_iniciar` tool as a fallback.
- **Immutable revisions.** Publishing creates revision `n+1`. Each execution stays pinned to the revision it
  started with. `flow diff` shows, in plain language, what changed and how many in-progress conversations
  remain on the old revision.
- **Errors that tell you what to do**, with line and column: "action `confirm` requires field `zip`, which
  does not exist in step `collection`". Warnings (a step with no exit, a field never required, an undefined
  variable in a message) do not block publishing.
- **The agent cannot advance on its own.** If the requested action does not exist in the current step, the
  answer is the error and the list of valid actions. There are no hidden transitions.
- **Explicit effects**: a fixed message to the customer, a WhatsApp notification to a team number, and a
  transfer to a department. They go out through a durable queue; a failed effect does not undo the
  transition and shows up as an event on the Case.
- **Scripts are untrusted input.** No clock, network, file or randomness, with limits on size, steps and
  memory per evaluation. `while`, recursion and `"x" * 1000000000` end in an error without hanging the
  server.

```bash
poph --org clinica-exemplo flow validate triagem_suporte.star      # errors and warnings, writes nothing
poph --org clinica-exemplo flow publish triagem_suporte.star
poph --org clinica-exemplo flow diff triagem_suporte --from 1 --to 2
poph --org clinica-exemplo case list --status open
```

Full language reference, the "configure → what happens" table and the list of diagnostics:
[`docs/reference/flow-language.md`](docs/reference/flow-language.md).

## Human handoff with Matrix and Element

The `poph-matrix` module mirrors each conversation into a Matrix room so your team can serve it in
[Element](https://element.io), and returns to the customer whatever the agent types. It can be **switched
off** (no `[matrix]` section, or `enabled = false`, and none of it loads) and it is **not on the customer's
path**: it reads what the turn already stored and publishes to Synapse. With Synapse down, customer service
keeps working and the queue drains when it comes back.

- **One room per conversation**, named after the customer (the WhatsApp profile name; the phone number if
  there is none), with the customer's text and the agent's replies, in order and without duplicates.
- **Spaces per department.** The room goes to the space of the conversation's department and moves when the
  conversation is transferred. The space can be created by the module or linked to an existing one in Element.
- **Agent reply.** Whatever the person writes in Element reaches the customer on the same channel, prefixed
  with their name (`*[Name]*:`), and the conversation becomes `transferred`: the AI agent stops replying until
  it is reopened in the Console. A transaction repeated by Synapse does not cause a second send.
- **Room notices**: transfer, reopening, closing and definitive delivery failure to the customer.
- **Closing from Element.** The close button, conversation read and the customer's history in the room panel
  are served by the Harness API (conversation `GET`/`close`, per-customer listing).
- **Media and phone-typed messages.** Images and files both ways (up to 16 MB), a text notice for audio and
  video, and a message typed directly on the customer's phone appears as "Humano no Aparelho" and also
  pauses the agent.
- **Several instances on the same Synapse**, each owning the rooms it created.

```toml
[matrix]
enabled        = true
homeserver_url = "https://synapse.example.com"
server_name    = "example.com"
prefix         = "ph"        # prefix for virtual users and aliases (differs from other integrations on the Synapse)
```

```bash
export POPH_MATRIX_AS_TOKEN='<application service token>'
export POPH_MATRIX_HS_TOKEN='<homeserver token>'

poph matrix registration --output registro.yaml --url https://harness.example.com   # writes the registration (mode 0600, never prints tokens)
# add registro.yaml to Synapse and restart Synapse: it only reads registrations at startup

poph --offline --org clinica-exemplo matrix enable
poph --offline --org clinica-exemplo matrix space --department <id>
```

Synapse and Element are **yours**: Harness neither installs nor changes them. A development Synapse with two
registrations is described in [`docs/guides/matrix-local-environment.md`](docs/guides/matrix-local-environment.md). Memory,
throughput and resilience measurements: [`docs/project/measurements/matrix-memory.md`](docs/project/measurements/matrix-memory.md) and
[`docs/project/measurements/matrix-resilience.md`](docs/project/measurements/matrix-resilience.md).

## Measured numbers

These numbers come from development spikes and measurements (x86_64, one 12-core machine). **They are not a
full load test**: the test with 10,000 agents and 500 active conversations has not been run yet, so the
scale figures below are targets, not results.

| What | Measured |
|---|---|
| Memory per idle agent (full configuration) | 8.3 KB; 10,000 agents = 84 MB |
| Memory per agent with a vector index (200 chunks × 384 dimensions, int8) | 82.9 KB |
| Exact search for the top 3 chunks out of 200 | 13.5 µs (p50) |
| Internal turn path, from message to ready model request (no embedding, Jev or model) | 0.057 ms (p50) |
| SQLite with one batching writer | 118k messages/s saturated; 0.2 ms commit (p95) at 2,000 msg/s |
| `poph serve` with the Matrix module off (embedding model not loaded) | ~20 MB RSS |
| Matrix module on, 1,000 rooms | +6.5 MB over the server without the module |
| Embedding model loaded | ~458 MB RSS |

The latency a customer perceives is dominated by the language model (in the spike: first text at ~6.5 s and
complete reply at ~6.9 s), not by Harness. Method, caveats and how to repeat: [`docs/project/decisions.md`](docs/project/decisions.md)
(D-07), [`docs/project/measurements/matrix-memory.md`](docs/project/measurements/matrix-memory.md) and [`docs/concepts/memory-and-concurrency.md`](docs/concepts/memory-and-concurrency.md).

## Known limitations

Check this list before going to production. It is maintained together with the code.

- **Language model.** The model client sits behind an interface (`LlmProvider`), and the bundled provider
  speaks the OpenAI chat dialect (`/chat/completions`, SSE, tools, images). The provider identifier is
  `openai_compativel` (`antigravity2api` is accepted as a legacy name). Other compatible endpoints are
  expected to work, but only the fake server and one gateway were exercised.
- **Jev.** It is a third-party service. Without it Harness runs each gate's default behavior, just without
  the fast decisions. G1 (transfer) ships off until a new measurement round.
- **WhatsApp with a real number.** The channel was proven against a fake EvolutionAPI in an isolated
  environment. The test with a real number is still pending.
- **External plugin as a channel.** The contract, the supervisor and the sample plugin are ready and tested,
  but `poph serve` currently starts the plugin only to read its manifest. Receiving and sending customer
  messages through an external plugin inside the server is not wired yet.
- **Scale.** The memory and throughput targets for thousands of agents are set, but the full load test and
  search-parity measurement with a real agent have not been done.
- **ARM64.** The build is validated, but the ARM binary of the latest commit has not been rebuilt on ARM
  hardware.
- **No end-user login in the Console.** It signs in with the admin token; there is no per-person login, no
  roles and no per-token rate limit.
- **macOS and Windows.** The desktop app builds for macOS arm64 and Windows x64 and its platform code is exercised by automated checks on GitHub runners; neither has been tested by hand. The server runtime has been tested on Linux only.

## Code architecture

A Cargo workspace of small crates with one dependency rule: `poph-types` depends on no other crate, the
capability crates know nothing about the server or the CLI, and `poph-agent` (turn) and `poph-server` (HTTP)
glue the pieces together.

| Crate | What it does |
|---|---|
| `poph-types` | domain types, IDs, errors, contracts, configuration and `Sensitive` |
| `poph-core` | model-provider client (streaming, tools, images, per-org limit) |
| `poph-store` | SQLite (`harness.db`, `rag.db`): single writer, WAL readers, migrations, per-org repositories, backup |
| `poph-rag` | local embedding (ONNX Runtime, int8), batch queue and model install |
| `poph-files` | file intake, content-based type detection, isolated PDF/Office extraction |
| `poph-jev` | Jev client, gate framework and single question batch |
| `poph-flows` | flow compiler, validator, rules and engine; pure, no database or network |
| `poph-plugins`, `poph-plugin-eco` | stdio plugin supervision and a sample plugin |
| `poph-evolution` | EvolutionAPI (WhatsApp) client |
| `poph-matrix` | Matrix module: Application Service, rooms, spaces and virtual users |
| `poph-agent` | hot state, per-conversation actors, turn, context, knowledge base, products and cart |
| `poph-retention` | history retention |
| `poph-server` | admin API (axum), authentication, OpenAPI, embedded Console, cluster |
| `poph` | the binary: CLI and `serve` |

Full map, working rules and where each business rule lives: [`AGENTS.md`](AGENTS.md).

## Documentation

Prose documentation lives in [`docs/`](docs/README.md). Start at the cover page, which has the full
documentation map; the sections are:

| Section | What it holds |
|---|---|
| [`docs/getting-started/`](docs/getting-started/README.md) | The evaluator path: quick start, a Console tour and the first-flow tutorial |
| [`docs/concepts/`](docs/concepts/README.md) | How the system is designed: the turn, flows, the Jev, Matrix and the rest |
| [`docs/guides/`](docs/guides/README.md) | How to run and extend it: operations, model providers, WhatsApp and plugins |
| [`docs/reference/`](docs/reference/README.md) | Contracts looked up as needed: configuration, API, data, flow language, glossary |
| [`docs/contributing/`](docs/contributing/README.md) | Maintainer material: documentation style, naming and the test maps |
| [`docs/project/`](docs/project/README.md) | Decisions, measurements and retired history |

## Contributing

Contributions are welcome: bug fixes, tests, documentation, channel plugins, new model providers. Before
opening a large pull request, open an issue so we can agree on the design.

- Read [`CONTRIBUTING.md`](CONTRIBUTING.md): how to set up, run the tests, the style and what we expect in a PR.
- The verification command for a pull request is `bash scripts/ci-fast.sh` (formatting, clippy with `-D
  warnings`, tests and the public-name guard, scoped to the changed crates by default; `--full` runs the
  whole workspace); `bash scripts/ci.sh` adds the repository gates, the ARM check,
  licenses and the dependency audit for the weekly run and for a release.
- Look for issues labeled `good first issue` and `help wanted`.
- Taking part means accepting the [Code of Conduct](CODE_OF_CONDUCT.md).
- Usage questions go to [Discussions](https://github.com/vallewillian-source/pop-harness/discussions). See
  [`SUPPORT.md`](SUPPORT.md).

## Security

Do not open a public issue for a security problem. Use GitHub's private report
(**Security → Report a vulnerability**). The process is in [`SECURITY.md`](SECURITY.md).

## License

POP Harness is distributed under the [GNU Affero General Public License v3.0 or later](LICENSE)
(`AGPL-3.0-or-later`). In short: you may use, study, modify and redistribute it, including commercially. If
you offer a modified version as a network service, you must make that version's source code available to the
service's users. Read the license text for the exact terms.

## Credits

Created and maintained by [SofaCoding](https://sofacoding.com.br). The project grew out of work on
[POP Atende](https://popatende.com.br) but is independent of it: it does not use its database or import its
code. "POP Harness" and "POP Atende" are SofaCoding product names.

Harness builds on, among others: [axum](https://github.com/tokio-rs/axum), [rusqlite](https://github.com/rusqlite/rusqlite),
[ONNX Runtime](https://onnxruntime.ai) through [`ort`](https://github.com/pykeio/ort), [Starlark](https://github.com/facebook/starlark-rust)
and the [paraphrase-multilingual-MiniLM-L12-v2](https://huggingface.co/sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2) model.
The full list of dependencies and licenses is in `Cargo.lock` and is enforced by `cargo deny`.
