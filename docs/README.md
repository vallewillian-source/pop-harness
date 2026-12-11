# POP Harness documentation

POP Harness receives a customer's message, decides what to do, looks things up in the company's knowledge
base and catalog, writes the reply with a language model, delivers it through the channel the message came
from, and records every step so the answer can be explained later. It is designed for people who need to run
many companies' support agents on the same server, keeping each company isolated from the others, and hand
the conversation to a person when needed.

## Start here

- **Evaluate it** — [Quick start](../README.md#quick-start) in the root README.
- **Run it in production** — [Operations](guides/operations/README.md) and [Configuration](reference/configuration.md).
- **Integrate with it** — [API](reference/api.md), [Channel contract](reference/channel-contract.md) and
  [WhatsApp through EvolutionAPI](guides/whatsapp-evolution.md).
- **Understand the design** — [Overview](concepts/overview.md) and [Decisions](project/decisions.md).
- **Contribute** — [`CONTRIBUTING.md`](../CONTRIBUTING.md) and [Contributing](contributing/README.md).

## Documentation map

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
- [Files](concepts/files.md) — receiving customer files and sending files back.
- [Jev](concepts/jev.md) — the fast-decision client, gates and question batching.
- [Flows and Cases](concepts/flows-and-cases.md) — the runtime behaviour of flows and cases.
- [Inbox](concepts/inbox.md) — human messaging inside the Harness.
- [Matrix](concepts/matrix.md) — the Matrix module's runtime rules.
- [Cluster](concepts/cluster.md) — static routing of orgs between instances.
- [Retention](concepts/retention.md) — deleting history older than each org's retention period.

### Guides

How-to pages for operators and integrators.

- [Operations](guides/operations/README.md) — operational runbooks for an installed app.
- [Model providers](guides/model-providers.md) — pointing the Harness at a model service.
- [WhatsApp through EvolutionAPI](guides/whatsapp-evolution.md) — the EvolutionAPI client, webhook and output.
- [Channel plugin example](guides/channel-plugin-example.md) — a worked example of a channel plugin.
- [Matrix local environment](guides/matrix-local-environment.md) — an isolated development Synapse with two
  Application Services.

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
- [English names](contributing/english-names.md) — the canonical dictionary behind the rename gates.
- [Tests](contributing/tests/README.md) — what the CLI and server test files prove.

### Project

Decisions, measurements and retired history.

- [Decisions](project/decisions.md) — the decision log.
- [Measurements](project/measurements/README.md) — what was measured in the Matrix module.
- [History](project/history/README.md) — frozen records kept for traceability.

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
