# POP Harness: data (`harness.db` and `rag.db`)

Delivery of **HR-04b** and **HR-07**. It describes the schema, the migrations, the concurrency and what already
has a repository. The content contract is PRD §7.2; what changed name or shape is marked as a **decision** below.

## 1. The two databases

| File | What it keeps | Situation |
|---|---|---|
| `data/harness.db` | everything durable: orgs, agents, instructions, base, products, integrations, conversations, messages, input/output, turns, audit, cases, flows and executions | **complete schema** (version 26: migrations 0001 to 0026) |
| `data/rag.db` | excerpts, int8 vectors and text index (FTS5) | file created, **without tables** (HR-16 creates the migrations) |

The paths come from the configuration (`data.directory`, `data.harness_db`, `data.rag_db`) — see
`docs/reference/configuration.md`. `Store::open` creates the folder and migrates both; `poph migrate` does the same from
the terminal, with the server stopped.

> **Schema break.** The database objects are now named in English. There is no compatibility view, alias table or
> legacy column: a database created before this change is not migrated. Reset the database and let `poph migrate`
> create the English schema; the break is intentional.

### Pragmas (every connection)

| Pragma | Value | Why |
|---|---|---|
| `journal_mode` | `WAL` | reading does not block writing; checked on opening — if it does not stay `wal`, the opening fails |
| `synchronous` | `NORMAL` | PRD §7.1; with `FULL` the write throughput drops |
| `foreign_keys` | `ON` | otherwise SQLite silently ignores the foreign keys |
| `busy_timeout` | 2,000 ms | short on purpose: with a single writer, a long wait is a defect, not load |

### Conventions

- **`org_id` in every business table.** Exceptions: `orgs` (it is the org itself) and `schema_migrations`
  (infrastructure). The test `every_business_table_has_org_id` asks `sqlite_master` and fails a new table without
  `org_id`.
- **`version` in the editable entities**, required in the `If-Match` of the write. `conversations.version`
  exists, but moving the conversation (new message) does **not** increment it: turn bookkeeping cannot invalidate
  the `If-Match` of whoever has the screen open. What does increment: changing situation/reopening.
- **Time in `INTEGER`** (milliseconds since the Unix epoch). Sortable, with no date dependency and comparable with
  the injectable clock of the `Store`.
- **Money in `INTEGER` cents** (`price_cents`, `unit_price_cents`). Avoids floating-point rounding error in the
  cart sum.
- **`STRICT` in every table**: a wrong type fails on the write instead of becoming garbage.
- **Ids are UUID v7 in `TEXT`**: sortable by time, which also gives the pagination (`id > cursor`).
- JSON kept as `TEXT` (`*_json`): the schema does not change when the JSON contract evolves.
- **Composite references with `org_id`** in the required columns (`FOREIGN KEY (org_id, x_id) REFERENCES x
  (org_id, id)`): the database refuses a link between different orgs, not only the application. Each parent table
  has a unique index on `(org_id, id)` for that. Exception: attachment → message uses a simple key on purpose —
  the extra unique index on `messages` cost twice the write throughput (measured), and the org of the attachment
  is checked in the repository.
- **Optional references** (department in the agent, target department of the conversation, product in the cart,
  agent of the turn) use a simple key with `ON DELETE SET NULL`: the composite one would force nulling the
  `org_id` on deletion. In those, the repository checks the org before writing.

## 2. Concurrency: one writer, several readers

- **Dedicated writer**: one thread receives commands through a channel, joins up to **512** commands in a
  `BEGIN IMMEDIATE` transaction, runs each command in a `SAVEPOINT` (an error does not bring the batch down) and
  only answers **after the commit**. No caller receives "ok" for a write that did not reach the disk.
- **Readers**: a pool of up to 8 read-only connections; if they are all busy, it opens an extra one and discards
  it when it is returned.
- `Store` is `Send + Sync`: the application threads share the same writer.
- **The execution counter counts inside the command, before the batch `COMMIT`.** If the commit fails
  afterwards, the counter has already added an operation that the database undid: it is an operation metric, not
  service data. The error stays in the log of whoever called and the counting goes on; without a published
  catalogue (`poph migrate` and the CLI), no count is made.
- **A database constraint error becomes validation with the right field.** `StoreError::from_write` (and
  `from_write_with`, which receives the caller's column→field map) translates the violation into
  `DomainError::Validation`: `UNIQUE` and `PRIMARY KEY` point at the field the caller reported (the repeated value
  is theirs); `CHECK` and `NOT NULL` point at the column named in the SQLite message when it is in the map,
  otherwise at the caller's field; `FOREIGN KEY` points at the caller's field, with the text that the record does
  not exist in this org. Any other extended code remains a raw database error (`StoreError::Sqlite`).
- **Measured** (`cargo test --release -p poph-store --test throughput -- --ignored --nocapture`, this x86_64
  station with 12 cores):

| Scenario | Result (two runs) | Target (D-07 / HR-01) |
|---|---|---|
| one thread, one transaction per write | 21,600 – 26,100 msg/s | — (floor) |
| 32 concurrent, batch of 512 | **70,000 – 82,200 msg/s** | ≥ 50,000 msg/s ✅ |
| 256 concurrent, batch of 512 | **75,400 – 89,300 msg/s** | ≥ 50,000 msg/s ✅ |
| constant arrival of 2,000 msg/s for 3 s | p50 **48–57 µs**, p95 **70–108 µs** | p95 ≤ 5 ms ✅ |
| 10 thousand concurrent writes (CI test) | no `SQLITE_BUSY`, no loss | mandatory ✅ |

The range comes from the station load (other work compiling in parallel); the slowest run is the conservative
reference.

The batch size was chosen by measurement: 256 → 55 thousand msg/s; 512 → 60 thousand; 1024 → 60 thousand (it does
not gain above 512). Numbers with the final schema (composite keys included).

Two throughput decisions, measured in this delivery:
- **The message `write` does not update the conversation.** Updating `last_message_at` on every message brought it
  from 75 thousand down to 54 thousand msg/s. The marker is moved by the turn, once per batch (`Conversations::touch`),
  and the conversation list stays accurate to one turn.
- **The attachment uses a simple foreign key to the message** (and not a composite one with `org_id`): the extra
  unique index on `messages` brought it from 75 thousand down to 30 thousand msg/s.

## 3. Migrations

Its own runner (decision: ~60 lines, without `rusqlite_migration`), because PRD §7.2 already requires the
`schema_migrations` table with version, name and date for `poph doctor` to read.

- Each migration is an SQL file embedded in the binary by `include_str!` and registered in
  `crates/poph-store/src/migrations.rs`.
- `poph migrate` (and the opening of the `Store`) applies only what is missing; running it again does nothing.
- Each migration runs in a `SAVEPOINT`: it works on its own or inside the writer's transaction, and a migration
  that fails does not take the others with it.
- **To create a new migration:** add the file in `migrations/harness/NNNN_name.sql` and register it in
  `HARNESS_MIGRATIONS` with the next number. Never edit an already published migration.
- `rag.db` has an empty list today; its version is `0` and the doctor shows `schema version 0`.
- The numbering skips `0014`: the file does not exist in the repository and `migrations.rs` does not register it.
  The migrations of the Flows and Cases module are `0012` and `0013`; `0024_english_stored_values` translates the
  stored values; `0026_english_columns` renames, in a database created by an older version, the last Portuguese
  columns to their English names, keeping the rows. `0027_inbox` adds the human-messaging tables and columns, and
  the files already create the English names; `0033_actor_profiles` adds the actor profiles (§4);
  `0034_actor_offboarding` adds the offboarding state and receipts (§4); `0035_pop_flow_publications`, `0036_pop_flow_run_index`,
  `0037_message_reactions`, `0038_contact_avatars` and `0039_attachment_storage` follow in order; `0040_agent_avatars` adds the
  agent avatar columns, `0041_integration_owner` adds the integration owner column and its partial index, and
  `0042_mcp_access` adds the token access level and audience columns and the `org_mcp_settings` table,
  `0043_media_processing` adds the attachment media, extraction, transcription, download and work-lease columns
  and their indexes; `0044_attachment_declared_size` adds the declared size to the attachment;
  `0045_contacts` adds the contact tables; `0046_message_replies` adds the quoted replies;
  `0047_document_templates` adds the variable-document tables and rebuilds `flow_effects` for
  `send_document` (§14); `0048_active_contact` adds the personal-conversation and
  reply-routing columns to `conversations` (§4); the next free number is `0049`.

`poph doctor` reads the version **without opening the database for writing**: `file_version` opens in read-only
mode and queries `schema_migrations` (before, it read the `user_version` header, which does not follow the
migrations).

## 4. Tables of `harness.db`

Below, each table with what the column keeps when the name is not obvious. Columns `id`, `org_id`, `version`,
`created_at` and `updated_at` are in every editable entity and are not repeated in the description.

### Organisations and access

| Table | Own columns |
|---|---|
| `orgs` | `name`, `slug` (unique), `status` (`active`/`inactive`/`archived`), `config_json` (retention, limits and model defaults of the org) |
| `admin_tokens` | `org_id` **null = global token** (the global ones come from the configuration, hash only), `label`, `token_hash` (unique), `revoked_at`, `access_level` (`read`/`write`/`admin`, null = admin), `audience` (`api`/`mcp`, default `api`) |
| `org_mcp_settings` | `org_id` (primary key), `enabled` (`0`/`1`), `toolsets_json`, `external_actions` (`confirm_when_supported`/`always_confirm`/`off`), `version`, `updated_at`; no row means MCP is disabled for the org with the default toolsets |

### Products

| Table | Own columns |
|---|---|
| `product_categories` | `name` (unique per org, case-insensitive), `description`, `status` |
| `products` | `category_id`, `name`, `slug` (unique per org), `aliases_json`, `description`, `price_text` (as the customer sees it), `price_cents`, `unit`, `includes`, `excludes`, `conditions`, `tags_json`, `status` |

### Departments, agents and instructions

| Table | Own columns |
|---|---|
| `departments` | `name` (unique per org), `description`, `status` |
| `agents` | see §5 |
| `agent_product_categories` | `agent_id` + `category_id` (composite primary key), `org_id` |
| `agent_instructions` | `agent_id` (primary key), `structured_json` (`StructuredInstructions` of HR-03 §9.1), `markdown` (composed text, prefix of the prompt), `derived_from_json` (`1` = markdown still derived from the JSON; `0` = edited by hand) |

### Knowledge base

| Table | Own columns |
|---|---|
| `knowledge_groups` | `name` (unique per org), `description`, `status` |
| `knowledge_items` | `group_id`, `title`, `content` (**1 to 1000 characters**, limit of POP Atende), `tags_json`, `source_type` (`manual`), `position`, `status` |
| `agent_knowledge_groups` | `agent_id` + `group_id`, `version` (parity with the POP Atende link) |

### Files and integrations

| Table | Own columns |
|---|---|
| `file_library` | `agent_id`, `name`, `description`, `mime`, `size_bytes`, `sha256`, `blob_path` (relative to `data/blobs`; the content does not stay in SQLite) |
| `integrations` | `agent_id`, `kind`, `config_json`, `secrets_enc` (BLOB encrypted in HR-26), `status`, `connection_state`, `owner_actor_id` (nullable member owner, migration `0041`, see below) |

### Conversations, messages and attachments

| Table | Own columns |
|---|---|
| `conversations` | `agent_id`, `integration_id` (null in the console/CLI), `channel`, `external_peer`, `status` (`open`/`transferred`/`closed`), `target_department_id`, `summary` (rolling summary, HR-14), `last_message_at`, `client_name` (customer name on WhatsApp, null until it arrives; migration `0008`, see below), `assignee_id` and `assigned_at` (human owner, migration `0027`), `personal_owner_id` (null = company conversation; migration `0048`), `last_outbound_at` (newest accepted or uncertain outbound send; migration `0048`), `assistant_after_first_message` (`0`/`1`, only on company conversations; migration `0048`) |
| `messages` | `conversation_id`, `direction` (`in`/`out`), `role` (`user`/`assistant`/`tool`/`system`), `origin` (`agent`/`human`/`device`), `author_name`, `author_id` (the human actor, migration `0027`), `text`, `attachments_json`, `external_id`, `turn_id`, `created_at`. Writing a message does **not** touch `conversations.last_message_at` (see §2) |

`messages.origin` says who produced the message: `agent` (the turn, and everything that existed before the
column), `human` (attendant answer, used by the Matrix module) and `device` (typed on the customer's phone,
phase 2 of the module). The default is `agent`, and the turn write does not change. `author_name` keeps the
attendant's name and stays null in the other origins. Incoming messages (`direction = 'in'`) keep the default
`agent`; that value has no meaning for them. Columns added by migration `0003`, additive: no existing row is
changed.

**Migration `0048_active_contact`.** Adds the three `conversations` columns above and two non-unique indexes,
`ix_conversations_integration_peer_status (org_id, integration_id, external_peer, status)` and
`ix_conversations_personal_owner (org_id, personal_owner_id)`. The indexes are deliberately not unique (older
data may hold duplicates, and the migration must not fail on them): the single-writer transaction guarantees at
most one active company conversation per line and number and one personal conversation per line, number and
owner. Backfill: `personal_owner_id` is copied from `integrations.owner_actor_id` on member-owned lines, so
a conversation of such a line is born personal to its owner; `last_outbound_at` is the newest `sent`/`sending`
`text`/`file` outbox stamp (`COALESCE(sent_at, created_at)`) or device message, per conversation. Column
ownership of a conversation is the conversation's own `personal_owner_id`, never the line's current owner:
changing a line owner or offboarding a person never re-points personal conversations. The backup carries the
three columns; a pre-`0048` backup without them still imports, with `personal_owner_id` derived from the
integration owner at import and the other two at their defaults (`NULL`, `0`).

**Phone messages (`receive_from_device`).** A `fromMe` message accepted as a device message writes one row in
`messages` (`direction out`, `role assistant`, `origin device`, `author_name NULL`, no `turn_id`), the channel
reference and `last_message_at`/`updated_at` in the same transaction. A non-stale message pauses the conversation
(`open` → `transferred`, `device_takeover` audit with `{"transferred": bool, "message_id": …}`, a reopened closed
conversation writes `reopen` with trigger `device` plus `device_takeover`, and an AI line unassigned without a
department receives the agent's active handoff or default department). A stale message (P = WhatsApp `occurred_at`
older than an admin `handback`/`close`/`reopen` audit by more than 999 ms, or a customer message sent after P
already answered by an agent turn) changes nothing besides recording the row and writes `device_message` with
`{"message_id": …, "stale": true}`. Before any write the same transaction checks confirmed outbox ids, stored
external ids and unresolved sends (pending/sending, sent without id, sent/failed with more than one attempt in the
window from 60 s before `created_at` to 1 h after `COALESCE(sent_at, created_at)`, `notify_whatsapp` flow effects of
the same integration, and unresolved `@lid` sends across the integration); an echo records nothing.

**Migration `0004` (MX-04): `audit_log` accepts `matrix_user`.** The `human_takeover` audit of the attendant's
answer through Element writes `actor_kind = 'matrix_user'` (the attendant's Matrix id goes in `actor_id`). The
`actor_kind` CHECK of `0001` did not accept that value, so the table is rebuilt with the extended CHECK, in the
SQLite 12-step pattern: every existing row is copied unchanged and the two indexes (`ix_audit_log_time`,
`ix_audit_log_org`) are recreated. A value outside the list remains refused.

**Human answer (MX-04).** `Messages::register_response_human` writes, in a single write and in one writer
savepoint: the message (`direction out`, `role assistant`, `origin human`, `author_name`,
`external_id = id of the Matrix event`, new `turn_id`), the `outbox` item (`text`, seq 0, payload
`{"text": ...}` already formatted, same `turn_id`), the transition from `open` to `transferred` (the version
rises once; an already transferred conversation does not rise) and the `human_takeover` audit. It returns
`Stored`, `Duplicate` (same event id in the conversation: nothing is written again), `ConversationClosed` or
`ConversationMissing` (including when the conversation belongs to another org). If the audit fails, the message,
the output item and the transition are not written either.
| `attachments` | `message_id`, `name`, `mime`, `size_bytes`, `sha256`, `blob_path`, `extracted_text`, `extraction_status` (`pending`/`ok`/`failed`/`skipped`), `stored_at`; migration `0043`: `media_state` (`pending`/`ready`/`failed`, old rows enter as `ready`), `media_reason` (`expired`/`too_large`/`download_failed`/`storage_low`), `kind` (`image`/`audio`/`video`/`sticker`/`document`), `voice`, `forwarded`, `dangerous`, `duration_ms`, `extraction_reason` (`password`/`damaged`/`timeout`/`too_large`/`no_text`/`unsupported`/`dangerous`), `extraction_truncated`, `transcription_status` (`none`/`pending`/`ok`/`failed`/`too_long`/`unsupported`/`disabled`/`empty`), `transcription_text`, `transcription_language`, `transcription_model`, `transcription_cost_micros`, `download_origin`, `download_attempts`, `download_next_attempt_at`, `lease_kind` (`download`/`reading`/`transcription`), `lease_owner`, `lease_until`. A `pending` attachment has empty `sha256` and `blob_path` and size `0`; the upload reconciler, the orphan sweep, retention and backup ignore its empty hash |

**Human answer with a file (MX-44).** `Messages::register_response_human_with_file` is the same operation as
MX-04 (same idempotency by the event id, same transition to `transferred`, same `human_takeover` audit), with
three differences:

- `messages.text` stays **empty** — the attendant typed nothing — and `messages.attachments_json` points at the
  attachment written in the same write;
- a row enters `attachments` with the **real** MIME type (checked by the content in `poph-files`, never by the
  event's `mimetype`) and `extraction_status = 'skipped'`: the attendant's file does not go through the
  extractor, because no agent turn reads what the attendant sends;
- the `outbox` item is `file`, seq 0, with the HR-24 payload plus the channel caption:
  `{"blob_ref": "<org>/<sha256>", "file_id": "<id do anexo>", "name": …, "mime": …,
  "size_bytes": …, "sha256": …, "caption": …}`. The `blob_ref` is relative to the blobs folder
  (`config.blobs()`), the same place from which the queue consumer reads the file.

The blob is already on the disk when the operation runs: whoever downloads the file from the room (with a 16 MB
cap and without following a redirect), checks the type and writes it as a blob of the org is the Matrix module,
before calling the repository. Re-delivery of the same event returns `Duplicate` and creates neither a second
attachment nor a second queue item.

`messages` has a partial unique index on `(conversation_id, external_id)`: writing the same external message
again returns the original instead of duplicating it (webhook re-delivery).

**Migration `0008` (MX-32): `conversations.client_name`.** Text column, nullable and with no default value,
additive: existing conversations keep `NULL`. It keeps the name the customer has on WhatsApp (the `pushName` of
the webhook).

- **Who writes it:** `receive_from_channel`, the path the Evolution webhook uses, in the same transaction as the
  message. The write runs in its own savepoint (`customer_name`): if it fails, it becomes a log with a short code
  and the message enters anyway. The name never goes to the log.
- **Normalisation rule** (`normalise_name_client`, in `crates/poph-store/src/repos/conversations.rs`): leading and
  trailing spaces go, repeated spaces become one, control, zero-width and text-direction characters disappear
  (U+200B–U+200F, U+202A–U+202E, U+2066–U+2069), and the result has at most 100 characters. A name that ends up
  empty is not written.
- **Update:** the `UPDATE` only acts when the value changes. It raises `updated_at` (that is what the Matrix
  mirror reads to see the change), and does **not** raise `version` (it generates no `If-Match` conflict in the
  Console) nor `last_message_at`. Always filtered by org.
- **Re-delivery:** a repeated delivery (same external id) returns the message already written and does not write
  the name again. The customer's next `pushName`, in a new message, is what updates it.
- **Public operation:** `Conversations::define_name_client` makes the same write, with its own transaction, for use
  outside the webhook.

### Inbox: human messaging, assignment and events (migration `0027`)

`0027_inbox` is additive and owns everything the Inbox needs:

| Change | What it holds |
|---|---|
| `conversations.assignee_id`, `conversations.assigned_at` | the human owner of the conversation, or `NULL`; the assignment is scoped by org like the row itself |
| `messages.author_id` | the `user:<sub>` of the human message; null for an agent or customer message |
| `conversation_reads (conversation_id, actor_id, last_read_message_id, updated_at)` | one personal read marker per conversation and actor; primary key `(conversation_id, actor_id)`; the conversation foreign key cascades; the marker moves only forward and a legacy null id is read up to `updated_at` |
| `conversation_participants (conversation_id, actor_id, role, added_at)` | participants of an internal conversation; role `creator` or `member`; primary key `(conversation_id, actor_id)` |
| `department_memberships (org_id, department_id, actor_id)` | which actors see which department; primary key `(org_id, department_id, actor_id)`; department foreign key cascades |
| `org_events (seq, org_id, conversation_id, kind, payload, created_at)` | append-only organization feed; `seq` is `AUTOINCREMENT`, the conversation may be null and `ON DELETE SET NULL`, and `ix_org_events_org_seq` serves the cursor; after a conversation is deleted, its orphaned events are hidden from replay and paging (only the organization-level `contacts.changed`, `integration.updated` and `agent.avatar` events without a conversation are visible to the whole org) |
| `push_subscriptions (id, org_id, actor_id, endpoint, p256dh, auth, created_at, person_eligible)` | Web Push subscription of an actor; `ux_push_subscriptions_endpoint` on `(org_id, endpoint)` makes the same browser endpoint an upsert; `person_eligible` is 1 only when the registering identity is a person (an external identity without platform scope), so platform and token subscriptions never receive personal conversation notifications |
| `audit_log` rebuilt | `actor_kind` now also accepts `human`; the rows, the indexes and the rest of the table are copied unchanged |

The events are written in the same transaction as the change that publishes them, by
`crates/poph-store/src/repos/org_events.rs`: `message.created` (a stored message),
`conversation.updated` (status, assignee, department or participants; every close through the shared close
path publishes it, manual and agent closes included) and `assignment.changed` (takeover,
handback or assign); `read.updated` is written together with the read marker. The payloads are in
[`inbox.md`](../concepts/inbox.md) §7. The feed is per org and append-only; the cursor is the `seq`.

The human message is one write (`Messages::register_response_human_message`): the message with `origin = 'human'`,
`author_id` and `author_name`, the outbox item with the prefixed text, the transition to `transferred` with the
actor as assignee (the sender becomes the assignee; with no known sender the existing assignee is kept) and the
`human_takeover` audit. The idempotency key is
`(conversation_id, client_message_id)`; the transition rises the version once, and a repeated key with another
content writes nothing. The read marker is an upsert by `(conversation_id, actor_id)`; the unread count is computed
in the query, not stored. An empty read resolves to the newest message id of the conversation, the marker never
moves backwards and `read.updated` is written only when it moves. A legacy row with a null id counts as read up to
`updated_at`, so messages received after that time are unread again without a migration.

An internal conversation is a row in `conversations` with `channel = 'internal'`, stored `closed`, with the reserved
archived agent `slug = 'internal-chat'` as `agent_id` (the schema requires one). It has no integration, no Case and
no outbox item; its messages are ordinary rows with the participant as `author_id`.

A channel connected without an assistant uses the same device: its row in `integrations` and the conversations it receives
point to a second reserved archived agent of the org, `slug = 'no-assistant'`, with `provider = 'internal'` and
`model = 'internal'`, because `integrations.agent_id` and `conversations.agent_id` are required. The anchor is not created
with the org: the store creates it on demand, in the same transaction as the first integration that needs it
(`ensure_no_assistant_anchor`), and reuses it afterwards, so an org has at most one. If a regular agent already holds the
slug, that write fails with `409 reserved_slug_taken` and records nothing. `RESERVED_AGENT_SLUGS` holds both anchors
(`internal-chat` and `no-assistant`): every agent listing, search, summary and count excludes the whole list, and the
per-agent routes answer `404` for the id of either. The anchor is a storage detail that the API does not expose: an
integration or a conversation that points to it is answered with `agent_id: null`. The department that receives the
conversations of the channel is kept in the integration's `config_json.department_id`; `channel_integration` reads it back
as `department_id`, and an absent or invalid value reads as none.

The integration repository reads and writes by `(org, integration)`: `list_org_integrations`, `get_org_integration`,
`create_org_integration`, `update_org_integration`, `change_integration_agent` and `delete_org_integration` all filter
`org_id`, so an integration is never reached from another org. `create_org_integration` takes an `IntegrationOwner`:
`Agent(id)` requires an unreserved agent of the same org (`404` otherwise) and stores no owner, `Member(actor)`
resolves the anchor described above and stores `owner_actor_id` in the same write transaction, and `None` resolves the
anchor without an owner. `list_org_integrations(org, page, owner)` filters by `owner_actor_id` when `owner` is given,
keeping the org scope, the id ordering and the cursor pagination. `change_integration_agent` validates the target
assistant or the anchor and department, merges only
the authorized configuration overlay into the current configuration read inside the write transaction (preserving
server keys such as `phone`, rejecting a client `phone` or an unauthorized `whatsapp` key and refusing a malformed
configuration row), updates the integration row, re-points the non-closed conversations and their open Cases only
when the target assistant changes and writes the audit row in the same transaction, with one `conversation.updated`
per altered conversation. A write that assigns an ordinary assistant clears `owner_actor_id`, and a member-owned
channel refuses a department. `validate_integration_agent_change` performs the same target and version checks without
writing, so the API can reject an invalid target before any Evolution provisioning. The inbox writers resolve the
current channel routing inside their write transactions through `channel_integration_in`.
`AdminIntegration.has_assistant` and `ChannelIntegration.has_assistant` tell whether the agent of the integration is a
regular one. The routes by agent keep their contract.

### Integration owner (migration `0041`)

`0041_integration_owner` is additive: `ALTER TABLE integrations ADD COLUMN owner_actor_id TEXT` plus the partial index
`ix_integrations_owner` on `(org_id, owner_actor_id) WHERE owner_actor_id IS NOT NULL`. Existing rows keep `NULL`, the
schema reaches version 41 and no table is rebuilt.

- **What the column holds.** `owner_actor_id` names the internal user (`user:<id>`) that owns a member-owned channel. A
  member-owned channel is an assistant-less channel (its `agent_id` is the org `no-assistant` anchor) plus
  `owner_actor_id`; it never has an ordinary assistant and never carries a department.
- **Invariant.** `owner_actor_id IS NOT NULL` implies `agent_id` is the `no-assistant` anchor of the org. The store
  enforces it in every write: `create_org_integration` with `IntegrationOwner::Member(actor)` resolves the anchor and
  stores the owner in the same transaction, and the writes that assign an ordinary assistant clear the owner.
  `update_org_integration` refuses a configuration that carries `department_id` while the owner is set, and
  `change_integration_agent` refuses any `department_id` key in the raw configuration overlay or the resulting
  configuration of a member-owned channel. The migration leaves existing rows `NULL`.
  Backup import validates the final integrations of the org in its write transaction: every row with
  `owner_actor_id` set must use the org's actual `no-assistant` anchor, have a valid actor that is not offboarded in
  the target org, and carry no `department_id` key in `config_json`; otherwise the import is refused and rolled
  back, including an older snapshot that would overwrite a member-owned integration with an ordinary agent.
- **Validation of a member owner.** The actor is trimmed and must have 1 to `LIMIT_ACTOR_ID` (200) characters:
  otherwise `DomainError::Validation` with `field = "owner_actor_id"` and
  `reason = "provide 1 to 200 characters"` (the API answers `422`). An offboarded actor is refused by `require_active`
  with `DomainError::Conflict` (`entity = "actor"`, `id = actor`, reason
  `"the actor was offboarded and waits for a new authenticated session"`; the API answers `409`). Any
  `config_json.department_id` key on a member-owned creation or update is refused, including a `null` value, with
  `DomainError::Validation` with `field = "department_id"` and
  `reason = "a channel owned by a member does not accept a department"` (the API answers `422`). A refused creation
  writes neither the integration nor the anchor. Backup import applies the same stored-row checks in the target org:
  an empty actor, surrounding spaces or more than 200 characters answers `Validation` on `owner_actor_id`, an
  offboarded actor answers `Conflict` on `actor`, an `agent_id` that is not the `no-assistant` anchor answers
  `Validation` on `agent_id` (`reason = "a channel owned by a member must use the no-assistant anchor"`), a
  `department_id` key answers `Validation` on `department_id`, and a malformed configuration answers `Validation` on
  `config_json`.
- **Derived owner kind.** `AdminIntegration` and `ChannelIntegration` carry `owner_actor_id` and `owner_kind()`:
  `agent` when the integration has an ordinary assistant, `member` when it has the anchor and an owner, and `none`
  when it has the anchor and no owner.
- **Release on offboarding.** `actor_offboarding::apply` releases, in the same transaction as the rest of the
  offboarding, every integration of the org with `owner_actor_id = actor`: it sets `owner_actor_id = NULL`, raises
  `version` by one and updates `updated_at`; writes one `audit_log` row with `action = "integration.owner_released"`,
  `entity = "integration"`, `actor_kind = "system"` and the previous owner and `event_id` in `detail_json`; and writes
  one `org_events` row of kind `integration.updated` with `conversation_id = NULL` and a payload carrying the
  integration id, `previous_owner_actor_id`, `owner_actor_id: null`, `owner_kind: "none"` and `event_id`. The channel
  keeps its `status` and `connection_state`: the number stays connected and no Evolution call is made. Other owners and
  other orgs are untouched. Replaying the same `event_id` answers the stored receipt without writing, and a later
  event finds no channel owned by the actor, so it writes no audit row and no event.

### MCP access (migration `0042`)

`0042_mcp_access` is additive: `ALTER TABLE admin_tokens ADD COLUMN access_level TEXT CHECK (access_level IS NULL OR
access_level IN ('read','write','admin'))`, `ALTER TABLE admin_tokens ADD COLUMN audience TEXT NOT NULL DEFAULT 'api'
CHECK (audience IN ('api','mcp'))`, and the `org_mcp_settings` table (`org_id` primary key referencing `orgs(id)` with
`ON DELETE CASCADE`, `enabled`, `toolsets_json`, `external_actions`, `version`, `updated_at`; `STRICT`). Existing token
rows get `access_level NULL` (admin behaviour) and `audience 'api'`; no table is rebuilt and the schema reaches version 42.
The store repository `mcp_settings` reads `get(org) -> Option<OrgMcpSettings>` and writes `upsert(org, new,
expected_version) -> OrgMcpSettings`, with optimistic concurrency on `version` (`VersionConflict` on a stale or missing
expected version, `NotFound` when the org does not exist). The row is not part of the organization backup in this stage.

### Contacts (migration `0045`)

`0045_contacts` is additive (four `STRICT` tables, every key and lookup scoped by `org_id`) and stores the channel
and org contact lists of [Contacts](../concepts/contacts.md):

| Table | Holds |
|---|---|
| `channel_contacts` | One row per (org, channel, `external_key`). `phone`/`alias` (alternative id, for later merge), the names by origin with their observation times (`address_book_name` + `address_book_name_at`, `business_name`, `profile_name`), the resolved `display_name`, `letter` and `sort_key` for ordering, the line number the contact was seen on (`line_phone`), versioned `details_json` (default `'{}'`), and first/last seen and contact times. Unique index `ux_channel_contacts_key (org_id, integration_id, external_key)`. Cascade-deleted with the channel. |
| `channel_contact_sync` | One row per (org, channel): the transient sync state (`never`/`syncing`/`ok`/`error`, last timestamps, `total`, `hidden`, `error_code`, lease/reservation, pending request and last event time) plus the two durable marks `paused` and `ignore_before` (line-change cutoff). Only the durable marks travel in a backup. |
| `org_contacts` | One row per (org, identity): `identity` is `phone:<digits>` or `channel:<integration>:<key>` when no phone is known, `phone`, the resolved `name`, `letter`/`sort_key`, and first/last contact times. Unique on `(org_id, identity)`. |
| `org_contact_origins` | The links from an org contact to each seen channel: `integration_id` (set to `NULL` with the label kept when the channel is deleted, so the contact gains a "removed channel" origin), the channel contact key, the label snapshot, and first/last seen times. |

Contacts are not removed by history retention. Deleting a channel cascade-deletes its `channel_contacts` and leaves
`org_contacts` in place. Backup treatment: `org_contacts`, `org_contact_origins` and `channel_contacts` travel only
with conversations; `channel_contact_sync` travels with only `paused` and `ignore_before`; a Console/API export
additionally omits personal-line contacts and records `personal_contacts_omitted` (see
[`backup-format.md`](backup-format.md)).

### Contact avatars (migration `0038`)

`0038_contact_avatars` is additive and stores the authorized contact and account picture cache:

| Column | What it holds |
|---|---|
| `org_id`, `integration_id`, `kind`, `identity_key` | primary key; `kind` is `contact` (key = conversation `external_peer`: digits for a phone, full `@lid` or `@g.us`) or `account` (key = the integration's own number, digits). Composite org/integration scope isolates the cache; `org_id` and `integration_id` cascade on deletion |
| `state` | `ready`, `absent` or `failed` |
| `sha256`, `mime`, `size_bytes`, `width`, `height`, `version`, `source` | the stored image metadata; `sha256` is the content hash, `version` is its first 16 hex characters, `source` is `stored` (from Evolution's stored URL) or `live` (from `fetchProfilePictureUrl`); `NULL` for `absent`/first `failed`; `version` is the value exposed by the API and events |
| `fetched_at`, `valid_until`, `refresh_after` | hard validity until `fetched_at + max_age_days`, soft refresh due at `fetched_at + refresh_after_days`; `fetched_at` more than 5 minutes in the future counts as expired |
| `next_attempt_at`, `failures`, `last_error` | failure backoff (15 min → 1 h → 6 h → 24 h) and the short error code; a still-valid `failed` row keeps its image and is still served |
| `lease_until` | 60-second claim lease used by the refresh worker to avoid duplicate refreshes across concurrent requests and restarts |
| `requested_at`, `created_at`, `updated_at` | last request/cache timestamps used by LRU eviction and the sweep |

The indexes are `ix_contact_avatars_requested (org_id, requested_at)` and `ix_contact_avatars_valid_until
(valid_until)`. The image bytes live outside SQLite in the avatar folder (`data.avatars`, default
`<data>/avatars/<org>/<sha256>`, files `0600`, folders `0700`), separate from the attachment blob store. The cache is
not listed in the backup tables and is not part of history retention; a sweep removes entries of vanished
integrations, keys without a conversation, rows seven days past `valid_until` and unreferenced files after one hour.
A stored picture change writes `conversation.avatar` in the same transaction as the visible version change (for
`contact` only); time-based expiry writes nothing. The refresh worker and purge CLI are described in
[`whatsapp-evolution.md`](../guides/whatsapp-evolution.md#contact-and-account-avatars) and
[`retention.md`](../concepts/retention.md#contact-avatars-and-the-cache).

### Department invites (migration `0032`)

`0032_department_invites` is additive and holds the pending invite that the console shows in the left menu
(SB-02). An invite is always pending: accepting creates the `department_memberships` row and deletes the invite;
declining or revoking only deletes it.

| Change | What it holds |
|---|---|
| `department_invites (id, org_id, department_id, actor_id, invited_by, created_at)` | one pending invite of an actor to a department; `invited_by` is the actor that created it; the department foreign key cascades |
| `ux_department_invites_actor` | unique on `(org_id, department_id, actor_id)`: one pending invite per actor and department |
| `ix_department_invites_actor` | `(org_id, actor_id)`: serves the list of the current actor |

### Actor profiles (migration `0033`)

`0033_actor_profiles` is additive and keeps the last known display name of each actor per organization. The
Harness has no directory of its own: the name comes from the `name` claim of the token
([`api.md`](api.md), Authentication) or from the one-time backfill of D-35.

| Column | What it holds |
|---|---|
| `org_id` | organization of the name; foreign key to `orgs`, cascade |
| `actor_id` | the actor id (`user:<sub>` for an external identity) |
| `display_name` | the last name read from the token, non-null |
| `updated_at` | when the name was last written |

The primary key is `(org_id, actor_id)`. The internal-chat and members handlers remember the caller's own name
from the token with a read-then-conditional-write: a second request with the same name writes nothing, and no
other route writes a profile. The table feeds `participants[].display_name`, the `actors[].display_name` of
`GET …/members` and the `author_name` of new internal messages; `last_message.author_name` is the stored author
name of the message itself, which those writes take from the claim. The fallback chain is `actor_profiles` → the
newest `messages.author_name` of the actor → the short id. Deleting the organization cascades its profiles.

### Actor offboarding (migration `0034`)

`0034_actor_offboarding` is additive and keeps the issuing cutoff of each actor per organization and the receipt
of each offboarding event. The internal route the account service calls writes both tables in the same transaction that
removes the actor's records; a replay of a committed `event_id` reads the receipt and writes nothing.

| Change | What it holds |
|---|---|
| `actor_offboarding_state (org_id, actor_id, cutoff_at, inactive_at, updated_at)` | per actor and organization: the newest cutoff (Unix seconds) and the inactive marker, cleared by the first valid session whose `iat` reaches the cutoff |
| `actor_offboarding_events (event_id, org_id, actor_id, cutoff_at, memberships_removed, invites_expired, push_removed, conversations_unassigned, created_at)` | one receipt per committed event; `event_id` is the primary key, so the same event is applied once |
| `ix_actor_offboarding_events_actor` | `(org_id, actor_id, cutoff_at)`: reads the receipts of an actor |

The route removes the `department_memberships`, the pending `department_invites` and the `push_subscriptions` of
the actor in the tenant, releases the integrations owned by the actor (`owner_actor_id = NULL`, `version` raised by
one, one `integration.owner_released` audit row and one `integration.updated` org event per channel, with the number
still connected), and clears `assignee_id`/`assigned_at` of the conversations in `open` or `transferred`
status. Status, department, summary and message history stay as they are. Each cleared assignment writes one
`audit_log` row with `actor_kind = 'system'` and the existing `assign` action, plus `conversation.updated` and
`assignment.changed` in `org_events`. While `inactive_at` is set, the repositories refuse a new invite, a
replacement of department members and an assignment to that actor; the first external token with `iat` at or
after `cutoff_at` clears the marker and keeps the cutoff for older tokens. A cutoff that does not advance the
stored one is refused, so a late event never removes an association created after a newer cutoff.

### Conversation listing by customer and by activity

**Migration `0015` (RP-02): `ix_conversations_org_peer_id (org_id, external_peer, id)`.** Additive, it only
creates the index; no table or datum changes.

| Query | Key and order | Filter | Index |
|---|---|---|---|
| `Conversations::list_filter` (list without `sort`) | `id` ascending, after the cursor | optional `status` and `external_peer` | with customer: `ix_conversations_org_peer_id`; without customer: whatever the planner chooses (`ux_conversations_org_id`) |
| `Conversations::list_recents` (`sort=recent`) | `COALESCE(last_message_at, created_at)` descending, tie-break `id` descending; no cursor | same | with customer: `ix_conversations_org_peer_id`, fixed with `INDEXED BY` |

Why this index and not the old one: `ix_conversations_peer (org_id, channel, external_peer)` starts with the
channel, which the filter does not bring, so the search by customer would fall into a scan. The new index starts
with `(org_id, external_peer)`. It ends in `id` on purpose: without that, the order by id makes the planner choose
`ux_conversations_org_id` and read the whole org, filtering the customer row by row.

Why `INDEXED BY` in the ordering by activity: with `status` together, the planner prefers `ix_conversations_status`
and scans the conversations of that situation in the whole org. The query with customer fixes the new index. If
the index does not exist, the query fails with a database error, instead of becoming slow without a warning.

The test `customer_query_plan_uses_new_index_and_does_not_scan_table`
(`crates/poph-store/tests/conversation_filters.rs`) checks the plan (`EXPLAIN QUERY PLAN`) of both orders.

**Customer identifier.** `Conversation::identifier_client()` is the `external_peer` without leading or trailing
spaces, or the conversation id when it is empty. It is the value the Matrix room uses as `client_identifier`. The
Matrix modules still compute the same rule at each point of use; the test
`customer_identifier_is_peer_without_space_or_id_when_empty` fixes what it returns. Limit: the filter compares the
exact text. An `external_peer` stored with leading or trailing spaces (the channel path does not write it that
way, only digits) would not match the identifier already trimmed.

### Cases and the service timeline

The Case is the record of the service, not of the flow: it is born together with the conversation and only closes
when the service closes. Migration `0012_cases_and_events`, additive (it does not change `conversations`,
`messages` nor `audit_log`).

| Table | Own columns |
|---|---|
| `cases` | `conversation_id` (**unique**), `agent_id`, `channel`, `external_peer`, `status` (`open`/`closed`), `opened_at`, `closed_at`, `closed_by` (`customer`/`agent`/`attendant`/`admin`/`flow`/`system`/`migration`), `closed_reason`, `version` |
| `case_events` | `case_id`, `execution_id` (null when the event is not from a flow), `seq`, `kind`, `actor_kind` (`agent`/`attendant`/`system`/`jev`/`admin`), `actor_ref`, `payload_json`, `idempotency_key` |

Rules that the database guarantees on its own (test `crates/poph-store/tests/cases_migration.rs`):

- **One Case per conversation**: unique index on `cases.conversation_id`. In SQLite several `NULL`s are distinct
  in a unique index, so the Case that survived the deleted conversation (`ON DELETE SET NULL`) does not collide
  with the others.
- **A closed Case carries the closing, an open Case does not**: two `CHECK`s tie `status` to `closed_at` and to
  `closed_by`, in both directions.
- **`seq` unique per Case** (`ux_case_events_seq`): it is the pagination cursor of the timeline.
- **Optional idempotency**: `ux_case_events_idem` is a partial unique index on `(case_id, idempotency_key)`,
  so an event without a key never collides.
- **An event does not cross orgs**: the reference is composite, `(org_id, case_id)` → `cases (org_id, id)`, with
  `ON DELETE CASCADE`.
- **The texts accepted in the columns `status`, `closed_by`, `kind` and `actor_kind`** are exactly the ones of
  the `poph-types` vocabulary (FX-03); the test writes one of each and confirms that an invented value is refused.

Two decisions that the reader of the schema needs to know:

- **The column names of these two tables are the ones of PRD §7.1** (`channel`, `external_peer`, `opened_at`,
  `closed_at`). It was a contract decision of the maintainer in FX-05: they are the names the API and the Console
  use.
- **`agent_id`, `channel` and `external_peer` are a snapshot, without a foreign key**: deleting the agent deletes its
  conversations (cascade) and the Case stays for the history. `execution_id` also stayed without an FK: in FX-05
  `flow_executions` did not exist yet, and SQLite does not add a foreign key to an existing table without
  rebuilding it. In FX-06 the maintainer decided **not** to rebuild `case_events` — whoever checks the org and
  the execution is the repository (FX-07).

**Backfill (PRD §6.1-5).** The migration creates one Case for each conversation that already existed: `open` and
`transferred` become a Case `open`; `closed` becomes a Case `closed` with `closed_by = 'migration'`, `closed_at`
equal to the `updated_at` of the conversation (in a closed conversation it is the instant of the closing) and
`opened_at` equal to the `created_at`. The id is a UUID v7 assembled in the SQL itself (conversation time in the
high 48 bits), so it remains sortable by time like the ids of the code. The command has a `NOT EXISTS` guard, so
repeating it creates no new Case. The backfill does **not** write an event in `case_events` nor a row in
`audit_log`: what records what happened is `closed_by = 'migration'`.

**The invariant applies to a new conversation since FX-07.** The Case is born **in the same write** that creates
the conversation, in two points — the only ones that create a conversation in the repository:

- `Conversations::create` (every caller goes through it: `queue_integration.rs`, `test_chat.rs`, `poph/src/chat.rs`,
  `poph-plugin-eco/src/demo.rs`);
- `receive_from_channel`, which inserts the conversation in its own SQL — it is the path WhatsApp
  actually uses, and that is why the Case is also created there. A Case created only in `Conversations::create` would
  leave the real service without a record.

Being born with the conversation includes the event `case_opened` (actor `system`), so the timeline of a new
service starts filled. The Case is **not** born on receiving each message: the next message in the same
conversation creates no new Case (test
`channel_reception_creates_one_case_per_conversation_and_not_per_message`).

**Closing the conversation closes the Case, in the same transaction** (PRD L5 and L6). The paths are
`Conversations::close_audited` (`POST …/close`, with `closed_by = 'admin'`) and
`Conversations::change_status(Closed)` (`closed_by = 'system'`, because that generic path receives no author). In
the same write, the `active` flow execution of the Case becomes `abandoned` with
`end_reason = 'atendimento_encerrado'`, and the timeline gains `execution_abandoned` (when there was an
execution) and `case_closed`, in that order. The writer savepoint is the guarantee: a failure injected in the
middle does not leave a closed conversation with an open Case (test
`failure_midway_through_closing_leaves_no_closed_conversation_with_open_case`).

`close_audited`, `close_by_agent` and the automatic inactivity close share one internal close path
(`close_conversation_conn` in `crates/poph-store/src/repos/conversations.rs`): the status and version update, the
Case close with the `closed_by` of the source (`admin`, `agent` or `system`), the `audit_log` row and the
`conversation.updated` event, all in the same transaction. The manual and agent closes keep their signatures,
their errors (already closed or `Ok(false)`) and their audit rows; the only new behaviour is the event, which
they did not publish before. `change_status(Closed)` keeps its current behaviour.

**Automatic close by customer inactivity** (`Store::auto_close()`, `candidates` and `close_inactive` in
`crates/poph-store/src/repos/auto_close.rs`; the schedule and the configuration live in the server and in
`poph-types`, not here). Given a cutoff, a channel list and a limit, a conversation is eligible when all of the
following hold: its status is `open` or `transferred`; its channel is in the list and not in the fixed excluded
set (`internal`, `assistant`, `test`, `site`), which the query forces out even when the caller passes those
channels; it has at least one customer message (`direction = 'in'` and `role = 'user'`) and the newest of those
is older than the cutoff; at least one outgoing message exists at or after that newest customer message (the
customer is not waiting for a first reply); no outgoing `human` or `device` message exists at or after the
cutoff and `assigned_at` is null or older than the cutoff (no recent human activity); and no `running` turn and
no `pending` or `sending` outbox item exists for the conversation. Candidates come oldest customer message
first. There is no migration: the selection runs on the existing indexes (`ix_conversations_status` and
`ix_messages_conversation`), proven by the `EXPLAIN QUERY PLAN` test in `crates/poph-store/tests/auto_close.rs`.

`close_inactive` re-evaluates the same predicate inside the single write transaction, so a customer message
stored after the selection still prevents the close; an already closed conversation returns `false` with no
duplicate audit or event. A successful close writes the Case with `closed_by = 'system'` and
`closed_reason = 'closed automatically after customer inactivity'` (`REASON_CLOSING_INACTIVITY`), an
`audit_log` row with `actor_kind = 'system'`, `actor_id = 'auto_close'`, `action = 'close'` and a detail with
`reason`, `inactivity_minutes` and `last_customer_message_at`, and exactly one `conversation.updated` with
`status = 'closed'`. It creates no outbox item and no message.

**A `closed` conversation reopens on a new message** (D-36, which supersedes D-23 and L13 of D-29): there is a single
reopen path in the store, `reopen_conversation_conn`, used by every writer that carries a message into a closed
conversation and by the manual reopen route through `reopen_audited`. It acts only when the conversation is `closed`
and its channel is in `AUTO_REOPEN_CHANNELS` (`whatsapp`, `site`, `test`); any other channel — `internal`,
`assistant`, `cli` and every adapter channel — never reopens, so an internal conversation stays `closed` by design.
The final state depends on the source: a customer message, an agent answer and a manual reopen leave the
conversation `open` with no assignee; a human sender leaves it `transferred` with `assignee_id` set to the sender;
a device message leaves it `transferred` with no assignee (or the active channel owner on a member-owned line).
Every reopening raises `version` by one, reopens the
Case in the same write (`status = 'open'`, the `closed_*` fields back to `NULL`, `version + 1`, and a `case_opened`
event with payload `{"reopened":true,"trigger":...,"message_id":...}`; a conversation without a Case, such as a
`site` one, simply has nothing to reopen), and writes one `audit_log` row with `action = 'reopen'` carrying the
trigger, the message id, the previous assignee and the previous closing instant. Callers that publish their own
events pass `publish = false`; with `publish = true` the reopening writes exactly one `conversation.updated` with
the final state and, only when the assignee changes, one `assignment.changed`. There is no migration: `case_opened`
is already an allowed `case_events.kind` and `reopen` fits the existing `audit_log`. A reopened Case leaves the
closed count until it is closed again (`closed_at` is cleared), and abandoned executions stay abandoned. A
`transferred` conversation keeps reopening to `open` through `reopen_audited`, which now also publishes
`conversation.updated`; `change_status(Open)` still refuses a closed conversation with `ConversationClosed`, and
`reopen_audited` answers the same (409 `conversation_closed`) for a closed conversation on a channel outside the
list, with the version conflict (412) checked first.

**The repository (`Store::cases()`)** offers `create`, `get`, `by_conversation`, `list` (filters `status`,
`agent`, `channel` and `since`, with pagination by id cursor), `events` (paginated by `seq`, which is the cursor of
the timeline) and `register_event` (idempotent by `idempotency_key`). The `seq` is computed as `MAX(seq) + 1`
inside the write, so two events do not dispute the same position. `case_events.execution_id` remains without a
foreign key: whoever checks that the execution exists **in this org** is the repository, before writing.

**What does not exist yet:** the Case route (FX-29), the start of an execution and the transition of the engine
(FX-08, FX-13) and the effect queue (FX-21). Until then, nobody writes to `flow_executions` through the
repository: the only effect of the closing on an execution is the abandonment described above.

### Flows, revisions, executions and effects

The flow belongs to the **organisation**, not to the agent: the agent receives an explicit permission to use each
flow. Migration `0013_flows_revisions_executions_and_effects`, additive — it changes no existing table; the only
addition outside the six tables is the index `ix_cases_org_agent` in `cases` (the `?agent=` filter of the Cases
list, which was missing in 0012).

| Table | Own columns |
|---|---|
| `flows` | `slug` (unique per org, comes from the `id` of the script), `name`, `description`, `status` (`active`/`inactive`), `draft_source`, `current_revision`, `version` |
| `flow_revisions` | `flow_id`, `number` (unique per flow), `source`, `source_sha256`, `definition_json` (the IR), `schema_version`, `published_at`, `published_by`, `resolutions_json`. **Immutable** |
| `agent_flows` | `agent_id` + `flow_id` (primary key with `org_id`), `released_at` — the permission |
| `flow_executions` | `case_id`, `flow_id`, `revision_id`, `status` (`active`/`completed`/`abandoned`/`failed`), `current_node`, `data_json`, `result`, `end_reason`, `started_at`, `completed_at`, `version` |
| `flow_execution_steps` | `execution_id`, `node_id`, `order`, `status` (`pending`/`partial`/`completed`), `data_json`, `actors_that_acted_json`, `entered_at`, `finished_at` |
| `flow_effects` | `case_id`, `execution_id`, `key` (unique per execution), `kind`, `payload_json`, `state`, `attempts`, `last_error`, `next_attempt_at`, `sent_at`, `created_at` |

Rules that the database guarantees on its own (test `crates/poph-store/tests/flows_migration.rs`):

- **One `active` execution per Case**: `ux_flow_executions_active` is a **partial** unique index
  (`WHERE status = 'active'`). Closed executions accumulate as a history of which flow went through that service.
- **A published revision is immutable**: the triggers `tr_flow_revisions_without_update` and
  `tr_flow_revisions_without_delete` refuse `UPDATE` and `DELETE` with an explanatory message. The deletion trigger has
  a `WHEN` on purpose: deleting the **flow** (`DELETE /flows/{id}?force=true`) keeps working and takes its revisions
  in the cascade — at that instant the flow no longer exists, and the trigger only blocks the deletion of a loose
  revision, with the flow standing.
- **Nothing crosses an organisation**: the references are composite — revision → flow, permission → agent and →
  flow, execution → Case, step → execution, effect → Case and → execution. All with `ON DELETE CASCADE` on the
  parent.
- **Deleting the agent deletes only the permission**: `agent_flows` cascades with `agents`, and neither the flow
  nor the revisions (which belong to the organisation) disappear with it.
- **`slug` unique per org, `number` unique per flow**: the same slug in another organisation is accepted (the flow
  is theirs); the number 1 exists in each flow.
- **Effect idempotency**: `ux_flow_effects_key` is unique on `(org_id, execution_id, key)`; repeating the same
  transition generates no second message.
- **Coherence between situation and instant**: `CHECK`s tie `flow_executions.status` to `completed_at`,
  `flow_execution_steps.status` to `finished_at` and `flow_effects.state` to `sent_at`, in both directions.
- **The columns are English** since `0026_english_columns`: it renames the five remaining Portuguese
  columns to `name`, `description`, `source`, `schema_version` and `node_id`, preserving every row, index
  and trigger.
- **The stored values are English** since migration `0024_english_stored_values`: it rebuilds `cases`,
  `case_events`, `flow_executions`, `flow_execution_steps`, `flow_effects` and `matrix_failure_notices`
  with the English checks and translates the stored texts (the stored texts become `active`, `pending`, `message_to_customer`, `without_room` and so on).
- **The situation texts** (`status`, `state`) and the effect types (`kind`) are a closed list; the test crosses
  them with the `poph-types` vocabulary (FX-03) and confirms that an invented value is refused.
  The effect types are `message_to_customer`, `notify_whatsapp` and `forward` (migration `0013`), plus
  `sync_calendar` and `schedule_transition`, added by migration `0020_flow_http_effects`, plus `send_document`,
  added by migration `0047_document_templates`. Both `0020` and `0047` rebuild `flow_effects` in one transaction,
  keeping every id, state, payload, attempt and index, and only widen the `kind` check.
  `schedule_transition` is accepted by the database but is not enabled (PA-138b not released).

The HTTP delivery of `sync_calendar` creates no table or column. The configuration is in `[http_effects]`
([configuration.md](configuration.md)) and the state of the effect continues in the columns above (`state`,
`attempts`, `last_error`, `next_attempt_at`). The reason stored in `last_error` is fixed and may carry only
the error code of the service. The receipt that prevents the second creation of the event stays in pop-api
(`pa_case_effect_receipts`, to be created by A-03), not in the Harness.

Decisions that the reader of the schema needs to know:

- **`flow_executions.flow_id` and `revision_id` stay without a foreign key.** Deleting a flow cannot delete the
  history of the service (§6.2: "Cases and events remain"); with a cascading FK, the forced deletion of the flow
  would take the executions with it. Whoever checks the org and the existence is the repository, in the same
  transaction (the same precedent as `case_events.execution_id`; maintainer decision in FX-06: **not** to rebuild
  `case_events` to add an FK).
- **`flows.current_revision` is a number, without an FK to `flow_revisions`.** The two tables would reference each
  other (the revision points at the flow, the flow points at the current revision) and this project does not use
  deferrable FKs: whoever guarantees the coherence is the publication transaction (FX-09).
- **`flow_revisions.published_by` keeps the type of the actor** (`admin_token`, `cli`, `system`, `plugin`,
  `matrix_user` — the vocabulary of `audit_log.actor_kind`). The id of the actor and the detail stay in `audit_log`
  (`flow_publish`), so as not to duplicate the audit inside an immutable row.
- **`flows` has no `created_at`/`updated_at`**: the flow list orders by name, and the columns are exactly the ones
  of PRD §7.1. If the screen needs "created at", it is a new migration.
- **The table and column names follow the ones of the Cases**: they are the names the API and the Console use
  (contract decision of the maintainer in FX-06).

**Message write throughput, before and after** (`cargo test --release -p poph-store --test throughput
-- --ignored --nocapture`; the station had other agents compiling, so the comparison is valid, not the absolute
value):

| Run | Without 0013 | With 0013 |
|---|---|---|
| 1 thread | 22,253 msg/s | 21,615 msg/s |
| 32 concurrent | 62,388 msg/s | 61,741 msg/s |
| 256 concurrent | 69,774 msg/s | 67,319 / 68,723 msg/s |
| p95 of the write | 105 µs | 97 / 204 µs |

The ranges overlap and the write path of `messages` was not touched: the new indexes belong to tables that the
message does not write (`cases` only receives reads from the new index).

**What does not exist yet:** the repositories of flows, revisions, permission and Cases are FX-07 and FX-09; the
engine that writes execution, step and effect is FX-13 onwards. Until then, nobody writes to these tables — only the
schema exists.

### Repository of flows and per-agent permission

`Store::flows()` (`crates/poph-store/src/repos/flows.rs`) is the only door to the `flows` and `agent_flows`
tables. It does not compile a script and does not publish a revision: whoever writes `flow_revisions` is FX-09.

- **Registration.** `create`, `get`, `by_slug` (returns `None` when it does not exist), `list` (situation filter,
  cursor by id) and `update` with `If-Match` (`expected` = `version`). An old version returns
  `ConflictOfVersion` (412) and writes nothing. `archived` is refused: the flow stays `active` or `inactive`.
- **Slug.** It follows the rule of the language (`FLX13`): lowercase letters, digits and `_`, starting with a
  letter, from 2 to 64 characters. Repeated in the same org it is refused (`Validation` on the `slug` field); in
  another org it is accepted.
- **Deletion (`delete(org, flow, force)`).** It returns how many **active** executions the flow had.
  - Without an active execution: deletes and returns `0`.
  - With an active execution and `force = false`: refuses (`Conflict`, 409) with the count in the message; nothing
    changes.
  - With `force = true`: each active execution becomes `abandoned` with `end_reason = fluxo_excluido` and
    `completed_at` now, and gains the event `execution_abandoned` in the timeline of the Case (actor `system`).
    Revisions and permissions leave with it (cascade). **Executions and Cases stay**: the history of the service
    has no foreign key to the flow.
  - All in a single write: either the flow leaves with the executions abandoned, or nothing changes.
- **Permission.** `release`, `revoke`, `list_from_agent` (released flows, by slug), `list_agents_of_flow` and
  `replace_list`.
  - **Cap of 20 flows per agent** (`CAP_FLOWS_BY_AGENT`, PRD §15). The release of the 21st is refused with
    `CapOfFlowsByAgent` (API code `max_flows_per_agent`, 409). Repeating the release of a flow that is
    already released does not count again.
  - **Batch swap (`substituir_list(org, agent, expected, flows)`).** In a single write: it checks the version of
    the **agent** (`If-Match`), the cap, that each flow belongs to the org, and swaps the whole list. If any step
    fails, the old list and the version of the agent stay as they were. A repeated flow counts once; an empty list
    is allowed (it removes every permission).
  - **Org.** A flow or agent from another org (or nonexistent) is refused with `NotFound`, not with a foreign
    key error.
  - **Agent version.** `release`, `revoke` (when it removes something) and `replace_list` advance `agents.version`
    and `agents.updated_at`. That way whoever read the list with the old version gets 412 on the next `If-Match`
    and does not overwrite someone else's change. Decision of this delivery: the permission is part of the agent
    configuration for the purpose of `If-Match`.
- **Deleting an agent** takes only the `agent_flows` row; the flow and the revisions belong to the organisation.
- **Isolation.** Every read and write receives `org_id`. The test `no_repository_reads_record_of_other_org`
  (`storage.rs`) covers flows, permission and deletion.

The cap is a constant of the repository. The `flows.max_flows_per_org` configuration of PRD §9 (100 flows per
org) was **not** implemented in this delivery.

### Cart

| Table | Own columns |
|---|---|
| `carts` | `conversation_id`, `status`; the partial unique index guarantees **one open cart per conversation** |
| `cart_items` | `cart_id`, `product_id`, `quantity` (> 0), `unit_price_cents` |

### Input, output, turns and audit

| Table | Own columns |
|---|---|
| `inbox` | `integration_id`, `external_message_id`, `payload_json`, `received_at`, `processed_at`, `attempts`, `last_error` |
| `outbox` | `conversation_id`, `turn_id`, `seq`, `kind` (`text`/`file`/`presence`), `payload_json`, `state` (`pending`/`sending`/`sent`/`failed`), `attempts`, `last_error`, `sent_at`, `external_message_id` |
| `turns` | `conversation_id`, `agent_id`, `state` (`running`/`done`/`failed`/`skipped`), `jev_json`, `retrieved_json`, `tools_json`, `timings_json`, `messages_json` (ids of the customer messages the turn answered, migration `0030`), `input_tokens`, `output_tokens`, `cost_micros`, `error`, `started_at`, `finished_at` |
| `audit_log` | `org_id` null = global action, `actor_kind` (`admin_token`/`system`/`plugin`/`cli`/`matrix_user`/`human`), `actor_id`, `action`, `entity`, `entity_id`, `detail_json` |
| `schema_migrations` | `version` (primary key), `name`, `applied_at` |

Unique idempotency keys (PRD §6):
- input: `ux_inbox_external` on `(integration_id, external_message_id)`;
- output: `ux_outbox_turn_seq` on `(turn_id, seq)`.

**Migration `0011` (MX-40): `outbox.external_message_id`.** Text column, nullable and with no default value,
additive: items already sent keep `NULL` (their id was never stored).

- **What it keeps:** the id the channel gave to the sent message — in Evolution, the `key.id` of the `sendText`/
  `sendMedia` response. It is what phase 2 uses to recognise the echo of its own send (`fromMe` with this id = echo,
  discard) and to distinguish the message typed on the device.
- **Who writes it:** the WhatsApp output (`crates/poph-server/src/whatsapp_output.rs`) when marking the item as
  `sent`, in the same write as the confirmation (`confirm_send_with_id`). A send that fails leaves no id: the column
  is only written when the channel confirms.
- **Channel without an id:** a plugin in an external process may return no id, and Evolution may answer without
  `key.id`. Then the column stays `NULL`, and that is **not** a send failure: the channel contract (`FutureCommand`,
  in `poph-types`) carries no id; whoever needs it uses `WhatsAppEvolution::send_with_receipt` (`ReceiptFuture`).
- **Read:** `box_output().external_id(org, id)`. It stays out of the `ItemOutput` format on purpose — the format of
  the item is used by other crates and the column is a detail of the channel.
- **Backup:** the column travels with `outbox` in `--with-conversations`; an old file, without it, imports and leaves
  the id null.

## 5. The `agents` table in detail

The fields are the ones HR-03 marked `V1`, plus the ones PRD §7.2 asks for and that today are global in POP Atende
(and become per agent in the Harness).

| Column | Default | Observation |
|---|---|---|
| `name`, `slug`, `description`, `status`, `agent_type`, `category` | — | identity and profile; `slug` unique per org; `agent_type` `custom`/`standard` and `category` are parity (no effect on the engine) |
| `default_department_id` | null | department of the new conversations |
| `human_handoff_enabled` / `human_handoff_department_id` | `0` / null | gates G1 and G4 |
| `provider`, `model`, `temperature`, `max_output_tokens` | empty, empty, null, null | **applies per agent** in the Harness (PRD D6); an empty `provider`/`model` inherits the instance `[llm]` default, and an explicit per-agent value wins; null temperature/output cap = default of the configuration |
| `max_context_messages` | 30 | kept **for parity/the importer**; the engine budgets by tokens |
| `max_context_tokens` | 64,000 | context budget |
| `max_tool_rounds` | 4 | tool rounds per turn |
| `max_tool_calls_per_message` | 10 | tool calls per message |
| `rag_top_k` / `rag_min_score` | 3 / 0.0 | top-k and relevance cut (new in the Harness, PRD §9) |
| `jev_json` | `{}` | flags and thresholds of this agent's Jev; empty = inherits the configuration |

Decisions recorded:
- **`product_category_ids` became a link table** (`agent_product_categories`), instead of a list inside `agents`.
  The content of the contract is the same and the link gains referential integrity.
- **Changing an `Option` field = "do not touch".** The `update` uses `COALESCE`: passing `None` keeps the current
  value; there is no way to **clear** a department through that path. Clearing requires its own method (HR-21
  decides, when the API needs it).
- **Routing rules by intent do not exist** (decision D-06): no table, no column, no route.

## 6. Isolation between orgs

Every repository receives `org_id` and filters by it — there is no business method without an org in the signature.
The test `no_repository_reads_record_of_other_org` creates data in org A and queries everything with org B,
repository by repository (categories, departments, agents, agent categories, instructions, conversations, messages,
turns, input, output, tokens and audit).

**Reads without an org, on purpose (two):**
- `Tokens::by_hash` — authentication step, which does not yet know which org the token belongs to. It returns only
  a token that is not revoked.
- `Matrix::orgs_linkeds` — discovery step of the mirroring loop, which also does not yet know which org to look at.
  It returns only org, backfill cut and timestamps: no conversation and no customer.

## 7. Repositories of this delivery

All with `org_id` in the signature, `create`/`get`/`list` and `update` with `expected` (version) in the editable
ones:

| Repository | Operations |
|---|---|
| `orgs()` | `create`, `get`, `by_slug`, `list`, `update`, `delete` (returns how many agents there were), `delete_forced` |
| `tokens()` | `create`, `get` (org), `by_hash`, `by_id`, `list`, `revoke` |
| `categories()` | `create`, `get`, `list`, `update`, `delete` |
| `departments()` | `create`, `get`, `by_name`, `list`, `update`, `delete` |
| `agents()` | `create`, `get`, `by_slug`, `version`, `list`, `names`, `count_active_by_org`, `get_for_turn`, `list_active` (D-05), `update`, `delete`, `define_categories`, `categories` |
| `instructions()` | `get`, `version`, `save` (`expected = 0` creates), `list`, `delete` |
| `conversations()` | `create`, `get`, `list`, `list_filter`, `list_recents`, `list_by_agent_channel`, `change_status` (reopen/transfer/close), `touch`, `define_summary`, `agent`, `changed_since`, `set_customer_name`, `reopen_audited`, `close_audited`, `close_by_agent`, `transfer`, `transfer_audited`, `assignments`, `assign_audited`, `takeover_audited`, `handback_audited`, `mark_read`, `identifier_client`, `normalise_name_client`, `listing_plan` |
| `auto_close()` | `candidates` (eligible by cutoff, channels and limit, oldest customer message first), `close_inactive` (re-evaluates the predicate in the write; `closed_by = 'system'`) |
| `media()` | `reserve` (atomic work lease for `download`, `reading` or `transcription`), `reclaim_expired`, `pending_downloads`, `pending_readings`, `pending_transcriptions`, `complete_download`, `fail_download` (retry with `next_attempt_at` or permanent `media_reason`), `complete_reading`, `fail_reading`, `complete_transcription`, `fail_transcription`, `attachment`; completion and failure require an unexpired lease checked in the same transaction; transcription becomes `pending` only from the final audio `kind` and is cleared on non-audio reclassification or permanent download failure; visible changes publish `message.updated` with `{"message_id": "..."}` in the same transaction. Backup skips pending attachments (and their ids in `messages.attachments_json`), exports `failed` rows without a hash so the blob reader skips them, and restore normalizes missing hash/path only for `pending` or `failed` rows; retention keeps a message with a `pending` attachment and its attachments until the attachment reaches a terminal state |
| `messages()` | `write` (idempotent by the external id), `write_with_attachments`, `write_with_output`, `list`, `last_set`, `get`, `had_messages_before`, `last_rowid`, `count_rows`, `since`, `authors`, `register_response_human` (MX-04: message, output, transition and audit in a single write), `register_response_human_message` (the Inbox human message, idempotent by `client_message_id`), `attachment_of_conversation`. It does not move the conversation marker. On the `test` channel, `write`, `write_with_attachments` and `write_with_output` also publish `message.created` and `conversation.updated` in the same transaction, with the same payloads the WhatsApp inbound path publishes; other channels are unchanged |
| `org_events()` | `record`, `list_since`, `list_visible_since` (cursor by `seq`, filtered by the actor visibility) |
| `internal_chat()` | `create`, `get`, `list_for`, `conversation_for`, `messages`, `post`, `add_participants`, `leave`, `remove_participant` |
| `department_memberships()` | `list`, `departments_of`, `replace` |
| `department_invites()` | `for_actor`, `for_department`, `find`, `create`, `accept`, `decline`, `revoke` |
| `actor_offboarding()` | `state`, `cutoff_at`, `reactivate`, `apply` (state, removals, owned-channel release, assignment release and receipt in one write) |
| `push_subscriptions()` | `register` (upsert by endpoint), `remove`, `targets` |
| `inbox()` | `receive` (New/Duplicated), `mark_processed`, `receive_with_message`, `count_pending`, `list_pending`, `list_open`, `defer`, `attempts`, `get` |
| `outbox()` | `enqueue` (idempotent by turn+seq), `change_state`, `start_send`, `confirm_send`, `confirm_send_with_id`, `fail_send`, `count_by_state`, `list_pending`, `external_id`, `sent_with_external_id`, `list_files_of_conversation`, `get`, `delivery_received`, `receive_from_channel`, `receive_from_device`, `attachments` |
| `turns()` | `start`, `start_with_messages`, `answered`, `finalise`, `fail_orphans`, `get`, `in_progress`, `list` |
| `audit()` | `register`, `list` |
| `products()` | `create`, `get`, `by_slug`, `list`, `list_active`, `update`, `delete`, `references`, `categories_visible`, `agent_visible`, `for_index`, `active_by_ids`, `active_of_category`, `category_name`, `index_text` |
| `knowledge()` | `create_group`, `get_group`, `list_groups`, `update_group`, `delete_group`, `list_items_by_id`, `create_item`, `get_item`, `list_items`, `update_item`, `delete_item`, `link_agent`, `unlink_agent`, `agent_groups`, `agents_from_group`, `agent_items`, `group_name_of_item` |
| `library()` | `create`, `get`, `list`, `count_rows`, `delete`, `delete_audited` |
| `carts()` | `summary`, `add`, `remove`, `clean` |
| `cases()` | `create`, `get`, `by_conversation`, `list`, `events`, `close_without_conversation`, `register_event` |
| `flows()` | `create`, `get`, `by_slug`, `list`, `count_rows`, `update`, `delete`, `release`, `revoke`, `list_from_agent`, `list_agents_of_flow`, `replace_list` |
| `revisions()` | `publish_revision`, `get`, `get_by_id`, `current`, `list` |
| `executions()` | `start_execution`, `apply_transition`, `transition_already_applied`, `opening_already_done`, `get`, `active_of_case`, `from_case`, `active_by_revision`, `stages`, `effects` |
| `effects()` | `orgs_with_pending`, `list_pending`, `get`, `start_send`, `confirm_send`, `fail_send`, `defer` |
| `matrix()` | `link`, `unlink`, `state`, `linked_orgs`, `ensure_room`, `mark_room_ready`, `mark_room_ready_with_name`, `set_mirrored_customer_name`, `room`, `rooms_ready`, `room_by_room_id`, `define_last_status`, `set_space_of_room`, `ensure_space`, `space`, `list_spaces`, `disable_space`, `read_cursors`, `delay_of_messages`, `advance_messages`, `advance_messages_with_id`, `rewind_cursor_messages`, `advance_conversations`, `register_failure`, `count_failures`, `list_failures`, `remove_failure`, `human_response_failures`, `record_notice_outcome` |
| `matrix_asset()` | `register`, `pending`, `mark_draft`, `mark_deleted`, `defer`, `org_pending` |
| `retention()` | `scan_table` (org, cut, simulation) |
| `analytics()`, `conversation_analytics()`, `sla_analytics()`, `usage()` | aggregated reads (see §10 and the analysis sections) |

The crate no longer has a pending repository: every module above is in `crates/poph-store/src/repos/`. `rag.db`
(HR-16) is in another crate.

## 8. Start-up order

1. `poph migrate` (or the first opening of the `Store`) creates `data/`, `harness.db` and `rag.db`.
2. Migrates `harness.db` to version 1 and records it in `schema_migrations`.
3. Creates `rag.db` with the control table (version 0).
4. `poph doctor` checks folder, databases and versions; it warns when a migration is missing and fails when the file
   is not SQLite.

## 9. Limitations

- `rag.db` without tables (HR-16) — `poph doctor` shows version 0, and that is expected.
- No encryption of `secrets_enc` (HR-26): the column exists, the encrypted content enters there.
- No automatic retention/cleanup (HR-51): the time columns already exist for the sweep.
- No POP Atende migration (HR-52): the importer reads Postgres and writes through these repositories.
- `unnest`/mass batch: the optimised path is concurrency on the same writer (the batch is its own); there is no
  "insert N messages at once" API — if HR-13/HR-23 needs it, it is a new batch command, not a change to the design.
- ARM: SQLite `bundled` is C; the aarch64 `cargo check` only runs on the crates without C on this station (D-02).
  The ARM binary is compiled on the ARM64 test machine (HR-56).

## 10. Products and the product index

Repository: `store.products()` (`crates/poph-store/src/repos/products.rs`). The tables
`products`/`product_categories`/`agent_product_categories` already existed from HR-04b — **no new migration**.
Operations: `create`, `get` (org), `by_slug`, `list`, `list_active`, `update` (`If-Match`), `delete`,
`categories_visible`, `agent_visible`, `for_index`, `active_by_ids`, `active_of_category` and `category_name`.
Everything scoped by `org_id`.

Rules of the repository that the schema does not express on its own:

- `slug` is derived from the name when it does not come; unique per org (index `ux_products_slug`).
- `price_cents >= 0` (the `CHECK` exists; the validation error names the field).
- `category_id` is checked in the repository before the write: a category from another org gives "not found", not a
  raw SQLite error.
- `None` in `ChangeProduct` = "do not touch" (same rule as HR-07).

In `rag.db`, the products gained their own tables (`rag_produtos`, `rag_produtos_trechos`, `rag_produtos_fts`),
created by the same `CREATE TABLE IF NOT EXISTS` as the HR-16 tables — an existing `rag.db` only gains the tables on
the next opening, without a migration and without losing the vectors of the knowledge base. The cleanup by model
divergence also deletes the product tables.

Price, unit, conditions, includes and excludes do **not** enter the index nor the source hash: changing a price
re-embeds nothing and appears in the next answer (see `docs/concepts/products.md` §1).

## 11. Matrix module

Migration `0005_tables_matrix`, with the five tables of section 8 of the module PRD. Repository in `poph-store`
(`store.matrix()`, `crates/poph-store/src/repos/matrix.rs`) and **not** in `poph-matrix`: the database and the rows
belong to this crate, `poph-matrix` is an HTTP client and keeps depending only on `poph-types`, and `poph-server`
(which imports both) connects one to the other. The dependency table of `AGENTS.md` gains no new edge.

| Table | What it keeps |
|---|---|
| `matrix_orgs` | `org_id` (primary key), `enabled`, `enabled_at` (backfill cut), `updated_at` |
| `matrix_rooms` | `conversation_id` (primary key), `org_id`, `room_id` (unique), `space_room_id`, `last_status`, `client_name_mirrored` (§11.7), `state` (`creating`/`ready`), timestamps |
| `matrix_spaces` | `id`, `org_id`, `department_id`, `space_room_id`, `alias`, `origin` (`auto`/`linked`), timestamps |
| `matrix_state` | `org_id` (primary key), `messages_cursor`, `messages_cursor_id`, `conversations_cursor_at`, `conversations_cursor_id`, `version`, `updated_at` |
| `matrix_failures` | `id`, `org_id`, `message_id`, `reason` (short code, up to 64 characters), `attempts`, timestamps |

Rules that the schema and the repository guarantee:

- **Every row has `org_id`** and deleting the org deletes the rows of the module (`ON DELETE CASCADE`); the room
  points at the conversation by composite key `(org_id, conversation_id)`.
- **No column keeps customer text, phone or token** — the only exception, on purpose, is
  `matrix_rooms.client_name_mirrored` (§11.7), which keeps the display name already sent to the room. A new column
  in those tables goes through the test `no_column_of_module_tables_stores_customer_text_phone_or_token`
  (`crates/poph-store/tests/matrix.rs`), which compares the list of columns with the reviewed one.
- **`matrix_failures.message_id` without a foreign key**, on purpose: the extra unique index on `messages` brought the
  write throughput down (§2). The org of the message is checked by the repository.
- **One space per department** and one space/alias per org does not serve two departments; the uniqueness is per org
  because two orgs of the same Synapse may link the same space (phase 3). `matrix_rooms.room_id` is unique
  **globally**: a room belongs to a single conversation.
- **Message cursor** is the `rowid` of the last mirrored message (the same as `Messages::since`). **Conversation
  cursor** is the pair (`updated_at`, `id`) — the id breaks the tie when two conversations change in the same
  millisecond. Both only move forward: repeating a batch changes nothing.
- **Backup**: the `matrix_*` tables do not travel in the org backup (see `backup-format.md`).

### 11.1 The room provisioning port

The room provisioning (`crates/poph-matrix/src/rooms.rs`) writes no SQL and does not talk to the database: it
receives the persistence through the `RoomsPort` port, whose implementation in production is the `store.matrix()`
of this crate, wired by `poph-server`. The port asks for four things, and that is what the implementation has to
guarantee:

| Operation of the port | What the implementation does |
|---|---|
| `room` | reads the row of the conversation (`room` of the repository) |
| `ensure_room` | writes in `creating` and returns the row that already existed (the first `room_id` wins; a room of another conversation is a conflict) |
| `mark_ready` | `creating` → `ready` |
| `had_messages_before` | is there a message of the conversation before the `enabled_at` cut? (it decides the notice of non-mirrored history) |

That way the decision to create the room stays in the module (which needs it for the injected-failure test) and the
database remains the responsibility of this crate — the dependency table of `AGENTS.md` gains no new edge.

**Power on creation.** The `createRoom` sends the agent's ghost as creator with power **100** (`POWER_CREATION`): it
is what Synapse requires for the creator to write its own `m.room.power_levels` on creation. Once the room is done
(name, topic, metadata, participants and notice), the creation reads the `m.room.power_levels`, changes **only** the
agent's power to `matrix.agent_power` respecting the floor of 50 (`POWER_MINIMUM_AGENT`, the minimum for the module
to keep rewriting metadata and name) and rewrites the event preserving the other fields. If the demotion fails, the
room remains usable with the creation power and the log carries `power_demotion_failed` (there is no new
attempt). With the creator below 100, Synapse answers `403 M_FORBIDDEN` (`user_level (50) < send_level (100)`) and
leaves the room half created — it was the defect that brought down A1 of the acceptance (MX-31); the fake Synapse of
the tests started validating that rule.

Repository operations (all with `org_id`, except the discovery `linked_orgs`):

| Operation | Behaviour |
|---|---|
| `enable` / `disable` / `state` | idempotent; repeating does not fail. Turning it back on writes a new `enabled_at` (the backfill does not go back in time); turning it off preserves the cut |
| `ensure_room` | idempotent per conversation: it returns the room that exists; a room already linked to another conversation is a conflict |
| `mark_room_ready` | `creating` → `ready`; an already ready one is not rewritten |
| `room` / `room_by_room_id` | read by conversation or by the Synapse id |
| `define_last_status` | writes the last situation of the mirrored conversation |
| `ensure_space` / `space` / `list_spaces` | idempotent per department; a space of another department is a conflict |
| `disable_space` | deletes the `matrix_spaces` row of the department and zeroes the `space_room_id` of the rooms of that space (§11.4); nothing is deleted in Synapse; repeating returns `removed = false` |
| `set_space_of_room` | writes (or removes, with `None`) the `space_room_id` of the room; repeating the same space does not rewrite |
| `read_cursors` / `advance_messages` / `advance_conversations` | monotonic cursors; an org without a row reads zeros |
| `delay_of_messages` | counts the messages of the org after the cursor (same filter as the loop: `user`/`assistant`) and returns the creation of the oldest one — it is the "lag" of the API of MX-22 |
| `register_failure` / `count_failures` / `list_failures` / `remove_failure` | repeating the failure of the same message updates the row instead of duplicating it |

### 11.2 Incremental read

Two reads for the mirroring, both on the **reader** of the pool (never on the writer), so that the turn does not
dispute with them:

| Query | Key and order | Filter | Index |
|---|---|---|---|
| `Messages::since(after, limit)` | `rowid` ascending, after the `after` argument | only `role` `user` and `assistant` (`tool` and `system` never enter) | the `rowid` of the table itself |
| `Conversations::changed_since(after, limit)` | `(updated_at, id)` ascending, after the pair in `after` (`None` starts from the beginning) | none (global read) | `ix_conversations_updated (updated_at, id)` |

- `since` returns `MessageSince`: `rowid` (the cursor), `id` (from where the `txnId` comes, MX-13), org,
  conversation, direction, role, origin, author, text, attachments, external id and `created_at`. Cap of 1000 rows
  per page.
- `changed_since` returns the complete `Conversation`. The id breaks the tie when two conversations change in the same
  millisecond, so none disappears between pages. Cap of 1000.
- Both are global, without an org filter: each row brings `org_id`, and whoever mirrors filters. The cursors of
  `matrix_state` are per org (see §11), so the loop (MX-14) decides how to use them.

**Migration `0006` (MX-05): `ix_conversations_updated (updated_at, id)`.** Additive, it only creates the index.
Reason: without it, `changed_since` does `SCAN conversations` and sorts in a temporary structure on every page
(plan measured before the index). With it, the plan becomes `SEARCH conversations USING INDEX
ix_conversations_updated`. The simpler index `(org_id, updated_at)`, suggested in the task, does not serve the
global query, which is why the key is `(updated_at, id)`.

**Cursor by `rowid` and reuse (solved in MX-14).** The `rowid` may be reused when the row with the highest `rowid`
is deleted (retention or deleting a conversation): the next message receives the same number and, without anything
else, would fall below the cursor. That is why `matrix_state` also keeps the **id** of the message at the cursor
position (`messages_cursor_id`, migration `0007`). Rule adopted by the loop (see §11.3): a row at the cursor
position with the same id was already mirrored and is skipped; with another id it is a new message and is mirrored.

### 11.3 Message mirror

The loop (`crates/poph-server/src/matrix_mirror.rs`, `MatrixMirror`) reads `messages` through the read of §11.2 and
delivers to Synapse through the injected destination (`TargetMatrix`). Rules that the code and the tests
guarantee:

- **Cursor per org, global read.** Each linked org has its row in `matrix_state`. The loop reads once from the
  **smallest** cursor among the linked orgs and filters by org after reading: one query serves all of them, and each
  org only processes rows of its own, after its own cursor. Turned-off orgs generate no call at all.
- **Contiguous watermark.** The cursor of every linked org only moves up to the first unresolved row. Resolved =
  sent, skipped by rule (human answer, empty text, tool), isolated in `matrix_failures`, or already mirrored. Nothing
  is skipped: what stayed pending comes back in the next cycle, and the `txnId` (stable per message) prevents a
  duplicate in Synapse.
- **Backfill cut.** A message with `created_at` before the org's `enabled_at` is not mirrored (P8).
- **Transient failure** (network, 5xx, 429, deadline): it stays pending, the cycle stops at that point and the next
  one waits for a delay that doubles on each cycle with a failure, up to 60 s.
- **Definitive failure** (4xx from Synapse): the attempt is counted in memory per message. Up to 3 attempts it stays
  pending; on the third it writes `matrix_failures` with the short code of the error (e.g. `M_FORBIDDEN`) and the
  queue goes on. Without a code, `send_rejected`; room failure, `room_rejected`.
- **Delivery in parallel between rooms**, up to `matrix.concurrency`; inside a room, in order.
- **Limited memory.** It reads in pages of 200 rows and at most 25 pages per cycle. Measured: 50 thousand pending
  messages with Synapse down; the cycle reads only the first page and stops (~0.7 ms in release; test
  `memory_with_50_mil_pending`, `--ignored`).
- **R5 (cursor ahead).** If the cursor of an org goes past the highest `rowid` that exists (restored database or
  deleted rows), the cursor goes back to that last row before reading.
- **Conversation without `external_peer`** (e.g. console channel): the room client uses the conversation id as
  identifier. Local decision of MX-14, so as not to generate a failure in every message of that channel.
- **Log:** only ids, counters and error code. No message text.

Not wired into `poph serve` yet: MX-20 is what wires it.

### 11.4 Spaces per department

In Element the attendant sees the work organised by department: each department is a Matrix **space** and the room
of each conversation sits inside the space of the department that serves it. The service
(`crates/poph-matrix/src/spaces.rs`, `Spaces`) decides and executes; the database enters through the `SpacesPort`
port, and it is `poph-server` that implements it over `store.matrix()` (same boundary as `RoomsPort`, §11.1).

| Operation of the port | What the implementation does |
|---|---|
| `space` | reads the row of the department in `matrix_spaces` |
| `ensure_space` | writes space + alias + origin (`auto`/`linked`) and returns the row that already existed |
| `space_of_room` | reads `matrix_rooms.space_room_id` |
| `set_space_of_room` | writes (or removes) `matrix_rooms.space_room_id` |

Rules that the service guarantees:

- **Department (P3):** `target_department_id` of the conversation; otherwise `default_department_id` of the agent;
  otherwise none. Without a department the room enters no space, it is not an error and **no** space call is made to
  Synapse.
- **Space created by the module (`origin = auto`):** deterministic alias
  `#dep_<department id without hyphen>:<server>`, `creation_content.type = m.space`, name = name of the department,
  short topic, `with.sofacoding.department` with the department id. The alias is the lock: repeating falls into
  `M_ROOM_IN_USE`, resolves the alias and continues in the **same** space (the same two-step of P6, proven in
  MX-02). The alias `#dep_.*` is shared with the Python Application Service registration (it is not exclusive to
  anyone).
- **Space that already exists in Element (`origin = linked`):** the operator informs the id (`!…`) or the alias
  (`#…`). Before using it, the module checks that the **Application Service bot** (`@<prefix>_as_bot`) is a member
  of the space and has power to write `m.space.child` (the `state_default` of the space, 50 by default). If either
  is missing, the error says what to do in Element — invite the bot and give it the power — and **nothing is
  written**. That lack of permission is classified as **transient** on purpose: when the operator fixes it, the room
  enters in the next cycle; treating it as definitive would make the room be isolated and never tried again.
- **Who writes what:** the space belongs to the bot (single owner per org, independent of the conversation's agent)
  and it is the bot that writes `m.space.child`; the room belongs to the agent's ghost (MX-11), so it is the ghost
  that writes `m.space.parent` and the join rule.
- **Room inside the space:** `m.space.child` in the space (`state_key` = room, body with `via`), `m.space.parent` in
  the room (`state_key` = space, `via` + `canonical: true`) and `m.room.join_rules = restricted` with `allow`
  pointing at the space.
- **Invites:** the members of the space that are neither the bot nor ghosts of this instance are invited to the
  room, in batches (`LimitsInvitation`: 20 per batch, 4 simultaneous, 100 ms pause, cap of 200 per pass — all code
  parameters, with no new key in `poph.toml`). Whoever is already in the room is not invited again.
- **Pending invite does not write the link:** `set_space_of_room` is only called when **all** the invites of the
  pass were delivered. With a failed invite, the pass returns `Positioned` with `failed_invitations > 0` and does
  **not** write `space_room_id` — if it did, the next pass would leave through `AlreadyPositioned` and the member left
  out would never be invited again (defect found in MX-29). The next pass redoes the path (the writes in Synapse
  are idempotent) and invites only whoever is not in the room yet; the state loop records
  `convite_pendente_no_espaco` in the log. Nothing is repeated inside the same call: the new attempt is the next
  pass.
- **Department change (transfer):** the same path puts the room in the new space first (`m.space.child`,
  `m.space.parent`, join rule, invites) and only then takes it out of the old one (`m.space.child` with empty
  content and empty `m.space.parent`). A crash in the middle leaves the room visible in two spaces — easy to fix —
  instead of disappearing from all of them.
- **No department after having a space:** the room leaves the space (`Removed`).
- **Idempotency:** a room already written into the department space generates **no** request; a space already
  written is neither recreated nor revalidated.
- **Who calls `place`:** the state loop (MX-15) on every changed conversation **and** the message mirror
  (`matrix_espelho`, MX-14) right after creating the room (MX-31, item 2). The second path exists because the state
  loop may have seen the conversation before the room existed: without it, a room created later only entered the
  space on the next change of the conversation. A positioning failure on creation does not bring the room creation
  down (it stays in the log, with org, conversation and short code; the state loop tries again on the next change).
- **No customer data:** the events carry department id, department name and room ids; no phone, conversation text or
  token.

### 11.5 Conversation state

The state service (`crates/poph-server/src/matrix_state.rs`, `ConversationStates`) walks `conversations` through
the incremental read of §11.2 and compares the situation of each conversation with what the room already mirrored
(`matrix_rooms.last_status`):

- **Conversation cursor per org**, in the pair (`conversations_cursor_at`, `conversations_cursor_id`) of
  `matrix_state`: the same pair as the incremental read, which breaks the tie between two conversations changed in
  the same millisecond. It only moves **after** the pass succeeds for those conversations: a transient failure
  (database or Synapse) leaves the cursor behind the pending conversation and the next pass tries again; a
  definitive failure (4xx other than 429) is recorded with the short code and the conversation is skipped, so the
  queue does not get stuck.
- **Watermark per org.** The read is global (one query serves every linked org); each org filters what is its own by
  its own pair, and the org cursor stops at the first pending conversation of its own.
- **What is written** is `matrix_rooms.last_status` (the situation already mirrored) and the metadata of the room.
  No new table: the MX-15 spec does not foresee a failure table for the state, and the code does not invent one.
- **Empty `last_status`** (room just created by MX-11) is read as an open conversation — the state in which every
  conversation is born —, so the first transfer already generates a notice.
- **No customer data:** the notice is fixed text per situation; the log carries org, conversation, situation and the
  error code.

### 11.6 Failure notice for the human answer

When the attendant's answer does not go out through WhatsApp for good, the module writes a notice in the room
(service `crates/poph-server/src/matrix_failure_notice.rs`, `FailureNotice`). The data it uses:

- **No new queue table.** The failure is read from the `outbox`: an item in `failed` whose message has the same
  `turn_id` and `origin = 'human'`. The notice does not touch `outbox`.
- **Partial index `ix_messages_human_turn`** (`org_id, turn_id`, `WHERE origin = 'human'`), in migration `0009`. It
  is partial on purpose: only the human answers enter it, and the other messages do not pay extra write cost (see
  §2).
- **Mark `matrix_failure_notices`** (key `org_id, outbox_id`): one row per output item that already had an outcome in
  the room. Columns: `outcome` (`notified`, `without_room` or `refused`), `reason` (short code of up to 64 characters,
  for example `recusado_pelo_canal` or `tentativas_esgotadas`) and `registered_at`. It does not keep the raw queue
  error, which may bring channel data.
- **Idempotency that survives a restart.** The mark is the lock: once written, the failure does not come back in the
  listing, so the next pass does not even reach Synapse. The row is written **after** Synapse accepts the notice, and
  the `txnId` of the notice is derived from the output item, so if the process dies in the middle, the repetition
  uses the same `txnId` and Synapse does not duplicate.
- **Only the org with the module on.** The listing walks the orgs of `matrix_orgs` with `enabled = 1`. The
  repository also checks that the output item belongs to the org (`INSERT … SELECT … FROM outbox WHERE id AND
  org_id`): an org does not write an outcome for another org's item.
- **Failure reason.** The queue writes `attempts of send exhausted` (constant `RETRY_LIMIT_REASON`, in
  `whatsapp_output.rs`) or the definitive error of the channel. The notice translates it into one of three fixed
  codes (`tentativas_esgotadas`, `recusado_pelo_canal`, `nao_informado`); the channel text enters neither the room
  nor the log.

Resumption rule: a transient failure (item in `sending`) does not appear in the listing. A transient Synapse error
at the moment of the notice marks nothing either: the next pass tries again. A definitive Synapse error marks
`refused` and is not repeated.

The `matrix_*` tables (including `matrix_failure_notices`) stay outside the org backup (see `backup-format.md`).

Proofs: `crates/poph-server/tests/matrix_failure_notice.rs` (definitive failure with a single notice, process restart
without repeating, transient followed by success without a notice, Synapse down postpones and the next pass notifies,
attempts exhausted with its own reason, conversation without a room, output that is not human, org turned off, canary
of text, phone and token, and the background loop that stops on the request).

### 11.7 Customer name in the room already created

The customer name comes from WhatsApp (`conversations.client_name`, MX-32) and may arrive **after** the room exists —
the room is born with the identifier. Two pieces keep what has already been done:

- **`matrix_rooms.client_name_mirrored`** (migration `0010`, nullable): last name already sent to Matrix for that
  room — the room name, the `client_name` of the metadata and the display name of the customer ghost. `NULL` means
  "this room has not received a name yet": it is the state of the room created before the migration and the one of
  the room whose customer does not have a `pushName` yet. The column is the **only** one of the module tables with
  customer data, and on purpose: without it the loop would rename the room on every pass.
- **`matrix_rooms` stays outside the org backup** (see `backup-format.md`). The name itself travels with `conversations`;
  what stays in the module is only the mark of what was already mirrored in the Synapse of that environment.

Rules:

- **MX-11 writes the name the room received** together with the `ready` (`mark_room_ready_with_name`, a single
  write): the `client_name` of the metadata, or `NULL` when the room was born with the identifier.
- **MX-15 renames** when the conversation has a non-empty name different from the mirrored one, in this order: (a)
  `m.room.name`; (b) metadata with the **current** state of the conversation (the conversation is read again before
  writing, so that a delayed name never returns a `closed` conversation to `active`); (c) customer ghost with the
  new name; (d) only then writes the mirrored one. A crash in the middle costs repeating the three calls — all
  idempotent —, never a duplicated room or notice.
- **No notice (`m.notice`)**: renaming is not a service event.
- **The name never goes back to empty**: a conversation without a name keeps what the room already has. There is no
  backfill sweep: the old room (created with the phone only) corrects itself on the next change of the conversation.
  If an attendant renamed the room by hand, the customer's next name overwrites it.
- **The old history of the room does not change**: the messages already sent stay as they were; only the current
  name of the room, the metadata and the ghost profile are updated.
- **The name does not go to the log**: the lines carry org, conversation and the error code.

## 12. Rules that the repositories guarantee (and the schema does not express)

This section gathers the invariants that were written as a comment inside `crates/poph-store/src/repos/` and that
keep applying. The schema only has what can be expressed in `CHECK`, unique index and trigger; the rest is checked
in the code.

### 12.1 Rules common to every repository

- **`org_id` in every read and write signature.** There is no method that queries a business table without the org
  scope; the test `every_business_table_has_org_id` asks `sqlite_master` and `no_repository_reads_record_of_other_org`
  creates data in org A and queries through org B.
- **Write through the dedicated writer, read through the pool.** Every write goes through a transaction
  (`BEGIN IMMEDIATE`) of the writer; the internal functions that other repositories call do **not** open their own
  transaction — the atomicity is that of the caller, and the `SAVEPOINT` rolls back entirely on the first error.
- **An editable entity has `version`**, required in the `If-Match` (`expected`): an old version returns a conflict
  (412) and writes nothing. `None` in a change field means "do not touch", never "zero it".
- **A published name is English and changes only as a breaking change:** table, column, index, trigger, route,
  `operationId`, JSON key, configuration key, metric and plugin protocol term are the English names of the
  repository; changing one of them is a breaking change recorded in the release note, never part of an internal
  refactor.

### 12.2 Retention (`retention().scan_table`)

- **What leaves**, always with the org swept and a date before the cut: messages and their attachments; `outbox`
  rows already sent; `inbox` rows already processed; closed turns (outside `running`), without pending output and
  without a message pointing at them; empty conversations (without message, turn, output or cart) created before the
  cut.
- **What stays:** pending `inbox` and `outbox` (any state that is not `sent`), turn `running` and any conversation
  with something that has not yet expired. Knowledge base, products, file library, orgs, agents, tokens,
  departments, categories and `audit_log` never enter the sweep.
- **`simulate` undoes at the end:** each swept org runs in its own `SAVEPOINT`; with simulation it is undone and the
  counts returned are the ones that would really leave. A database error leaves nothing half done.
- After the sweep, the result lists the `sha256` that still have an owner (live attachments and the agent library) —
  it is what the blob cleanup uses so as not to delete a file in use.

### 12.3 Flow effect queue (`effects()`)

| Operation | Transition |
|---|---|
| `list_pending` | reads what is still to be delivered (and what has already passed the wait) |
| `start_send` | `pending`/`sending` → `sending`, plus one attempt |
| `confirm_send` | → `sent`, with the delivery timestamp |
| `fail_send` | transient → `pending` with a wait; definitive → `failed` |
| `defer` | pushes the wait **without** counting an attempt (no integration) |

- **The attempt is written before the external call** (same rule as the output queue): if the process dies between
  the marking and the confirmation, the next pass finds the effect in `sending` and delivers again. It is **at least
  once** delivery; duplicating inside that window is accepted and documented.
- A repeated effect is not re-enqueued: the unique index `(org_id, execution_id, key)` protects the engine key
  (`node + index`).
- **No network here:** whoever delivers is the server loop. The cap and the increasing wait of the attempts belong to
  whoever delivers; this repository only writes what they decide.

### 12.4 Execution transition (`executions().apply_transition`)

A single write records: `flow_executions` (`status`, current node, data, result, end reason, `finished_at`,
`version + 1` checking the expected version), the timeline per step, one Case event per engine event (with `seq`
computed in the same write), the effects in the durable queue and, when the flow asks for the closing, the
conversation `closed` with the Case closed in the same transaction.

- **Order of the refusals:** idempotency **before** the version — repeating the key of a transition that already
  entered returns the same outcome, not 412; then version (412), execution that is not `active` (409) and Case closed
  (409). Only then the write.
- The idempotency key is mandatory (empty is 400): without it, two different transitions would collide on the same
  marker and the second would be read as a repetition.
- The node is written by **id**: whoever reconstructs the typed destination needs the IR at hand to know whether it
  is a step, a decision or an end. Forwarding is not executed in the database: it goes as an effect.
- A transition is not a customer message: it does not touch `conversations.last_message_at`.

### 12.5 Cart (`carts()`)

- **One open cart per conversation.** It is born on the first addition; a new conversation starts empty, and emptying
  keeps the cart open.
- **The price belongs to the record, not to the order:** the caller passes the product id and the quantity; the
  price is read from the catalogue inside the same write and written in the row (`unit_price_cents`). The total is
  the sum of quantity × price of each row.
- **The same product adds up in the same row**, and the price of the row becomes the one of the catalogue at the
  moment of the last addition.
- **Only an active product visible to the agent enters** (the same rule as the search), and the **quantity goes from
  1 to 999 per row**; a sum above 999 is refused without writing anything.

### 12.6 File library (`library()`)

- It is the **only source of file** the agent may send to the customer: it chooses an id from here, never a disk
  path.
- **No `If-Match`**: the table is not editable; to swap the content, the file is deleted and sent again (the blob is
  deduplicated by hash).
- **The content does not pass through here:** `blob_path` is the address relative to the blobs folder, and whoever
  writes the file is another crate. Deleting from the library does not delete the blob; an orphan is a matter for
  retention.
- Every read filters **org and agent**: an id of another agent, in the same org, returns "not found".

### 12.7 Administration tokens (`tokens()`)

- **Global** tokens come from the configuration (hash only); the org ones stay in this table.
- **The token value is never written** — only the hash —, and it does not come back in any read.
- The read by id is **inside the org**: a global token does not appear there, only through the discovery by hash.

### 12.8 Products and knowledge base

- **Visibility by category:** an agent with linked categories only sees the active products of them; an agent
  without a link sees every active product of the org. Inactive or archived stays out of the search, the tool and the
  answer, and keeps being listed and editable by the CLI/Console.
- **Knowledge:** the content has a cap of 1000 characters (the `CHECK` exists; the validation in the repository is
  for the error to say which field and how many characters arrived), and the read for the index returns **only an
  active item of an active group**.

### 12.9 Media published in Matrix (`matrix_asset()`)

- Writing the same media twice **does not duplicate**: the id is the id of the attachment and the second write
  changes nothing (the `txnId` of the send is derived from it).
- **Each step has its own timestamp:** `redacted_at` and `deleted_at` are written separately, and the queue only
  returns the row while one of the two is missing — repeating the pass does not repeat the call.
- **The failure wait belongs to the item**, not to the routine: `attempts` and `next_attempt_at` take the
  problematic item out of the front. No customer data: the `mxc`, the type and the short error code stay.

### 12.10 Actor offboarding (`actor_offboarding()`)

- **One transaction, one receipt.** `apply` inserts the `event_id` receipt, advances the actor state, removes the
  memberships, the pending invites and the push subscriptions, releases the owned channels and the assignments and
  records the audit and the events in a single write; any failure rolls the whole offboarding back.
- **The event id is the idempotency key.** A committed `event_id` answers the stored receipt without a second
  write; the same id with another actor, tenant or cutoff is a conflict, and so is a cutoff that does not advance
  the stored value. The stale check is what keeps a late event from removing a newer association.
- **The cutoff is checked where the identity is verified.** Every protected route, including the SSE endpoints,
  refuses a token whose `iat` is older than the actor cutoff; a token at or after the cutoff clears `inactive_at`
  on its first use, which is how a new external session allows the actor to be invited, listed and assigned again.
  An SSE stream already open is closed by the server on the next poll tick: `org_events` reads the cutoff of the
  connection's actor once per tick and ends the stream when the token's `iat` is behind the stored value, before
  delivering an event appended after the cut; the reconnect is refused with `401` by the same rule.
- **The writes of a removed actor wait for the new session.** Invite creation, department composition and
  assignment check `inactive_at` inside the same write transaction, next to the change, so the single writer
  serializes them with the offboarding itself.
- **The assignment release is audited as system.** The row keeps its status, department, summary and messages; only
  `assignee_id` and `assigned_at` are cleared, with one `assign` audit row (`actor_kind = 'system'`) and the two
  organization events per conversation.
- **The owned channels are released as system.** Each integration with `owner_actor_id = actor` clears the owner,
  rises its version, records one `integration.owner_released` audit row (`actor_kind = 'system'`) and one
  `integration.updated` organization event in the same transaction. The connection stays as it is (the number stays
  connected, with no provider call), and a replay writes no second audit or event.

### 12.11 Inbox (`org_events()`, `conversations().mark_read`, `internal_chat()` and `push_subscriptions()`)

- **One write, one event.** Every writer that changes a conversation publishes its `org_events` row inside the same
  transaction; a rollback removes the event with the change, so the feed never misses or duplicates a change.
  `seq` is the only cursor and never goes back.
- **The read marker is personal, monotonic and idempotent.** The pair (`conversation_id`, `actor_id`) has one row;
  an unchanged or older marker writes nothing and publishes no event, and `updated_at` changes only when the marker
  moves. The message named by `last_read_message_id` must belong to the conversation and the org, otherwise nothing
  is written. An empty body resolves to the newest message id, or records a null marker with the current time when
  the conversation has no message. A legacy marker with a null id counts as read up to its `updated_at`.
- **Unread is computed, never stored.** The count is the messages with no `author_id` or another `author_id` after
  the marker: by id for a message marker (UUID v7, chronological), or by `created_at` after `updated_at` for a
  legacy null marker.
- **The assignment is audited and published.** `assign_audited` refuses a closed conversation, writes
  `assignee_id`/`assigned_at`, rises the version, records the `assign` audit with the previous assignee and publishes
  both `conversation.updated` and `assignment.changed`.
- **Visibility is a query, not a client filter.** An operator reads only a conversation with no department, a
  department of their memberships or their own assignment; another actor gets "not found". The event feed repeats
  the rule in SQL.
- **Internal chat is not a customer conversation.** It is stored `closed`, uses a reserved archived agent, never
  writes an outbox item or a Case, and only a participant reads it. A participant change publishes
  `conversation.updated`; a message publishes `message.created` with the participant list.
- **The push subscription is an upsert by endpoint.** The unique key is (`org_id`, `endpoint`); repeating the
  registration updates the actor and the keys, and only the owner removes it. A delivery to an endpoint the push
  service says is gone removes the row.

## 13. Message replies (`message_replies`, migration 0046)

One row per message that quotes another. The external address of a message stays in `message_channel_refs`
(the reactions table); this table stores a snapshot of the address for linking and delivery, and the
send-time resolution reads `message_channel_refs` again.

| Columns | Rule |
|---|---|
| `org_id`, `message_id` | primary key: the replying message. The row is deleted with the message |
| `conversation_id` | conversation of the reply |
| `quoted_message_id` | the original, or null. Null when the original is outside this conversation or was deleted (`ON DELETE SET NULL`) |
| `integration_id`, `chat_key`, `quoted_external_id` | external address of the original; null in internal chats |
| `scope` | `conversation` (same conversation), `chat` (another conversation of the same contact) or `elsewhere` (another chat on the channel, or a status) |
| `author_kind`, `author_id`, `author_name` | author of the original: `contact`, `agent`, `member`, `account`, `participant` or `unknown` |
| `kind` | `text`, `image`, `video`, `gif`, `sticker`, `voice`, `audio`, `document`, `location`, `contact`, `poll` or `other` |
| `text` | quoted text or caption, trimmed and cut at 600 characters on a character boundary |
| `duration_ms`, `file_name`, `mime`, `protected` | duration (motion and audio kinds), file name, content type and the password-or-dangerous flag |
| `thumb_mime`, `thumb_data` | thumbnail in base64, at most 16 KiB decoded; only JPEG, PNG or WebP signatures are kept |
| `delivery` | `pending`, `sent` or `skipped` for outbound replies; null for received and internal ones |
| `created_at` | milliseconds since the epoch |

Indexes: `ix_message_replies_quoted` on (`org_id`, `quoted_message_id`) and `ix_message_replies_pending`
on (`org_id`, `integration_id`, `chat_key`, `quoted_external_id`), the second one driving the late link.

- **One quote per message, written atomically.** The primary key enforces it. Outbound, the message, the
  quote and the outbox item enter in one transaction; received, the quote is written in a `SAVEPOINT`
  after the message, so any failure there loses only the quote and the message (and its turn) still
  count. A malformed inbound quote never blocks reception.
- **The local record wins.** When the original is linked, author, kind and text come from the local
  message even when the channel sent different ones; the received text is kept only for the parts of a
  split assistant message, when it is contained in the local text. Unlinked quotes keep the
  channel-sent summary; `chat` and `elsewhere` scopes never expose an internal id.
- **Personal quotes omit the preview.** When the original belongs to a personal conversation
  (`personal_owner_id` set), or an unlinked quote arrives in a personal conversation, the stored text
  and thumbnail are omitted; an unlinked quote in a company conversation keeps the channel-sent
  summary, and a late link that resolves to a personal original clears the preview.
- **Late linking.** When the original later receives its external reference, pending quotes of the same
  integration and chat link once and publish `message.updated` with the message id only; a repeated
  write does not publish again. `elsewhere` quotes never link.
- **Idempotent resend.** The reply target takes part in the repetition comparison: the same client key
  with the same target returns the stored message; the same key with another target, or with none, is
  the usual idempotency conflict.
- **Not quoteable.** System and tool messages and messages whose send failed definitively are refused;
  a message still waiting in the outbox can be quoted.
- **Retention and backup.** Deleting the original nulls the link and keeps the summary; purging an
  attachment clears, in the same transaction, the thumbnails of the quotes that cite it. Backups carry
  the table; a backup from before migration 0046 imports normally.
- **Limits.** 600 characters of text and 16 KiB of thumbnail per quote, an oversize or wrong-signature
  thumbnail dropped on its own. Reading a page spends at most 1 MiB of base64 thumbnail data, newest
  messages first (`LIMIT_REPLY_PAGE_THUMBNAIL_BYTES`); beyond the budget the response carries
  `thumbnail: null` for that page. Logs record ids and outcomes, never the quoted text, name or phone.

## 14. Variable documents (`document_templates`, `flow_revision_documents`, `document_links`, migration 0047)

Migration `0047_document_templates` adds the tables of the variable documents and rebuilds `flow_effects` to accept
the effect kind `send_document`. Besides the three tables, it creates `ux_file_library_org_id`,
`ux_flow_revisions_org_id` and `ux_attachments_org_id` so the new tables can carry composite foreign keys by org.

| Table | Own columns |
|---|---|
| `document_templates` | Primary key `(org_id, file_id)`. `file_id` points to `file_library` of the same org (`ON DELETE CASCADE`, so deleting an unused file removes its field definitions). `version`, `status` (`ready`/`unsupported`), `reason` (`encrypted`/`damaged`/`not_pdf`/`too_many_pages`; null exactly when `ready`), `signed` (`0`/`1`), `pages_json`, `fields_json`, `updated_by`, `created_at`, `updated_at` |
| `flow_revision_documents` | Primary key `(org_id, revision_id, component_id)`. `revision_id` points to `flow_revisions` of the same org (`ON DELETE CASCADE`). `file_id`, `sha256`, `name` and `fields_json` are the frozen copy taken at publication. `ix_flow_revision_documents_file` on `(org_id, file_id)` |
| `document_links` | Primary key `(org_id, code_hash)`. `attachment_id` points to `attachments` of the same org (`ON DELETE CASCADE`); `created_at` and `expires_at` (`expires_at > created_at`). `ux_document_links_code_hash` resolves the public route and `ix_document_links_expires` serves the expiry purge |

- **Only the hash is stored.** `document_links` has no plaintext token column: the caller hashes the 256-bit code
  with SHA-256 and writes `code_hash`. `resolve(hash, now)` returns the link only while `expires_at > now`; missing,
  expired and revoked links answer the same.
- **Composite keys by org.** Every new table carries `org_id` and keys by org; the foreign keys to `file_library`,
  `flow_revisions` and `attachments` are composite, so the database refuses a row that points to another org.
- **The frozen copy survives the file.** `flow_revision_documents` has no foreign key on `file_id`: the row keeps
  the file id, hash, name and fields for the published revision even when the library file is later deleted after
  it stops being used. The repository checks that the file belongs to the org when the snapshot is saved.
- **Repositories.** `Store::document_templates()` saves a template with the expected version (`0` creates version 1;
  a stale version returns `VersionConflict` without writing), validates the JSON arrays and the `status`/`reason`
  coherence, and answers `usage(org, file)` with the distinct active published flows whose current revision freezes
  the file, together with the flows of running (`status = 'active'`) executions whose revision freezes it
  (`{flow_id, name}`), and the count of those running executions; `DocumentUsage::in_use()` is true when either list
  is non-empty. `Store::flow_documents()` writes and reads the
  snapshot per `(org, revision, component)` and refuses a repeated component in the same revision.
  `Store::document_links()` creates a link for an attachment of the org, resolves by hash only while valid, revokes
  by org and purges expired rows per org.
- **`flow_effects`.** The `kind` check now accepts `message_to_customer`, `notify_whatsapp`, `forward`,
  `sync_calendar`, `schedule_transition` and `send_document`; the state list, the `sent`/`sent_at` coherence, the
  foreign keys and the three indexes `ux_flow_effects_key`, `ix_flow_effects_queue` and `ix_flow_effects_org` stay
  unchanged. The queue accepts the new kind now; the engine creates it from DOC-VAR-06 onwards.
- **Backup and retention.** `document_templates` and `flow_revision_documents` join the org backup and the retention
  sweep in DOC-VAR-10; `document_links` stay out of the backup and their expired rows are purged.
