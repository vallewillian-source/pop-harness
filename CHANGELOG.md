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
  (the stored texts become `active`, `message_to_customer` and `without_room`). The
  plugin protocol, the flow event payloads, the tool-call record, the outbox and library file payloads and
  the agent configuration keys are English as well; the Jev wire format keeps the names the external Jev
  service expects.
- **The last Portuguese database columns are English too.** Migration `0026_english_columns` renames
  the five remaining Portuguese columns — the flow name and description, the revision source and schema
  version and the step node id — to `name`, `description`, `source`, `schema_version` and `node_id` in a
  database created by an older version, preserving the rows, indexes and triggers. The migration files
  create the English names directly in a new database.
- **The last Portuguese names in running artefacts are English too.** Forwarding sends `x-poph-map`; the
  cluster report prints `mode: single_instance`; the Jev agent switch is `active`; the Evolution webhook
  answers with the effects `none`, `state`, `echo` and `integration_missing`; the flow tools take
  `flow_id` and `idempotency_key`; the cluster and backup reports and the default model folder
  (`data/models`) are English; and the agent prompt delimiters are `<turn_context>`, `<knowledge_base>`
  and `<found_products>`.

### Changed

- Removed the `grouping_window_ms` agent setting; the turn no longer waits.
- **The turn starts on arrival, without the grouping wait.** The engine no longer pauses before answering a customer
  message. It groups every inbound message that is already stored without a reply into a single reply, and a message
  that arrives while a turn is running is answered by the next turn. The Jev gate **G2** (wait more or process now) is
  removed end to end: the gate and its options, the per-agent and global toggle, the Console card, the labelled set
  `tests/jev/g2.jsonl` and the metrics `poph_turns_wait_grouping_ms`, `poph_turns_windows_stretched_total` and
  `poph_turns_windows_direct_total`. A `g2` key left in a stored gate configuration is ignored without error.
  Migration `0030_turn_messages` adds `turns.messages_json`, the ids of the customer messages each turn answered,
  so the next turn answers a message that arrived while the previous one was running and never answers a grouped
  message twice.

### Added

- Opt-in voice mode for site-chat turns. The `X-Poph-Voice` header on
  `POST /site-conversations/{id}/messages` carries a BCP-47 language tag; the succeeded turn then
  exposes `voice.text` and `voice.instructions` (`language`, `rate`, `pauses`), the `speech` field
  becomes the assistant message, and the provisional `text_delta` events are suppressed. A model
  answer that is not the voice envelope falls back to the raw text with default instructions.
  Migration `0033_site_voice` adds `site_turns.voice_request_json` and `site_turns.voice_json`.
  Without the header nothing changes.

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
