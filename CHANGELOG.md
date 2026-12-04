# Changelog

All notable changes to this project are recorded in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project follows
[Semantic Versioning](https://semver.org/). In the `0.x` series any version may bring an incompatible
change; it is always marked **Breaking** in the notes.

## [Unreleased]

### Breaking

- **The repository is English only.** Every published name changed to its English form — tables, columns,
  indexes, triggers, routes, `operationId`s, JSON fields, `poph.toml` keys, CLI commands and flags, environment
  variables, metric names, plugin protocol terms and the words of the flow language — with no alias and no
  compatibility shim. A database created before the rename is not migrated — build a new one and let the server
  or `poph migrate` build it; the one exception is the column rename in `0026_english_columns`, which upgrades
  an existing database in place. A flow script (`.star`) written before the rename is not migrated: rewrite it
  against [`docs/FLOW_LANGUAGE.md`](docs/FLOW_LANGUAGE.md). The only Portuguese kept is the Console translation
  catalogue, `console/src/i18n/pt-BR/`, plus the vocabulary and external-contract files listed in the
  [Language policy](AGENTS.md#language-policy).
- **The stored values and keys are English too.** Migration `0024_english_stored_values` rebuilds
  `cases`, `case_events`, `flow_executions`, `flow_execution_steps`, `flow_effects` and
  `matrix_failure_notices` with English checks and values, and translates the rows it finds
  (`ativa`→`active`, `mensagem_ao_cliente`→`message_to_customer`, `sem_sala`→`without_room`). The
  plugin protocol, the flow event payloads, the tool-call record, the outbox and library file payloads and
  the agent configuration keys are English as well; the Jev wire format keeps the names the external Jev
  service expects.
- **The last Portuguese database columns are English too.** Migration `0026_english_columns` renames
  `flows.nome` to `name`, `flows.descricao` to `description`, `flow_revisions.fonte` to `source`,
  `flow_revisions.schema_versao` to `schema_version` and `flow_execution_steps.no_id` to `node_id` in a
  database created by an older version, preserving the rows, indexes and triggers. The migration files
  create the English names directly in a new database.
- **The last Portuguese names in running artefacts are English too.** Forwarding sends `x-poph-map`; the
  cluster report prints `mode: single_instance`; the Jev agent switch is `active`; the Evolution webhook
  answers with the effects `none`, `state`, `echo` and `integration_missing`; the flow tools take
  `flow_id` and `idempotency_key`; the cluster and backup reports and the default model folder
  (`data/models`) are English; and the agent prompt delimiters are `<turn_context>`, `<knowledge_base>`
  and `<found_products>`.

### Added

- Per-organization HTTP tools declared in the server configuration and enabled in structured agent instructions.
  Site conversations retain the existing tool allowlist.

- Multi-tenant customer-service engine in Rust: orgs, agents with structured instructions, departments,
  categories, products with a quote cart, and a per-agent file library.
- Knowledge base with hybrid search (vector and text) and local embeddings in ONNX (int8).
- The Jev, with eight fast-decision gates (G1 to G8), measured against labelled sets, and G9 to start flows.
- WhatsApp through EvolutionAPI as a native channel, and a channel contract for external processes
  (JSON-lines over stdio).
- Flows written in Starlark, with immutable revisions, per-agent permission and one Case per conversation.
- Optional Matrix module: one room per conversation, spaces per department, agent replies in Element and
  pausing the AI agent.
- Admin API at `/admin/v1` with OpenAPI 3.1, embedded web Console and the `poph` CLI.
- Static routing between instances with signed forwarding, org backup and restore, history retention,
  Prometheus metrics and `poph doctor`.
- Community files: licence, contributing guide, code of conduct, security policy, issue and pull request
  templates.
