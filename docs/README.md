# POP Harness documentation

POP Harness receives a customer's message, decides what to do, looks things up in the company's knowledge
base and catalog, writes the reply with a language model, delivers it through the channel the message came
from, and records every step so the answer can be explained later. It is designed for people who need to run
many companies' support agents on the same server, keeping each company isolated from the others, and hand
the conversation to a person when needed.

## Start here

- **Evaluate it** — [Getting started](getting-started/README.md) and the
  [desktop install guide](getting-started/desktop.md): the desktop app, the quick start, a Console tour and the
  first-flow tutorial.
- **Install it on a server** — [Install and run the server](getting-started/server.md): Docker Compose or the
  Linux systemd package, first access, model configuration, first answer, updates, full-server backup,
  SSH tunnel and HTTPS.
- **Run it in production** — [Operations](guides/operations/README.md) and [Configuration](reference/configuration.md).
- **Let an AI agent operate it** — [POP Harness Skills](https://github.com/vallewillian-source/pop-harness-skills):
  the official agent skill for an AI agent to install, configure, troubleshoot and operate a self-hosted
  instance without a source checkout. Install it with
  `npx skills add vallewillian-source/pop-harness-skills`; it is an agent-side package, not the server.
- **Integrate with it** — [API](reference/api.md), [Channel contract](reference/channel-contract.md) and
  [WhatsApp through EvolutionAPI](guides/whatsapp-evolution.md).
- **Understand the design** — [Overview](concepts/overview.md) and [Decisions](project/decisions.md).
- **Contribute** — [`CONTRIBUTING.md`](../CONTRIBUTING.md) and [Contributing](contributing/README.md).

## Documentation map

### Getting started

The evaluator path: install the server on Linux, install the desktop app or run it from the terminal, look around
the Console, and work one flow end to end.

- [Getting started](getting-started/README.md) — the path: server install, desktop app or terminal quick start,
  Console tour, first flow, where next.
- [Install and run the server](getting-started/server.md) — requirements with measured numbers, Docker Compose
  and Linux systemd package, first access, model in `.env`/`poph.toml`, first answer, updates, full-server
  backup, SSH tunnel and HTTPS with Caddy.
- [Desktop app install and local server](getting-started/desktop.md) — install on Linux x64, macOS
  arm64 or Windows x64, upgrade from 0.3, the first-run choice, the local setup wizard, data and log
  folders, backup, switching servers, troubleshooting and uninstall.
- [Your first flow](getting-started/first-flow.md) — validate, publish, release and trigger an example flow.
- [WhatsApp and n8n](getting-started/whatsapp.md) — connect a number with the package's Evolution API or your
  own, and run beside n8n.

### Concepts

Explanation pages: how the system is designed and why it behaves the way it does.

- [Overview](concepts/overview.md) — what POP Harness is and where each subject lives.
- [Turn](concepts/turn.md) — the path of a turn, from an incoming message to the reply.
- [Input and output](concepts/input-and-output.md) — idempotency, the durable queue and resumption.
- [Memory and concurrency](concepts/memory-and-concurrency.md) — hot state, one actor per conversation and limits.
- [Conversation summary](concepts/conversation-summary.md) — the rolling summary of a conversation.
- [Agents and instructions](concepts/agents-and-instructions.md) — agent fields, structured instructions and the composer.
- [Knowledge base](concepts/knowledge-base.md) — hybrid search over the org's documents.
- [Products](concepts/products.md) — the product catalog, search and the quote cart.
- [Files](concepts/files.md) — receiving customer files, the agent file library and sending files back.
- [Jev](concepts/jev.md) — the fast-decision client, gates and question batching.
- [Flows and Cases](concepts/flows-and-cases.md) — the runtime behaviour of flows and cases.
- [Inbox](concepts/inbox.md) — human messaging inside the Harness.
- [Matrix](concepts/matrix.md) — the Matrix module's runtime rules.
- [Cluster](concepts/cluster.md) — static routing of orgs between instances.
- [Retention](concepts/retention.md) — deleting history older than each org's retention period.
- [Data egress](concepts/data-egress.md) — every destination the server can contact, what goes there and how to turn it off.

### Guides

How-to pages for operators and integrators.

- [Operations](guides/operations/README.md) — operational runbooks for an installed app.
  - [Start and stop](guides/operations/start-and-stop.md) — first start and restarting the server.
  - [Upgrade the version](guides/operations/upgrade.md) — upgrading a Docker or Linux package installation,
    with the automatic backup before migration and the way back.
  - [Back up and restore an org](guides/operations/backup-and-restore.md) — exporting and rebuilding an org.
  - [Back up and restore the whole server](guides/operations/server-backup.md) — data folder, cipher key,
    managed tokens, PostgreSQL and Evolution volumes.
  - [Add a plugin](guides/operations/add-a-plugin.md) — connecting an integration in an external process.
  - [Calibrate a Jev gate](guides/operations/calibrate-a-jev-gate.md) — deciding a gate's default and
    measuring its effect.
  - [Cluster and forwarding](guides/operations/cluster-and-forwarding.md) — operating more than one instance.
  - [Install a flow](guides/operations/install-a-flow.md) — publishing a flow and diagnosing one that does
    not start.
  - [Build the ARM64 binary](guides/operations/build-arm64.md) — building on the native ARM64 machine.
  - [Matrix acceptance script](guides/operations/matrix-acceptance.md) — the rules the acceptance script
    relies on.
- [Model providers](guides/model-providers.md) — pointing the Harness at a model service.
- [Desktop app](guides/desktop-app.md) — the Tauri 2 desktop app: product profiles, server modes,
  the managed local server, install per system, data folders, upgrade from 0.3, release signing,
  build and release steps, security model, smoke suite and known gaps.
- [WhatsApp through EvolutionAPI](guides/whatsapp-evolution.md) — the EvolutionAPI client, webhook and output.
- [Channel plugin example](guides/channel-plugin-example.md) — a worked example of a channel plugin.
- [Matrix local environment](guides/matrix-local-environment.md) — an isolated development Synapse with two
  Application Services.
- [Variable documents](guides/variable-documents.md) — marking PDF fields in the Files tab, the Send document
  element, the publication freeze, file-or-link delivery, public links and limits.

### Reference

Contracts looked up as needed.

- [Configuration](reference/configuration.md) — `poph.toml`, environment variables, logs and `poph doctor`.
- [API](reference/api.md) — the admin API at `/admin/v1`.
- [Data](reference/data.md) — the `harness.db` and `rag.db` schemas and migrations.
- [Flow language](reference/flow-language.md) — the flow script dialect, its IR and diagnostics.
- [Channel contract](reference/channel-contract.md) — roles, events and the integration contract.
- [Plugin protocol](reference/plugin-protocol.md) — the contract a channel plugin implements.
- [Backup format](reference/backup-format.md) — the single-file org backup format.
- [Assistant](reference/assistant.md) — the `assistant` module contract.
- [Console](reference/console.md) — the web Console served by the binary.
- [Glossary](reference/glossary.md) — the domain terms of POP Harness.

### Contributing

Maintainer material.

- [Documentation style](contributing/documentation-style.md) — where a page goes and how it is shaped.
- [Console development](contributing/console-development.md) — the Console's API layer, build, tests and
  internationalisation rules.
- [English names](contributing/english-names.md) — the canonical dictionary behind the rename gates.
- [Tests](contributing/tests/README.md) — what the CLI and server test files prove.
  - [CLI tests](contributing/tests/cli-tests.md) — what each file under `crates/poph/tests/` proves.
  - [Server tests](contributing/tests/server-tests.md) — what each file under `crates/poph-server/tests/`
    proves.

### Project

Decisions, measurements and retired history.

- [Decisions](project/decisions.md) — the decision log.
- [Measurements](project/measurements/README.md) — what was measured in the Matrix module.
  - [Matrix memory](project/measurements/matrix-memory.md) — the module's memory cost and mirroring
    throughput.
  - [Matrix resilience](project/measurements/matrix-resilience.md) — what was proven about the module not
    delaying the customer's service.
- [History](project/history/README.md) — frozen records kept for traceability.
  - [Python handoff](project/history/python-handoff.md) — the retired bridge to the predecessor backend.
  - [Flow parity](project/history/flow-parity.md) — the parity record with the predecessor flow engine.

## Related material outside `docs/`

- [`README.md`](../README.md) — what the product is, quick start and measured numbers.
- [`ROADMAP.md`](../ROADMAP.md) — what comes next and the status of each item.
- [`CHANGELOG.md`](../CHANGELOG.md) — notable changes per release.
- [`console/UX_SPEC.md`](../console/UX_SPEC.md) — the Console requirements base.
- [`bench/report/REPORT.md`](../bench/report/REPORT.md) — benchmark report.
- `/admin/v1/openapi.json` — the OpenAPI document served by the binary when it runs.

## Conventions

Pages follow the Diataxis quadrants plus `contributing/` and `project/`; see the
[documentation style guide](contributing/documentation-style.md) for placement, naming and link rules.
