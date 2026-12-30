<div align="center">

# POP Harness

**An open-source AI customer-service engine that runs many companies' agents on one self-hosted server.**
The server is Rust and backed by SQLite; the Console is a TypeScript/React interface embedded in the same binary.
The Harness itself needs no Redis or Postgres and no agent framework.

[![CI Full (weekly)](https://github.com/vallewillian-source/pop-harness/actions/workflows/ci-full.yml/badge.svg?branch=main)](https://github.com/vallewillian-source/pop-harness/actions/workflows/ci-full.yml)
[![License: AGPL-3.0](https://img.shields.io/badge/license-AGPL--3.0--or--later-blue.svg)](LICENSE)
[![Rust 1.100](https://img.shields.io/badge/rust-1.100-orange.svg)](rust-toolchain.toml)
[![PRs welcome](https://img.shields.io/badge/PRs-welcome-brightgreen.svg)](CONTRIBUTING.md)

[Get started](#get-started-without-compiling) ·
[Agent skill](#agent-skill) ·
[What it does](#what-it-does) ·
[Flows and Cases](#flows-and-cases) ·
[Human handoff](#human-handoff-and-the-console-inbox) ·
[Measured numbers](#measured-numbers) ·
[Known limitations](#known-limitations) ·
[Build from source](#quick-start) ·
[Documentation](#documentation) ·
[Contributing](#contributing)

</div>

> **Language.** Documentation, code, identifiers, tests, logs and prompts are in English, and issues and pull
> requests are welcome in English. End-user text lives in locale catalogues: the Console
> (`console/src/i18n/pt-BR/`), the desktop app (`desktop/src/i18n/pt-BR/`), the mobile app in development
> (`mobile/src/i18n/pt-BR/`) and the model-facing prompt locales under `crates/*/src/locales/`, plus the
> vocabulary and external-contract files listed in the [Language policy](AGENTS.md#language-policy). Some
> published names and examples still use Portuguese today — the tool names `consultar_base` and
> `buscar_produto`, the provider identifier `openai_compativel` and slugs in the CLI samples — and will be
> renamed in a later release. [`docs/reference/glossary.md`](docs/reference/glossary.md) defines the domain
> terms.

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
- **One process.** The `poph` server binary (Rust) contains the CLI, the admin API and the embedded web Console
  (TypeScript and React). Data lives in two SQLite files and one folder of attachments.
- **The Console as the team's workplace.** The Console inbox is where a person reads customer conversations,
  takes over, hands back, closes and reopens, sends attachments and uses the internal chat. Matrix is an
  optional mirror (off by default), not the place the team has to reply.
- **Answers you can explain.** Every turn records what the agent looked up, which tools it called, what the
  Jev decided and how long each stage took. The agent's **Test chat** tab shows it in a "Why →" panel; Inbox
  conversations do not show that panel.
- **Human handoff.** A transferred conversation stops being answered by the agent. Your team replies from the
  Console inbox (or, optionally, from Element through the Matrix mirror) and the reply reaches the customer on
  the original channel.
- **Step-by-step service.** Flows written as plain-text scripts that both an AI agent and a person can read;
  the code validates every step and transition, and one *Case* (record) per conversation keeps the history of
  what happened.
- **MCP server.** The same administrative API is exposed as a Model Context Protocol endpoint (`POST /mcp`)
  with per-org enablement, leveled MCP keys and toolsets, so an AI client can operate an organization with
  Console permissions and a full audit trail. See [`docs/guides/mcp.md`](docs/guides/mcp.md).

> The project is at `0.x`: the API, file formats and commands may change before `1.0`. Read
> [Known limitations](#known-limitations) before going to production.

> **Status as of 2026-12-25.** Working in the code: multi-org, agents, knowledge base, WhatsApp, audio
> transcription when configured, files, the Jev, the Console inbox, optional Matrix/Element, Flows and Cases
> from the CLI and API, installation without compiling through the container image and the Linux packages,
> first access and first answer in the Console, browser first-run setup in managed mode (**Connect a model**
> with a tool-calling test, in-process reload, and **Try the example company** / **Start from scratch**), and
> the example company through `POST /admin/v1/orgs/example` (a fictional store with one assistant, articles,
> products and three suggested questions). **Still in development:** the Console screens for Flows and Cases.
> The model also continues to be configured through environment variables or `poph.toml`, which take priority
> and stay read-only in the Console. Status per item is in [ROADMAP.md](ROADMAP.md). Where this page disagrees
> with the binary, trust the binary and `ROADMAP.md`.

## Who it is for

**A good fit if you:**

- have an engineering team and want to host AI support with your own data and your own keys;
- serve several companies (agency, software house, SaaS) and need isolation between them;
- want control over what the agent can do: per-agent enabled tools, sending only files from the agent's
  library, configurable handoff to humans;
- want the team to answer customers from the same Console the administrators use, with Matrix optional;
- care about having few moving parts to operate and want published measurements instead of target numbers.

**Probably not what you need if you:**

- want a finished product with sign-up and billing for a company without technical staff. Harness is the
  engine: the Console is administrative and the team inbox, not a customer-facing site;
- need e-mail or a website widget as built-in channels. Today the native channel is WhatsApp through
  EvolutionAPI and there is a contract for writing other channels as plugins (see
  [Known limitations](#known-limitations));
- need video understanding, or audio transcription always on. Inbound audio up to 2:00 is transcribed when a
  `[transcription]` provider is configured (off by default); video is stored but not transcribed, and the
  assistant receives a notice; images are seen by the model and PDF, Office, OpenDocument and text files are
  read as text;
- need a ready-made catalog of LLM providers. The model client speaks the OpenAI-compatible chat API; OpenRouter
  is the documented, measured path and Ollama is experimental — see
  [`docs/guides/model-providers.md`](docs/guides/model-providers.md).

## Get started without compiling

> **Note:** version 0.5.0 is not published yet. Until it is, follow the [Quick start](#quick-start) to build from source.

Three paths need no Rust toolchain: Docker Compose, the Linux systemd package and the desktop app. The server
paths are documented step by step, with measured requirements and expected output, in
[Install and run the server](docs/getting-started/server.md). This README uses release `0.5.0`; follow the guide
for the current version. The `stable` branch and the container tag `stable` point to the latest published
release; pin `--branch v0.5.0` or the image tag `:0.5.0` for a reproducible install.

### Docker Compose (recommended)

The default profile runs one `harness` service from the container image
`ghcr.io/vallewillian-source/pop-harness:0.5.0` (or `:stable` / `:latest`); optional profiles add Evolution API and
PostgreSQL (`whatsapp`) or Ollama (`local-model`, experimental). Compose publishes only `127.0.0.1:7480`;
nothing else is exposed on the host.

```bash
git clone --depth 1 --branch v0.5.0 https://github.com/vallewillian-source/pop-harness.git
cd pop-harness
bash deploy/init-env.sh                  # creates deploy/.env with mode 0600
# optional fallback: set POPH_LLM_URL_BASE, POPH_LLM_MODEL and LLM_API_KEY in deploy/.env
docker compose -f deploy/compose.yaml up -d
curl -fsS http://127.0.0.1:7480/healthz
```

Then follow:

1. [First access](docs/getting-started/server.md#first-access): read the first administrator token with
   `docker compose -f deploy/compose.yaml exec harness cat /var/lib/poph/first-admin-token`, store it, remove
   the file and sign in at `http://127.0.0.1:7480`.
2. [Configure the model](docs/getting-started/server.md#configure-the-model): in the Console, use **Connect a
   model** (address, model, key and **Test**) with a common OpenAI-compatible provider such as OpenRouter (see
   [`docs/guides/model-providers.md`](docs/guides/model-providers.md)); `deploy/.env` remains a fallback.
3. [First answer in the Console](docs/getting-started/server.md#first-answer-in-the-console): choose **Try the
   example company** and send one of its three suggested questions in the agent's **Test** tab, or choose
   **Start from scratch** to create your own organization, assistant and knowledge.

For a remote server, reach the Console through an
[SSH tunnel or HTTPS with Caddy](docs/getting-started/server.md#remote-access-ssh-tunnel-and-https); never
expose port 7480 to the internet.

### Linux package (systemd, no Docker)

Download `pop-harness-server-0.5.0-linux-x64.tar.gz` or `pop-harness-server-0.5.0-linux-arm64.tar.gz` from the
[Releases page](https://github.com/vallewillian-source/pop-harness/releases), verify it with the release
`SHA256SUMS`, `SHA256SUMS.asc` and the detached `.asc` signature of the package using
[`keys/pop-harness-release-signing.asc`](keys/pop-harness-release-signing.asc), then install `poph`,
`poph-extractor` and `poph.service` (which runs `poph serve --managed`). The x64 package needs Ubuntu 22.04 or
Debian 12 (or newer, glibc 2.35+); the ARM64 package needs Ubuntu 24.04 or newer (glibc 2.39+). The guide has
the full sequence:
[Linux package with systemd](docs/getting-started/server.md#path-2--linux-package-with-systemd-no-docker). The
package includes `LICENSE` and `THIRD_PARTY_NOTICES.md`; install the search model afterwards with
`poph model install` (about 118 MB).

### Desktop app

The Tauri 2 desktop app is available for Linux x64, macOS arm64 and Windows x64. Choose **Use this computer as
the server** to run a local server without a terminal, or connect to an existing server: see the
[desktop install guide](docs/getting-started/desktop.md) and the
[desktop app guide](docs/guides/desktop-app.md). Coming from 0.3, uninstall it first: local-server data from 0.3
is not migrated.

### WhatsApp and operations

- **WhatsApp (optional):** follow [WhatsApp and n8n](docs/getting-started/whatsapp.md) for the Compose package
  and for an Evolution API you run yourself, and
  [WhatsApp through EvolutionAPI](docs/guides/whatsapp-evolution.md) for the client contract. The QR connection
  uses an unofficial WhatsApp Web integration, not Meta's official WhatsApp Business Platform; use a test or
  dedicated number (see [Known limitations](#known-limitations)).
- **Upgrade, back up and know what leaves the server:**
  [Upgrade the version](docs/guides/operations/upgrade.md),
  [Back up and restore the whole server](docs/guides/operations/server-backup.md) and
  [Data egress](docs/concepts/data-egress.md).
- **Search model:** the Docker image includes it; the Linux package downloads it with `poph model install`.
  Without it the server starts, but knowledge-base and product search stay off.

## Agent skill

The official POP Harness agent skill lives in
[`vallewillian-source/pop-harness-skills`](https://github.com/vallewillian-source/pop-harness-skills). It gives
an AI agent the instructions and deployment assets to install, configure, troubleshoot and operate a
self-hosted POP Harness instance without a checkout of this project's source. With Node.js and npm
available, install it into your agent's skills folder:

```sh
npx skills add vallewillian-source/pop-harness-skills
```

Installing the skill is an agent-side step: it copies the skill into your agent's skills directory and no
POP Harness server is involved — it starts nothing, grants no access and connects no customer channel.
Installing or running the POP Harness server itself is the product path described above (Docker Compose,
the Linux package or the desktop app); the skill guides an agent through that work against the installed
product.

## What it does

### Service

| Feature | How it works |
|---|---|
| **Orgs (tenants)** | Isolation by `org_id` in every table, in the search index and in the caches. An org token only sees its own org; a global token administers all of them. |
| **Agents and instructions** | Structured instructions (identity, rules, scope, steps, tone, tools) composed into a stable prompt, or a hand-written prompt. The per-agent tool list **really filters** what the agent may call. An inactive agent does not answer. |
| **Knowledge base** | Hybrid search (vector + text) over short chunks, with a per-agent relevance cutoff. Embeddings run **locally** (multilingual MiniLM, ONNX, int8): no knowledge-base text goes to an embedding service. |
| **Products and quotes** | Catalog by category, product lookup by name, alias or tag, and a quote cart per conversation. The agent looks prices up instead of making them up. Prices are shown in R$ for every org regardless of country (see [Known limitations](#known-limitations)). |
| **Files** | Incoming images (seen by the model), PDF/Office/OpenDocument/text files (read as text in an isolated process with memory and time limits), and audio up to 2:00 (transcribed when `[transcription]` is configured). Video and stickers are stored, and the assistant receives a notice for media it cannot read. The agent only sends files from its own library, never an arbitrary path. |
| **Conversation memory** | Context window sized by token budget, with a rolling summary. Idle conversations leave memory and come back from the database. |
| **Grouping** | The turn starts on arrival and answers every customer message still without a reply in one reply: no wait before the model. |
| **Model failure** | The message is retried later with a bounded limit (`[turn] model_failure_attempts`, default 3, waits of 30 s and 120 s). The customer gets no error notice. If the attempts run out, the message is completed without a reply and the reason is recorded. |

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

The Jev is a **paid external service**, off by default (`jev.active = false`), and each gate can be switched
globally or per agent. With the real service, the measured p50 latency per call in
[`docs/concepts/jev.md`](docs/concepts/jev.md) is 163–165 ms (measurement of 20/11/2026, service off by
default). Details, measurements and calibration: [`docs/concepts/jev.md`](docs/concepts/jev.md).

### Channels

| Channel | Status |
|---|---|
| **WhatsApp** through [EvolutionAPI](https://github.com/EvolutionAPI/evolution-api) | Native: deduplicated webhook (or the optional `websocket` inbound mode), QR-code pairing in the Console, text and file sending, incoming media stored; audio up to 2:00 is transcribed when `[transcription]` is configured. The connection is unofficial (see [Known limitations](#known-limitations)) and documented in [`docs/getting-started/whatsapp.md`](docs/getting-started/whatsapp.md). |
| **External-process plugin** | Any program that speaks JSON-lines over stdio, with manifest, secrets and configuration described by JSON Schema. The server supervises the process with timeouts and restarts. Template: [`crates/poph-plugin-eco`](crates/poph-plugin-eco). See the limitation below: it is not yet wired as a message channel in `poph serve`. |
| **Console test chat and `poph chat`** | Talk to the agent without a real channel, with streaming. |

Delivery is **at least once with a retry limit**: an inbound message is stored before the channel gets its OK,
and output goes through a durable queue (`max_attempts` defaults to 8, backoff 500 ms × 2 up to 60 s). If the
process dies mid-send the message is resent, so a duplicate is a possible failure. When attempts run out, an
outbound item becomes `failed`; an inbound item stays recorded with the error and is not answered. Full
contract: [`docs/reference/channel-contract.md`](docs/reference/channel-contract.md) and
[`docs/concepts/input-and-output.md`](docs/concepts/input-and-output.md).

### Operations

| Feature | How it works |
|---|---|
| **Web Console** | Organizations, structure (categories and departments), products, agents, knowledge base, files, routing, integrations, the Inbox (customer conversations with takeover/handback, internal chat, attachments and reactions), model and Jev, test chat with a "why" panel, instance health, org export/import and MCP. |
| **Admin API** | `/admin/v1`, documented as OpenAPI 3.1 (`/admin/v1/openapi.json`). Edits use `If-Match` (optimistic concurrency), cursor pagination and a single error format. |
| **`poph` CLI** | Everything the Console does is also available from the terminal, with a stable `--json` format. |
| **Cluster** | Several instances with static per-org routing, in a `cluster.toml` identical on all of them. A webhook, admin call or live chat that lands on the wrong instance is forwarded, signed, to the owning one. |
| **Backup** | A whole org in a single file, with restore; importing over existing data is refused by default. Secrets are never stored in clear text in the file. The whole server (data folder, cipher key, managed tokens, PostgreSQL and Evolution volumes) is covered by [Back up and restore the whole server](docs/guides/operations/server-backup.md). |
| **Retention** | History expires per org (default 30 days; `0` keeps everything). The sweep has `--dry-run`. |
| **Observability** | `/healthz`, Prometheus metrics at `/metrics`, human-readable or JSON logs, `poph doctor`. Secrets never reach the logs; the Matrix and Flows modules also keep customer text and phone numbers out of them. |
| **Secrets** | Environment only (or the managed `secrets/cipher.key` file in the image/package). Integration secrets are encrypted at rest. The `Sensitive` type prints `[hidden]` in logs and errors. Admin tokens are stored as Argon2id hashes; the first token is written once to `first-admin-token` (mode 0600). |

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
    IN -. observes .-> UI[Console Inbox<br/>team replies]
    UI -->|human reply| OUT
    IN -. optional .-> MX[Matrix mirror]
    MX -->|optional reply| OUT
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
   A human reply written in the Console Inbox (or in the optional Matrix module) uses the same outbox.
7. **Record.** The turn stores Jev decisions, retrieved passages, tools, timings and tokens.

Design priorities, in order: deliver the reply with low latency; use little memory; scale vertically
(thousands of agents) and horizontally (several instances); keep dependencies and processes few. Details:
[`docs/concepts/overview.md`](docs/concepts/overview.md) and [`docs/concepts/turn.md`](docs/concepts/turn.md).

## The Console

The Console is embedded in the binary. It is where the team serves conversations in the **Inbox** and where
administrators set up and test the installation. You sign in with a global or org admin token, or with an
external identity token when `[auth]` enables that mode.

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
`http://localhost:5199` and proxies the API to port 7480). Screens and behavior:
[`docs/reference/console.md`](docs/reference/console.md).

## Human handoff and the Console inbox

A transferred conversation stops being answered by the agent until it is reopened (decision D12). The team
serves it in the Console **Inbox**: conversations are assigned by department, an attendant can take over, hand
back, assign, close and reopen, send text and attachments, react to messages and use the internal chat. A human
reply reaches the customer on the original channel. The per-turn "Why →" diagnosis is available only in the
agent's **Test chat** tab, not in Inbox conversations.

### Optional Matrix module

The `poph-matrix` module can **mirror** each conversation into a Matrix room so the team can also reply from
[Element](https://element.io), and it returns to the customer whatever the agent types. It is **off by default**
(no `[matrix]` section, or `enabled = false`), and it is **not on the customer's path**: the Inbox does not read
it; the module reads what the turn already stored and publishes to Synapse. With Synapse down, customer service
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
- **Media and phone-typed messages.** Images and files both ways (up to 16 MB), audio and video from the
  attendant sent as documents, a text notice for media the mirror cannot send (see
  [`docs/concepts/matrix.md`](docs/concepts/matrix.md)); a message typed directly on the customer's phone
  appears as `Via device` and also pauses the agent.
- **Several instances on the same Synapse**, each owning the rooms it created.

The module adds **+6.5 MB** of idle memory over the server without it at 1,000 rooms (method and rounds in
[`docs/project/measurements/matrix-memory.md`](docs/project/measurements/matrix-memory.md)).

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

poph matrix registration --output registration.yaml --url https://harness.example.com   # writes the registration (mode 0600, never prints tokens)
# add registration.yaml to Synapse and restart Synapse: it only reads registrations at startup

poph --offline --org clinica-exemplo matrix enable
poph --offline --org clinica-exemplo matrix space --department <id>
```

Synapse and Element are **yours**: Harness neither installs nor changes them. A development Synapse with two
registrations is described in [`docs/guides/matrix-local-environment.md`](docs/guides/matrix-local-environment.md).
Memory, throughput and resilience measurements:
[`docs/project/measurements/matrix-memory.md`](docs/project/measurements/matrix-memory.md) and
[`docs/project/measurements/matrix-resilience.md`](docs/project/measurements/matrix-resilience.md).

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
- **The code validates every step and transition.** The agent cannot skip a step or invent a transition: if
  the requested action does not exist in the current step, the answer is the error and the list of valid
  actions. There are no hidden transitions.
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

## Measured numbers

Every number here comes from a command in this repository; the linked measurement logs carry the machine,
commit and method. Nothing here is a full load test: the 10,000-agent / 500-active-conversation load test has
not been run (see [Known limitations](#known-limitations)).

### Server footprint

Measured 2026-12-24 at commit `f08717dc` on Fedora 44 x86_64 (Ryzen 5 5600GT, 32,712,308 kB RAM, `rustc
1.100.0`) with `bash scripts/measure-server.sh`, two consecutive runs. The without-model and with-model figures
belong together and should not be published alone.

| What | Measured | Source |
|---|---|---|
| Idle memory, search model not loaded | 49,752–50,880 kB (~49–50 MiB) median; peak equal to idle | [`docs/project/measurements/server-footprint.md`](docs/project/measurements/server-footprint.md) |
| Idle memory, search model loaded | 414,224–415,772 kB (~405 MiB) median; load peak 583,844–585,784 kB (~570–572 MiB) | same |
| Time from process start to the first `/healthz` 200 | 130–700 ms (697 ms on the first run creating databases; later starts 130–180 ms) | same |
| Server binaries | `poph` 61.9 MiB; `poph-extractor` 4.1 MiB | same |
| Matrix module on, 1,000 rooms | +6.5 MB over the server without the module | `bash scripts/measure-memory.sh --mode on --rooms 1000 --messages 1`; [`docs/project/measurements/matrix-memory.md`](docs/project/measurements/matrix-memory.md) |
| Search model download | `model_int8.onnx` 118.1 MB and `tokenizer.json` 9.1 MB, sha256 verified | `poph model install`; [`docs/getting-started/server.md`](docs/getting-started/server.md) |

### Model provider probe

Measured 2026-12-25 at commit `1b8ecc67` on Fedora 44 x86_64 (Ryzen 5 5600GT, 31.2 GiB RAM, RTX 4060 8 GiB)
with `bash scripts/model-check.sh`: six fixed questions, three rounds each, one warm-up turn. Raw method,
tables and limits: [`docs/guides/model-providers.md`](docs/guides/model-providers.md).

| Provider and model | Answers passed | Tool calls correct | Notes |
|---|---|---|---|
| OpenRouter `deepseek/deepseek-v4.1-flash-1214` | 18/18 | 18/18 | reliable path for the launch |
| Ollama `qwen3.5:2b` (GPU, context 32768) | 13/18 | 18/18 | failed off-topic 2/3 and language 3/3 |
| Ollama `qwen3.5:0.8b` (GPU, context 32768) | 10/18 | 14/18 | non-deterministic |

`qwen3.5:4b` and `qwen3.5:9b` were not measured (the download link was throttled); CPU-only inference was not
measured. Keep `OLLAMA_CONTEXT_LENGTH=32768`: the measured long prompt carried 11,405 tokens, 4096 would
truncate it, and 16384 is tight for the prompt plus the 4096-token output cap.

### Public benchmark against Dify and Typebot

The public benchmark in [`bench/report/REPORT.md`](bench/report/REPORT.md) ran the same 30 cases three times on
POP Harness, Dify 1.13.3 and Typebot 3.19.1 with one model (`deepseek-v4.1-flash`) and a fixed business API on
2026-12-06. POP Harness did not come ahead: median resolution was **56.7%** against 76.7% (Dify) and 63.3%
(Typebot); time per resolved conversation was **19.7 s** against 11.3 s (Dify) and 8.1 s (Typebot); tokens per
resolved conversation were 7,048.7 against 7,250.1 and 6,098.5. The 60% resolution gate failed, so the full
150-case round did not run. Data, method and reproduction commands are in [`bench/report/`](bench/report/README.md).

## Known limitations

Check this list before going to production. It is maintained together with the code.

- **Language model.** The model client sits behind an interface (`LlmProvider`), and the bundled provider
  speaks the OpenAI chat dialect (`/chat/completions`, SSE, tools, images). The provider identifier is
  `openai_compativel` (`antigravity2api` is accepted as a legacy name). The documented path is OpenRouter (18/18
  answers and tool calls); a fake server covers the protocol tests. Other compatible endpoints are expected to
  work, but only OpenRouter, Ollama and the fake server were exercised. See
  [`docs/guides/model-providers.md`](docs/guides/model-providers.md).
- **Local models are experimental.** No tested local model was reliable on all six probe questions: `qwen3.5:2b`
  passed 13/18 answers (18/18 tool calls) and `qwen3.5:0.8b` 10/18 (14/18 tool calls); `qwen3.5:4b` and
  `qwen3.5:9b` were not measured, and CPU-only inference was not measured. The `local-model` Compose profile does
  not reserve a GPU by default.
- **Jev.** It is a paid third-party service, off by default. Without it Harness runs each gate's default
  behavior, just without the fast decisions. G1 (transfer) ships off until a new measurement round. The
  measured p50 in [`docs/concepts/jev.md`](docs/concepts/jev.md) is 163–165 ms per call with the external
  service.
- **WhatsApp.** The QR connection uses Evolution API's WhatsApp Web integration (Baileys), which is **not
  Meta's official WhatsApp Business Platform** and is not approved by or affiliated with Meta; WhatsApp can
  restrict or suspend a number connected this way. Use a test or dedicated number. Evolution API **2.4.0 is
  not tested** (it requires an activated license; the package pins 2.3.8). A real number works in production
  through the standard stack (connected since 2026-12-21) and the connection model is documented in the
  WhatsApp guides; the new package path was verified without a real phone, so real QR pairing with the package
  (including on ARM64) is still unverified. In `webhook` mode, messages that fail delivery for more than about
  20 minutes can be lost; `websocket` recovers up to 6 hours but exposes events of all instances to one key.
  See [`docs/getting-started/whatsapp.md`](docs/getting-started/whatsapp.md) and
  [`docs/guides/whatsapp-evolution.md`](docs/guides/whatsapp-evolution.md).
- **Prices in R$.** Prices are displayed in Brazilian reais (R$) for every organization, regardless of
  country. Making the currency configurable is planned after launch.
- **"Why →" only in the agent's Test chat.** The per-turn diagnosis (Jev decisions, retrieved passages, tools,
  timings) appears in the **Test chat** tab; Inbox conversations do not show it.
- **Video and audio.** Inbound audio up to 2:00 is transcribed only when a `[transcription]` provider is
  configured (off by default) and those audio bytes then leave the server (see
  [Data egress](docs/concepts/data-egress.md)). Video is stored but not transcribed: the assistant receives a
  notice, except for WhatsApp GIFs, which can become their first frame when `ffmpeg` is installed.
- **External plugin as a channel.** The contract, the supervisor and the sample plugin are ready and tested,
  but `poph serve` currently starts the plugin only to read its manifest. Receiving and sending customer
  messages through an external plugin inside the server is not wired yet.
- **Scale and benchmark.** No full load test: 10,000 agents and 500 active conversations has not been run, so
  the D-07 memory and throughput targets are targets, not results; search parity with a real agent has not
  been measured. The public benchmark against Dify and Typebot is published as it came out (the resolution gate
  failed). See [Measured numbers](#measured-numbers) and
  [`docs/project/decisions.md`](docs/project/decisions.md).
- **ARM64 and clean-machine install.** The server image and Linux packages are built for x64 and ARM64 by
  workflows with checksums and GPG signatures. The ARM64 package needs Ubuntu 24.04 or newer (glibc 2.39+) and
  was smoke-checked in CI; installing it and pairing WhatsApp on an ARM64 machine have not been tested yet. The
  clean-machine rehearsal of the public guide on x64 and ARM64 is still in progress; the Docker path and the
  x64 package were exercised on the verification machine, and a real `systemctl enable --now` on a clean host,
  the ARM64 package on real hardware and a public ACME certificate have not been executed there. See
  [Limitations in the server guide](docs/getting-started/server.md#limitations).
- **No built-in person accounts in the Console.** The default `token` mode signs in with an admin token: there
  is no built-in sign-up, password login or per-token rate limit. `[auth].mode = "external"` accepts JWTs from
  an external identity provider and maps roles to Console levels (the server refuses global admin tokens in
  that mode).
- **macOS and Windows.** The desktop app builds for macOS arm64 and Windows x64, and its platform code is
  exercised by automated checks on GitHub runners; neither has been tested by hand. The server runtime has
  been tested on Linux only.

## Quick start

**Build and run from source.** For development, contribution, or when you prefer to build locally. Most
users should use the install paths above.

### Requirements

- Linux (x86_64 or ARM64) with a C compiler (`gcc` or `clang`): SQLite and TLS compile C code.
- [Rust](https://rustup.rs). The version (`1.100.0`) is pinned in [`rust-toolchain.toml`](rust-toolchain.toml)
  and `rustup` installs it for you.
- For the Console: Node 22.18 or newer and [pnpm](https://pnpm.io). Node 22 ships `corepack`: run
  `corepack enable` to put `pnpm` on your `PATH`; if the global shims are not writable, prefix the commands
  with `corepack pnpm` (for example `corepack pnpm install`), or install pnpm with `npm install -g pnpm`.
  Without the Console bundle the server starts with a minimal placeholder page instead of the Console.
- A language-model endpoint compatible with the OpenAI chat API, with streaming and tool calls. Without it
  everything starts and the Console works, but the agent cannot answer.
- Optional runtime tool: `ffmpeg` at `/usr/bin`, `/usr/local/bin` or `/opt/homebrew/bin`. The server extracts
  the first frame of a WhatsApp GIF with it (GIFs arrive as MP4 `videoMessage`s); it is not bundled with the
  binaries and is not needed for any other feature. Without it, a GIF keeps the existing video notice instead
  of becoming an image.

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
(`scripts/build-dist.sh`) and the container image do not bundle `ffmpeg`; install it on the server for
WhatsApp GIF first-frame extraction, or the GIFs keep the video notice.

### 2. Check that it runs (no model key)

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
configured, and it becomes `ok` once the endpoint and key are configured as in
[Connect a model](#3-connect-a-model) (or saved from the Console on a managed server). The database lines are
warnings until `poph migrate` creates the files.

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

On a managed server (`poph serve --managed`, the image and the Linux package) the Console **Connect a model**
card saves the model with a test; the plain `poph serve` of this quick start is not managed, so add the `[llm]`
block to `poph.toml`:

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

The endpoint must speak the OpenAI chat API with streaming and tool calls. The measured reliable path is
OpenRouter with a tool-calling model; local alternatives: Ollama at `url_base = "http://127.0.0.1:11434/v1"`
with a pulled model and any non-empty `LLM_API_KEY`, or LM Studio at `url_base = "http://127.0.0.1:1234/v1"`
(see [`docs/guides/model-providers.md`](docs/guides/model-providers.md)). Existing installations whose
environment provides `ANTIGRAVITY_API_KEY` keep it by setting `key_env = "ANTIGRAVITY_API_KEY"` in `[llm]`.

Restart `poph serve` after changing `poph.toml` or the environment. Then install the embedding model:

```bash
poph --config poph.toml model install   # downloads the embedding model (needs internet)
```

The model is about 118 MB, its checksum is verified on download. Without the embedding model the server starts
and warns you, but `consultar_base` and `buscar_produto` stay off.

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

To connect a WhatsApp number, follow [WhatsApp and n8n](docs/getting-started/whatsapp.md) for the package path
or [`docs/guides/whatsapp-evolution.md`](docs/guides/whatsapp-evolution.md) for the client and server details.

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

## Code architecture

A Cargo workspace of small crates with one dependency rule: `poph-types` depends on no other crate, the
capability crates know nothing about the server or the CLI, and `poph-agent` (turn) and `poph-server` (HTTP)
glue the pieces together. The Console in `console/` is TypeScript and React (Vite), embedded in `poph`.

| Crate | What it does |
|---|---|
| `poph-types` | domain types, IDs, errors, contracts, configuration and `Sensitive` |
| `poph-core` | model-provider client (streaming, tools, images, per-org limit) |
| `poph-store` | SQLite (`harness.db`, `rag.db`): single writer, WAL readers, migrations, per-org repositories, backup |
| `poph-rag` | local embedding (ONNX Runtime, int8), batch queue and model install |
| `poph-files` | file intake, content-based type detection, isolated PDF/Office extraction |
| `poph-media` | conversation attachment store (disk or S3/MinIO with SigV4) |
| `poph-jev` | Jev client, gate framework and single question batch |
| `poph-flows` | flow compiler, validator, rules and engine; pure, no database or network |
| `poph-plugins`, `poph-plugin-eco` | stdio plugin supervision and a sample plugin |
| `poph-evolution` | EvolutionAPI (WhatsApp) client |
| `poph-matrix` | Matrix module: Application Service, rooms, spaces and virtual users |
| `poph-mcp` | MCP server core: tool catalogue, access policy, rate limiter |
| `poph-agent` | hot state, per-conversation actors, turn, context, knowledge base, products and cart |
| `poph-retention` | history retention |
| `poph-server` | admin API (axum), authentication, OpenAPI, embedded Console, cluster, channel wiring |
| `poph` | the binary: CLI and `serve` |

Full map, working rules and where each business rule lives: [`AGENTS.md`](AGENTS.md).

## Documentation

Prose documentation lives in [`docs/`](docs/README.md). Start at the cover page, which has the full
documentation map; the sections are:

| Section | What it holds |
|---|---|
| [`docs/getting-started/`](docs/getting-started/README.md) | Install and run the server (Docker and systemd package), desktop app, Console tour, first-flow tutorial and WhatsApp/n8n |
| [`docs/concepts/`](docs/concepts/README.md) | How the system is designed: the turn, flows, the Jev, inbox, Matrix, data egress and the rest |
| [`docs/guides/`](docs/guides/README.md) | How to run and extend it: operations (upgrade, backup), model providers, WhatsApp, MCP and plugins |
| [`docs/reference/`](docs/reference/README.md) | Contracts looked up as needed: configuration, API, data, flow language, Console, glossary |
| [`docs/contributing/`](docs/contributing/README.md) | Maintainer material: documentation style, naming and the test maps |
| [`docs/project/`](docs/project/README.md) | Decisions, measurements (server footprint, Matrix memory and resilience) and retired history |

## Contributing

Contributions are welcome: bug fixes, tests, documentation, channel plugins, new model providers. Before
opening a large pull request, open an issue so we can agree on the design.

- Read [`CONTRIBUTING.md`](CONTRIBUTING.md): how to set up, run the tests, the style and what we expect in a PR.
- The verification command for a pull request is `bash scripts/ci-fast.sh` (formatting, clippy with `-D
  warnings`, tests and the public-name guard, scoped to the changed crates by default; `--full` runs the
  whole workspace); `bash scripts/ci.sh` adds the repository gates, the ARM check,
  licenses and the dependency audit for the weekly run and for a release. The `CI Full` workflow runs the
  full suite weekly on `main` and on pull requests that change `Cargo.lock` or `deny.toml`; pull requests run
  the fast job.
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

Created and maintained by SofaCoding. The project grew out of work on
[POP Atende](https://popatende.com.br) but is independent of it: it does not use its database or import its
code. "POP Harness" and "POP Atende" are SofaCoding product names.

Harness builds on, among others: [axum](https://github.com/tokio-rs/axum), [rusqlite](https://github.com/rusqlite/rusqlite),
[ONNX Runtime](https://onnxruntime.ai) through [`ort`](https://github.com/pykeio/ort), [Starlark](https://github.com/facebook/starlark-rust)
and the [paraphrase-multilingual-MiniLM-L12-v2](https://huggingface.co/sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2) model.
The full list of dependencies and licenses is in `Cargo.lock` and is enforced by `cargo deny`; the third-party
notices bundled in the container image and the Linux packages are in [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md).
