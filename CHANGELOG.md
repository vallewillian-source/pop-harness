# Changelog

All notable changes to this project are recorded in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project follows
[Semantic Versioning](https://semver.org/). In the `0.x` series any version may bring an incompatible
change; it is always marked **Breaking** in the notes.

## [Unreleased]

### Added

- **Active contact: start a conversation with anyone, from one place.** The Console modal and the app sheet
  (organization contacts, channel contacts, a colleague or a new number) verify the number on the selected
  WhatsApp line before opening anything, then create, reopen or take over the conversation at a personal or
  department destination — sending nothing until the opener types the first message. The routes are
  `GET …/active-contact/targets`, `POST …/active-contact/check` (a preview that writes nothing) and
  `POST …/active-contact`, gated by write level for an identified person, with the check limits (10 per
  minute per person; 20 per minute and 500 per day per line; a valid result reused for 10 minutes) and
  `active_contact.available` in `GET /capabilities`. On a company line the verified number becomes an org
  contact at once, even for a personal destination, with no link back to that conversation. Migration
  `0048_active_contact` adds `personal_owner_id`, `last_outbound_at` and `assistant_after_first_message` to
  `conversations`. The full rules — who sees a personal conversation, the reopen matrix and where a
  customer's reply lands — are in [`docs/concepts/inbox.md`](docs/concepts/inbox.md).

### Changed

- **Breaking: managers, administrators and org tokens no longer see other people's personal conversations.**
  A personal conversation (`personal_owner_id` set) is now visible only to its owner — in lists, search,
  counters, detail, messages, files, events, pushes, Cases, flow runs, analytics, the assistant tools, MCP
  and the Matrix mirror — and answers `404` like a conversation that does not exist. This inverts the
  previous rule under which a manager authority saw every conversation of the organization.

## [0.5.1] - 2026-12-30

### Added

- **The assistant has a face.** In the Console it is now an animated mascot that shows what it is
  doing: waiting, listening, thinking, searching, writing, using the screen, asking for approval, done
  or in trouble. It searches while the server looks up data, the knowledge base or products. It stands
  still when the system asks for reduced motion and stops drawing while the tab is hidden. The Console
  menu and the app use the same figure as a still icon. How to add an animation is in
  [`console/src/mascot/README.md`](console/src/mascot/README.md).
- **Daily update check and administrative notice.** `poph serve` reads the public release file
  `https://github.com/vallewillian-source/pop-harness/releases/latest/download/update.json` at most once per
  24 hours (cached with its timestamp in `<data>/update-check.json`) and exposes the result only to platform
  identities at `GET /admin/v1/instance/update`: `enabled`, `current_version`, `latest_version`, `available`,
  `urgent`, `checked_at`, `notes`, `url` and `command`. The request is a plain `GET` of the fixed public file,
  with no installed version, installation name, usage or other identification; a missing network or an error
  is silent and never blocks boot or the routes. `POPH_UPDATE_CHECK=false` (or `[update_check] enabled = false`)
  turns it off; it is already off by default on installations with `auth.pop_auth = true` (the external identity
  that offers the account screens) unless explicitly enabled.
- **Message replies (quoting) end to end.** A message can quote one earlier message of the same
  conversation, in customer chats (WhatsApp through Evolution, both directions), on the personal
  line and in internal chats. The quoted summary is stored in the new `message_replies` table
  (migration 0046; at most 600 characters of text and 16 KiB of thumbnail per quote, 1 MiB of
  thumbnail data per page), with the states `linked`, `missing`, `other_conversation` and
  `other_chat` and the delivery outcomes `pending`, `sent` and `skipped` ("Sent without the quote
  on WhatsApp"). The four send routes accept `reply_to_message_id` and report `can_reply`/`reply`
  on every message; the MCP tools expose the same fields with `reply` marked untrusted and never
  carry a thumbnail. Channels declare `capabilities.reply` (the protocol version stays 1) and fill
  `InboundEvent.reply` / receive `SendText.reply` and `SendFile.reply`; on WhatsApp the quote is
  always sent with its content, never by id alone. The Console and the app offer Reply from the
  message menu (plus double-click and `Alt+R` in the Console, swipe and long-press in the app), a
  composer banner with per-conversation drafts, and a jump to the original; the assistant receives
  one quoted-context line per replying message.

## [0.5.0] - 2026-12-25

### Breaking

- **The repository is English only.** Every published name changed to its English form — tables, columns,
  indexes, triggers, routes, `operationId`s, JSON fields, `poph.toml` keys, CLI commands and flags, environment
  variables, metric names, plugin protocol terms and the words of the flow language — with no alias and no
  compatibility shim. A database created before the rename is not migrated — build a new one and let the server
  or `poph migrate` build it; the one exception is the column rename in `0026_english_columns`, which upgrades
  an existing database in place. A flow script (`.star`) written before the rename is not migrated: rewrite it
  against [`docs/reference/flow-language.md`](docs/reference/flow-language.md). The only Portuguese kept is the Console translation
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

- **Engine LLM defaults are neutral.** `[llm]` now defaults to `provider = "openai_compativel"`,
  `key_env = "LLM_API_KEY"`, and empty `url_base` and `model`. Without both `url_base` and `model` the
  instance is unconfigured and runs without a model endpoint: `poph doctor` shows a warning naming
  `[llm] url_base` and `model`, `poph serve` keeps the turn off, `poph chat` refuses with a message naming
  both keys, and the capabilities route reports `llm.configured = false` and an empty `default_model`.
  Configurations that set `[llm]` explicitly keep every value they already have, and `antigravity2api`
  stays accepted as a legacy provider name. A configuration without `[llm]` url_base and model must set
  both in `[llm]` to enable the agent; an installation that relied on the old implicit defaults with
  `ANTIGRAVITY_API_KEY` must set `[llm]` explicitly, including `key_env = "ANTIGRAVITY_API_KEY"` when it
  keeps that variable, because the old implicit `http://127.0.0.1:8045/v1` and
  `gemini-3.8-flash-tiered` defaults are gone.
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

- **Managed server mode and first run in the browser.** `poph serve --managed` (the startup path of the
  container image and the systemd unit) keeps the encryption key in `secrets/cipher.key`, writes the first
  admin token once to `first-admin-token`, refuses to create a new key over an existing database, takes an
  exclusive lock on the data folder, and copies each database coherently before migrating (see Upgrading).
  Existing `poph.toml` and environment configuration keeps working and takes priority; managed mode only
  fills in what is missing.
- **Connect a model in the Console.** The model instance API plus a **Connect a model** flow in Console
  setup: pick or create an instance, test the connection (including a tool call), see the states, reload,
  and the provider key is never sent back to the browser.
- **Try the example company.** First-run setup offers a fictitious example company in English (one
  assistant, six knowledge articles, six products priced in dollars) with three suggested questions that
  open the test tab, so the harness can be tried without any real data.
- **Server installation paths and operator guides.** The Linux server ships as a multi-architecture
  container image and as signed tarball packages (`pop-harness-server-<version>-linux-x64.tar.gz` and
  `pop-harness-server-<version>-linux-arm64.tar.gz`, each with `SHA256SUMS` and a GPG signature).
  [`docs/getting-started/server.md`](docs/getting-started/server.md) covers installation by image/Compose
  and by package/systemd; the operations guides cover
  [backup and restore](docs/guides/operations/server-backup.md),
  [upgrading](docs/guides/operations/upgrade.md), [WhatsApp and n8n](docs/getting-started/whatsapp.md) and
  the technical [WhatsApp/Evolution reference](docs/guides/whatsapp-evolution.md), and
  [what leaves the server](docs/concepts/data-egress.md) lists every external destination by configuration.
- **One version number.** The workspace crate version, `poph --version`, the desktop app, the image labels
  and the packages are all `0.5.0`; `scripts/check-version.sh` (run by `scripts/ci-fast.sh`) fails when any
  of them drifts from the workspace `Cargo.toml`.
- **Desktop release artifacts are GPG-signed.** The `desktop-release` workflow gains a `sign` job
  (`ubuntu-22.04`, after the three platform builds) that signs a combined `SHA256SUMS` covering the
  four release files plus a detached `.asc` per asset, and uploads
  `POP-Harness-Desktop-<version>-signatures`. The dedicated release-signing public key
  (fingerprint `3D7AFBF698C4756187B1607B18EC990C79A08AFB`, expires 2029-12-20) is committed at
  `keys/pop-harness-release-signing.asc`; see Release signing in
  [`docs/guides/desktop-app.md`](docs/guides/desktop-app.md).
- **Websocket inbound mode for Evolution, with a doctor check and operator guide.** `[evolution].inbound = "websocket"`
  makes poph open an outbound Socket.IO connection to Evolution and receive every instance's events over it
  (default `webhook` unchanged), for deployments Evolution cannot call back (rootless Docker, a laptop, a
  changing DHCP address, the desktop app); the per-instance webhook is disabled in this mode, and messages
  missed while the socket was down are recovered from Evolution's store on reconnect and periodically
  (`[evolution.websocket]` lookback, overlap, interval and reconnect backoff). `poph doctor` gains an
  `Evolution event socket` check in websocket mode (ok / auth refused / unreachable / protocol error, key never
  printed). The mode choice, the required Evolution environment (`WEBSOCKET_ENABLED`, `WEBSOCKET_GLOBAL_EVENTS`,
  `WEBSOCKET_ALLOWED_HOSTS` matching no address, `DATABASE_SAVE_DATA_NEW_MESSAGE`), the security note and
  rollback are documented in
  [`docs/guides/whatsapp-evolution.md`](docs/guides/whatsapp-evolution.md#inbound-modes).
- **Official MCP server, guide and smoke proof.** `POST /mcp` exposes the administrative API to
  MCP clients (protocol versions 2026-07-28 and 2025-11-25) with per-org enablement in
  **Company → MCP**, `mcp`-audience keys at `read`/`write`/`admin` levels, toolsets with URL
  filters, an external-action policy, rate limits and `via=mcp` audit. New
  [`docs/guides/mcp.md`](docs/guides/mcp.md) (also served as the `poph://docs/mcp-guide` static
  resource), a Playwright `@mcp` spec over the Console tab plus JSON-RPC calls, and
  `scripts/mcp-smoke.sh <base> [token-file]`, a curl smoke that discovers the server, lists and
  calls read-only tools and checks the negative paths (401/403) without printing the token.
- **Contact and account avatars in the inbox.** WhatsApp contact and group pictures (and the connected account
  picture on device messages) are fetched from Evolution through a stored-first lookup with a live
  `fetchProfilePictureUrl` fallback, downloaded safely (host allowlist, HTTPS default, 256 KiB, JPEG/PNG/WebP,
  ≤ 1024 × 1024, no redirects or IP-literal URLs), validated and cached in the isolated `contact_avatars` table
  (migration `0038`) and `<data>/avatars` folder (`0600`), excluding them from backups and history retention. The
  refresh worker is on demand (webhook, list/detail, route miss), deduplicated with a lease and quotas, backs off on
  failure and keeps the old valid picture; pictures are soft-stale at day 14 and hard-expire at day 20, so a changed
  WhatsApp picture can take up to 20 days (or `poph avatars purge` plus a view). The admin API adds
  `avatar_version`/`account_avatar_version`, the authorized `…/conversations/{id}/avatar` route with private
  `max-age` capped by validity, ETag/304, `nosniff`, sandbox CSP and `same-origin`, the ids-only
  `conversation.avatar` SSE event and the `blob:` Console CSP; the Console shows the pictures in the list row,
  conversation header and message heads with in-place updates, initials while missing and no layout shift. Docs cover
  configuration, behavior, privacy and logs; the isolated proof is one command:
  `python3 scripts/avatars-sim.py --binary <poph> --out <dir>` (fake Evolution, fake CDN, fake LLM, real binary and
  browser, SIMULATED report and screenshots); see
  [`docs/concepts/inbox.md`](docs/concepts/inbox.md#12-contact-avatars).
- **Conversation files stored in S3/MinIO and shown in the Console.** Console users can attach one file per message
  (JPEG, PNG, WebP, GIF, PDF, DOCX, XLSX, PPTX or XLS) to WhatsApp conversations and internal chats through
  `POST …/conversations/{id}/files` and `POST …/internal-conversations/{id}/files` (multipart `file`,
  `client_message_id`, optional `caption`; idempotent; `413 file_too_large`, `415 file_type_not_accepted`,
  `409 files_not_supported`, `503 storage_unavailable`). Inbound WhatsApp images and documents are downloaded
  server-side through Evolution and stored with `stored_at`; failed, expired, oversize or unaccepted files keep the
  message and add the `File`/`FileTooLarge`/`FileUnavailable` history text, and the webhook never fails because of
  media. Attachments live in the local blob copy and, with `[media] backend = "s3"`, in
  `<prefix>orgs/<org>/attachments/<sha256>`; the per-file limit `[media] max_file_bytes` defaults to 20,971,520
  bytes and is enforced on real bytes everywhere (exactly the limit passes, `limit + 1` fails), with secrets read
  only from the environment variables named in `[media.s3]`. A five-minute reconciler uploads pending rows
  (`stored_at IS NULL`) after a store outage and an hourly sweep removes unreferenced objects; download is
  authorized by bearer and visibility/participation, with the optional `exp`/`sig` path still accepted. Migration
  `0039_attachment_storage` adds `attachments.stored_at` and a partial index (additive; previous binary opens the
  migrated database; rollback is the previous binary with `backend = "disk"`, bucket objects kept). Routes, limits,
  failure texts, the ARQ-00 Evolution 2.3.7 image/document rule and operational notes (prefix trailing slash,
  deleted-org prefixes, sweep memory, pre-existing `metadata.remote_jid`) are documented in
  [`docs/concepts/inbox.md`](docs/concepts/inbox.md#6-attachments),
  [`docs/reference/api.md`](docs/reference/api.md#attachments),
  [`docs/reference/configuration.md`](docs/reference/configuration.md#conversation-media-media-and-medias3) and
  [`docs/guides/whatsapp-evolution.md`](docs/guides/whatsapp-evolution.md). The isolated proof is one command:
  `python3 scripts/media-sim.py --binary <poph> --out <dir>` (temporary Harness, real MinIO test bucket, toggle
  proxy, fake Evolution and LLM, real browser; `report.json` and screenshots labelled SIMULATED).
- **WhatsApp message reactions.** Reactions arrive through the Evolution webhook (account, contact and group
  participants, add/change/remove with duplicate, reorder and early-arrival convergence), are stored per chat
  with tombstones and a revision per message, and are recovered by per-chat `findMessages` reconciliation.
  Operators add, change and remove the account's reaction from the Console (`PUT`/`DELETE …/messages/{id}/reaction`,
  inline through Evolution, persisted only on confirmation); reads carry `reactions`, `reactions_revision` and
  `can_react` on the message list and a batch route, and the ids-only `message.reactions` event patches the pill
  in the open Console without reload, turn, unread or list-order effects. Migration `0037_message_reactions` is
  additive. The isolated multi-user proof is one command:
  `python3 scripts/reactions-sim.py --binary <poph> --out <dir>` (fake Evolution and LLM, fictitious seeding,
  browser scenarios, latency samples and `report.json`); see
  [`docs/concepts/inbox.md`](docs/concepts/inbox.md#11-message-reactions).
- **Prompt language for the assistant model: Brazilian Portuguese (`pt-BR`), English (`en`) and
  Spanish (`es`).** The agent locale is resolved from the explicit `tone.language` key of the
  structured instructions: `pt` and its variants, `portuguese` and `brazilian portuguese` resolve to
  `pt-BR`; `en`, `english` and `es`/`spanish` and their variants resolve to English and Spanish; an
  empty value, `auto` or `automatic` uses English with an instruction to reply in the customer's
  language; any other value falls back to English and keeps the written value; a missing key,
  unparsable JSON, `{}` or no instructions uses English and keeps the stored text unchanged. A new
  structured save serializes the default `pt-BR`. The effective instructions text and every
  system-generated prompt surface are composed on read — no migration, schema change or API shape
  change — so a stale stored row reads in the agent's current language without being rewritten, and
  saving a new language invalidates the live hot cache for the next turn without a restart. The
  locale covers the composed instructions, the `<turn_context>` and volatile blocks, knowledge and
  product blocks, flow catalogue and step block, engine tool definitions, results and errors, G6 and
  guard corrections, default replies, the summary request and the site chat path. Published
  identifiers are preserved: the prompt delimiters, tool names, parameter and schema keys, enums,
  the `error:` prefix and the machine codes recorded in `turns.tools_json`. Authored text, Jev judge
  prompts and options, logs, audit records, API errors and the Console copilot are out of scope; the
  narrow language-policy exception for the locale catalogues and their fixtures is stated in
  [`AGENTS.md`](AGENTS.md#language-policy). Proof:
  `crates/poph-agent/tests/prompt_locale_turn.rs`, with the documentation in
  [`docs/concepts/agents-and-instructions.md`](docs/concepts/agents-and-instructions.md#8-prompt-language)
  and [`docs/concepts/turn.md`](docs/concepts/turn.md#16-prompt-language-in-the-turn).
- The Console side panel switches organisation for account sessions: with more than one membership the
  company header (expanded) and the brand seal (collapsed) open a sorted menu with the current organisation
  marked, the unsaved-changes dialog runs before the switch, the trigger is disabled while switching,
  failures keep the current organisation with a banner message, and stale organisation addresses redirect
  to the active home. Token sessions are unchanged.
- Per-organization HTTP tools declared in the server configuration and enabled in structured agent instructions.
  Site conversations retain the existing tool allowlist.

- Multi-tenant customer-service engine in Rust: orgs, agents with structured instructions, departments,
  categories, products with a quote cart, and a per-agent file library.
- Knowledge base with hybrid search (vector and text) and local embeddings in ONNX (int8).
- The Jev, with eight fast-decision gates (G1 to G8), measured against labelled sets, and G9 to start flows.
- WhatsApp through EvolutionAPI as a native channel, and a channel contract for external processes
  (JSON-lines over stdio).
- **WhatsApp channels created through the API now work end to end in `poph serve`, with no
  `[[evolution.instances]]` declaration and no restart.** The effective instance name is the configured
  `evolution_instance_name`, else the declared name, else `poph-<integration id without hyphens>` (legacy
  `{}` rows pair under the derived name, with no migration). The webhook, media download, output loop and
  flow effects resolve the channel from the database; its secret is derived from `POPH_CIPHER_KEY`
  (HMAC-SHA256, never stored) and is re-registered at startup. The new optional
  `[evolution].webhook_base_url` sets the callback address; without it, pairing works and the `qrcode`
  and `state` responses carry `phone` (digits or `null`) and `inbound` (`ready`/`not_configured`).
  Provisioned instances ignore groups (`groupsIgnore`) and get the six instance settings; the pairing
  code path returns the code or `pairing_note: "unavailable"`; disconnect is idempotent and deleting
  the integration logs out and deletes the instance. A real number was proven in production on 2026-12-21
  (QR pairing, real inbound and outbound payloads), and the connection path is documented in
  [`docs/getting-started/whatsapp.md`](docs/getting-started/whatsapp.md) and
  [`docs/guides/whatsapp-evolution.md`](docs/guides/whatsapp-evolution.md).
- Flows written in Starlark, with immutable revisions, per-agent permission and one Case per conversation.
- Optional Matrix module: one room per conversation, spaces per department, agent replies in Element and
  pausing the AI agent.
- Admin API at `/admin/v1` with OpenAPI 3.1, embedded web Console and the `poph` CLI.
- Static routing between instances with signed forwarding, org backup and restore, history retention,
  Prometheus metrics and `poph doctor`.
- Community files: licence, contributing guide, code of conduct, security policy, issue and pull request
  templates.

### Fixed

- **The Console no longer answers "number not registered" for a connected WhatsApp channel.** The number
  Evolution reports for the linked device (`ownerJid`) is mirrored into the integration configuration as
  `phone` (digits only) when the webhook reports `connected` and at startup for an instance that is
  already open, so the surfaces that read `configuration.phone` show it. The mirror never bumps the
  integration version, so an edit the operator already has open keeps its `If-Match`, and the number is
  never logged.

### Documentation

- `docs/` reorganized into sections with a cover page (`docs/README.md`).

### Known limitations

- **Model reliability needs an OpenAI-compatible provider.** In the recorded measurements the common
  OpenRouter provider (`deepseek/deepseek-v4.1-flash-1214`) answered 18/18 questions with 18/18 tool
  calls; no tested local model was reliable (`qwen3.5:2b` 13/18, `qwen3.5:0.8b` 10/18; `qwen3.5:4b` and
  `9b` were not measured). The bundled `local-model` Compose profile is experimental; set
  `OLLAMA_CONTEXT_LENGTH=32768` (the example already does) and expect to validate answers before relying
  on a local model. See [`docs/guides/model-providers.md`](docs/guides/model-providers.md).
- **Scale was not measured at the stated targets.** The load target of 10,000 agents with 500 active
  conversations has not been run; published numbers are partial measurements (idle memory, storage
  microbenchmarks), each with its command in the repository.
- **WhatsApp is an unofficial connection.** Pairing uses a QR code through the Evolution API, which can
  lead to restrictions on the number. The bundled Evolution is pinned to 2.3.8; 2.4.0 (which requires a
  licence) was not tested.
- **The `Why →` explanation of a turn is available in the test tab only**, not in the inbox conversation.
- **Product prices are shown in Brazilian real (R$)** regardless of the country or language configured.
- **There is no hosted demo.** Installation is local: image/Compose or the Linux package.
- **Delivery is at least once.** A message can be delivered more than once (for example when the process
  stops between recording the send and confirming it); consumers must tolerate duplicates.
- The software is distributed under the AGPL-3.0-or-later licence with **no legal advice** about its
  obligations; confirm them with a lawyer before offering the harness as a network service.

### Upgrading

- **Database schema version is 45** (`harness.db`; `rag.db` stays at version 0). Since 0.4.0 (schema 42)
  the new migrations are `0043_media_processing`, `0044_attachment_declared_size` and `0045_contacts`;
  this release adds no further migration. `GET /healthz` reports it as `databases.harness`.
- **Docker Compose:** take a full backup (see the
  [server backup guide](docs/guides/operations/server-backup.md)), pin the new image tag in `deploy/.env`
  (`POPH_IMAGE=ghcr.io/vallewillian-source/pop-harness:0.5.0`) and recreate the harness service.
- **Linux package (systemd):** stop the service, take a full backup, install the new package and start
  the service again. When upgrading outside managed mode, run `poph migrate` with the service stopped.
- **Managed mode protects the upgrade:** `poph serve --managed` copies each existing database coherently
  (`VACUUM INTO`) into `<data>/backups/<schema-version>-<UTC-timestamp>/` before migrating, aborts
  startup without migrating if the copy fails, and keeps the three newest backup folders. A database
  newer than the binary makes startup fail before anything changes; migrations only move forward, so
  the way back is restoring the copy. Current `poph.toml`/environment configuration keeps working and
  has priority over managed defaults. Full steps:
  [`docs/guides/operations/upgrade.md`](docs/guides/operations/upgrade.md). Databases created before the
  English rename are still not migrated, except for the in-place column rename in `0026_english_columns`
  (see Breaking).

## [0.4.0] - 2026-12-22

### Breaking

- **Tauri 2 is the only desktop shell.** Electron source, scripts, dependencies and build paths are
  removed; one `desktop/` package builds the POP Harness app for Linux x64, macOS arm64 and Windows
  x64. The final identity has no name or path suffix: **POP Harness**, executable/icon/Wayland app
  id `pop-harness`, identifier `io.github.vallewillian-source.popharness` and `pop-harness.desktop`.
- **Desktop data folders moved to the identifier.** Settings, webview data and the local server now
  live under `<appId>`: Linux `~/.config/<id>` and `~/.local/share/<id>/server`, macOS
  `~/Library/Application Support/<id>/server`, Windows `%LOCALAPPDATA%\<id>\server`. Local-server
  settings, secrets and data from 0.3 are not migrated and stay in the old folders; 0.3
  `safe_storage` secrets are refused (`legacy_safe_storage`). Uninstall 0.3 before installing 0.4
  and start a new local setup; remote-server users reconnect once.

### Added

- **Desktop app on three systems.** Linux x64 AppImage with `desktop/scripts/install-appimage.sh` for
  the GNOME app grid and icon cache refresh; macOS arm64 `.dmg`/`.zip` ad-hoc signed; Windows x64
  per-user NSIS setup with the WebView2 bootstrapper. Same product profile, server modes, local
  setup wizard, managed local server, automatic Console sign-in (`consoleHost.localSession`),
  native notifications, downloads with saved-file notice, single instance, start at login,
  tray/menu and Dock/macOS reopen on all three systems; openers run without a shell (`xdg-open`,
  `/usr/bin/open`, `explorer.exe`). `.github/workflows/desktop-release.yml` builds on `ubuntu-22.04`,
  `macos-15` and `windows-2022`, collects
  `POP-Harness-Desktop-<version>-{linux-x86_64.AppImage,macos-arm64.dmg,macos-arm64.zip,windows-x64-setup.exe}`
  with `SHA256SUMS`/`SIZES.txt`, and GPG-signs them into
  `POP-Harness-Desktop-<version>-signatures`. The version source is `desktop/package.json`;
  `desktop-portability` runs core tests and OS integration checks on macOS and Windows.
- **One desktop guide.** `docs/guides/desktop-app.md` covers install per system, data folders,
  upgrade from 0.3, download verification, signing, build and release, security model, smoke suite
  and known gaps; the old parallel guide is removed.

### Known limitations

- Linux cookies are stored unencrypted and the WebKitGTK web-process sandbox is off by default
  (`WEBKIT_FORCE_SANDBOX=1` opt-in); hardening is deferred.
- macOS and Windows builds are verified by automated checks on GitHub runners only; no hands-on
  test. Builds are ad-hoc signed (macOS) or unsigned (Windows), so Gatekeeper/SmartScreen warn;
  macOS Notification Center needs a signed bundle and user approval; Windows toast focus/`silent`
  limits and the NSIS setup icon are documented gaps.
- The Linux AppImage is larger (about 219 MB) because it bundles WebKitGTK and GStreamer media
  plugins. No auto-update, Intel Mac, Linux arm64 or Windows arm64 builds; `rpm`/`deb`/Flatpak are
  not built.

## [0.3.0] - 2026-12-20

### Added

- **Desktop app: pre-onboarding choice, managed local server and automatic Console sign-in.** The
  POP Harness desktop profile starts with a choice between **Use this computer as the server** and
  **Connect to an existing server**; the local path runs a four-step setup wizard (system check,
  organization, OpenAI-compatible provider with a `GET {url_base}/models` connection test or
  Configure later, optional ~127 MB search-model download, ordered provisioning with retry, cancel
  and resume, and a Done step with Start at login and Open Console) without a terminal. The app
  renders `poph.toml` (`127.0.0.1`, port 7480 or 7481–7499, token mode, disk media, Argon2 token
  hash), keeps `POPH_CIPHER_KEY`, the provider key and the admin token in `secrets.bin` (Electron
  `safeStorage` or a `0600` fallback) and supervises `poph --config <poph.toml> serve
  --stop-on-stdin-eof` with health checks, crash-restart backoff, redacted rotating logs and
  graceful stop on quit. A **Server → Local server…** page starts, stops and restarts the server,
  edits the provider, opens the data and logs folders, toggles Start at login and Keep running
  (tray, `--background`) and reveals the access token; the Console signs in automatically for the
  managed local origin through `consoleHost` v2 `localSession` (origin-bound and rate-limited).
  Settings migrate from schema 1 to schema 2; fixed profiles are unchanged. Docs:
  [`docs/getting-started/desktop.md`](docs/getting-started/desktop.md) and
  [`docs/guides/desktop-app.md`](docs/guides/desktop-app.md).
- **Desktop release and server portability workflows.** `desktop/scripts/build.sh --server-bin`
  verifies and bundles `poph` and `poph-extractor` under `resources/server/` for Linux x64, macOS
  arm64 (ad-hoc signed) and Windows x64 and narrows the local-server targets;
  `.github/workflows/desktop-release.yml` builds the Console, server smoke and desktop assets on
  native runners (`POP-Harness-Desktop-<version>-…` plus `SHA256SUMS`), and
  `.github/workflows/server-portability.yml` builds and smokes `poph`/`poph-extractor` weekly and
  on dispatch on `ubuntu-22.04`, `macos-15` and `windows-2022` (neither is in `CI result`).
  `poph-extractor` applies its memory cap on Linux, best-effort on macOS and none on Windows (time
  and output limits unchanged), and looks up its binary with the platform `.exe` suffix.
- **`poph serve --stop-on-stdin-eof` and a cross-platform server smoke.** `serve` gains the
  `--stop-on-stdin-eof` flag: with it, the server stops gracefully (the same path as Ctrl-C) when stdin
  reaches end-of-file or errors, which lets a supervisor that owns the child's stdin end the server by
  closing it; on Unix, SIGTERM also stops the server gracefully. Without the flag the behaviour is
  unchanged. `node scripts/server-smoke.mjs --poph <bin> [--extractor-check] [--model-dir <dir>|--skip-model]
  --out <dir>` is a dependency-free Node 22 smoke that boots a disposable server (token mode, disk media,
  fake LLM) on a free loopback port, runs `doctor`, `migrate`, `token global`, `org create --offline` and
  `department create --offline`, asserts `/healthz`, `/admin/v1/ui-config` and the embedded Console bundle
  at `/`, optionally checks the `poph-extractor` sibling against in-script tiny PDF and DOCX files, then
  closes stdin and asserts a graceful exit 0 with the port released, writing `results.json`.
