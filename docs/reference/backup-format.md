# POP Harness: single-file org backup

Exports a whole org to **one file** and rebuilds that org from it on another instance.
It is the basis of the Console's "export/import org" (HR-48): the screen will call the same logic.

## Commands

```
poph --offline backup export <org> --out <file> [--with-conversations] [--overwrite] [--json]
poph --offline backup import <file> [--org <destination>] [--overwrite] [--json]
```

- `<org>` is an id (UUID v7) or a slug. Both commands run **directly on the database** and require `--offline`
  (like `org`, `file` and `kb`): run them with the server stopped.
- `--with-conversations` includes conversations, messages, attachments, turns, both queues (`inbox`/`outbox`) and
  the carts. Without the flag, the file carries only the configuration, the knowledge base, the catalog and the
  library.
- `export` **does not overwrite** an existing file without `--overwrite`. The file is written to a temporary
  file next to it and renamed at the end: an error in the middle does not leave a half-finished backup.
- `import --org <destination>` writes inside an **already existing** org (id or slug), keeping that org's name and
  configuration. Without `--org`, the source org from the file is used — created if it does not exist.
- `import` **refuses by default** when it would update a row that already exists in the destination: it says how
  many rows, in which tables, and up to five examples (`table: slug`), writes nothing and exits with code `1`.
  `--overwrite` authorizes it (the `--overwrite` of `export` is a different thing: there it is the output
  file). A clean destination goes in without the flag.
- Output: `0` when finished (including with the pending-index warning); `1` on error; `2` is incorrect command-line
  usage. `--json` has `version_report: 1`.

## File format

JSON, with whatever extension the operator wants (suggestion: `.json`). Structure:

| Field | What it is |
|---|---|
| `format` | `"poph-backup-org"` — checked on import |
| `format_version` | `2` — version 1 remains importable; an unknown version is refused with a clear message |
| `exported_at` | instant of the export (ms since the Unix epoch) |
| `source_org` | `{id, slug, name}` of the org the file came from |
| `with_conversations` | whether the history was included |
| `org` | the full row of the `orgs` table |
| `tables` | table → list of rows (objects column → value) |
| `blobs` | list of `{sha256, content_base64}` — one per content, deduplicated by sha256 |

### What goes in

| Table | Always |
|---|---|
| `product_categories`, `departments`, `products` | yes |
| `agents`, `agent_instructions`, `agent_product_categories` | yes |
| `knowledge_groups`, `knowledge_items`, `agent_knowledge_groups` | yes |
| `file_library` (+ blob bytes) | yes |
| `document_templates` (variable-data fields of a library PDF) | yes |
| `integrations` (without the secret) | yes |
| `flows`, `flow_revisions` (source and IR), `agent_flows` | yes |
| `flow_revision_documents` (document frozen at publication) | yes |
| `conversations`, `messages`, `attachments` (+ blob bytes), `turns`, `inbox`, `outbox`, `carts`, `cart_items` | only with `--with-conversations` |
| `message_channel_refs`, `message_replies` | only with `--with-conversations` |
| `cases`, `case_events`, `flow_executions`, `flow_execution_steps`, `flow_effects` | only with `--with-conversations` |
| `org_contacts`, `org_contact_origins`, `channel_contacts` (in this order) | only with `--with-conversations` |
| `channel_contact_sync` (only the durable marks: `paused`, `ignore_before`) | yes, when such a row exists |

Published revisions keep their numbers and are immutable on import, including when overwriting is authorized.
Version 1 backups with conversations are imported with a Case created for each conversation.

**Customer name (`conversations.client_name`, MX-32).** The column travels with `conversations` and goes in under the
same `--with-conversations`, like `external_peer`: it is personal data of the customer, and the handling is the same.
A backup made before migration `0008` does not have the column; the import accepts that file and leaves the name
empty in the conversations.

**Send id (`outbox.external_message_id`, MX-40).** Travels with `outbox` under `--with-conversations`, like the rest of
the queue. It is not customer data: it is the id the channel gave the sent message. A backup made before migration
`0011` does not have the column; the import accepts the file and leaves the id empty, with no effect on the rest of
the queue (the item stays `sent`).

**Contacts and saved names (migration `0045`).** The three contact tables travel under the same
`--with-conversations` option as the customer history, including each contact's saved (address-book) name and its
date (`address_book_name_at`): without the option the file carries no contacts, and the Console backup screen says
so. `channel_contact_sync` always travels, but only with its two durable marks and only when a row has one; the
transient sync state is rebuilt. A file without the contact tables (an older backup) still imports; a file with them
does not import into an older version.

Unlike pictures, a saved name is **not** a rebuildable cache: the avatar cache (`contact_avatars`) is excluded
because the next view re-requests it from the integration, but no search recreates a saved name (see
[`contacts.md`](../concepts/contacts.md)). That is why the name travels in the file while the picture does not.

**Personal lines and personal conversations in API files.** A backup downloaded through the Console or the admin
API excludes the contacts of personal-line channels (channels owned by a member) and records
`personal_contacts_omitted` with the count at the top level of the document; the Console backup screen warns about
it. The administrator who downloads the file otherwise would see, inside it, an address book that the contact
privacy rules hide from every screen. With conversations included, the same file omits the personal conversations
(`conversations.personal_owner_id IS NOT NULL`) and every row that belongs to them — messages, attachments and
their blobs, turns, outbox items, message references, replies, reactions, carts, cases, case events, flow
executions, effects and the site and adapter rows — and records `personal_conversations_omitted` with the number
of conversations left out. A server-side export (`poph --offline backup export`, or a copy of the database) includes
both the personal-line contacts and the personal conversations, because whoever operates the server already has
database access. Restoring from an API file therefore loses the personal-line saved names and the personal
conversations: the line owner re-reads the saved names by pairing again with the QR code.

**After the restore.** A restored channel appears as never synced, unless it was `paused` (the pause survives, even
without conversations). Its first search only adds and updates: it never deletes a restored contact and never
replaces a saved name, with or without a known line number and even while disconnected. Importing over existing data
recognizes contacts by channel and key (and org contacts by identity), keeps the destination ids, and between two
saved names the most recent `address_book_name_at` wins; a missing saved name in the file never erases one already
stored, and an import never removes a pause.

**Message replies (`message_replies`, migration `0046`).** Travels under `--with-conversations` with the rest of the
message history: the quoted reference, scope, author, summary, delivery state and thumbnail (base64) are exported
and imported row by row, keyed by `(org_id, message_id)`. Import validates both message ids against the target
organization and conversation, rejects inconsistent scope and quoted target, and enforces the text and thumbnail
limits. A backup made before migration `0046` does not have the table; the import accepts the file and leaves the
messages without replies, and every imported message keeps its data. A file from a newer version that carries the
table is accepted once the column names match the schema.

**Variable documents (migration `0047`).** `document_templates` and `flow_revision_documents` always travel — even
without `--with-conversations` — because the first carries the fields marked on a library PDF (version, pages, fields,
author and dates) and the second is the copy frozen into each published revision (file, hash, name and fields), so a
published flow keeps sending the same document after a restore. Both are keyed by their composite primary keys
(`file_id`, and `revision_id` + `component_id`), and the revision rows import after `flow_revisions`. A backup made
before migration `0047` does not have the tables; the import accepts the file and leaves the org without templates and
without frozen revision documents, and every other row keeps its data. A file from a newer version that carries the
tables is accepted once the column names match the schema. `document_links` never travels (see below).

### What does **not** go in

- **`admin_tokens`**: credential. The token is created again with `poph token`.
- **`document_links`**: public access links to a sent document. They are short-lived bearer codes (only the hash of
  the code is stored), each valid for a few days, so restoring one would resurrect access that was about to expire.
  After a restore the org simply issues new links; the documents themselves travel in `file_library`, `attachments`
  and `flow_revision_documents`.
- **`audit_log`**: infrastructure history, not part of the org's state.
- **`integrations.secrets_enc`**: the encrypted secret. Neither in plain text nor encrypted (see below).
- **`blob_path`**: internal path (`<org>/<sha256>`). The file keeps `sha256` and the bytes; the path is recalculated
  for the destination org on import.
- **Matrix module tables (`matrix_orgs`, `matrix_rooms`, `matrix_spaces`, `matrix_state`, `matrix_failures`,
  `matrix_failure_notices`)**: they **do not** travel in the backup. The room belongs to the environment's Synapse, and
  a `room_id` copied to another installation would point to a room that does not exist there (or, worse, to one
  from another environment). On the destination instance the module starts turned off and, when the org turns it
  on, it creates the rooms again from the conversations that exist. The same applies to import: a file never
  carries these tables, and their schema is not touched.
- **Contact avatar cache (`contact_avatars` and the `<data>/avatars` folder)**: the pictures are a rebuildable cache
  and **do not** travel in the backup or in the export. The integration travels with its configuration (including
  the mirrored `phone`), never with an image or a CDN URL; after an import the cache is empty and the next
  list/detail view requests the pictures again from Evolution. Import never deletes or overwrites avatar files, and
  the backup file contains no contact picture, hash or size.

## Secret

From the integration secret, the file carries only:

- `has_secret: true` — a secret was saved;
- `secrets_fields: ["token"]` — the **names** of the fields filled in, when the process's encryption key
  (`POPH_CIPHER_KEY`) can open the blob. Without the key (or with a different key from the one that saved it), the
  value is `null`: only the mark remains.

The value is never written, in any form. On import, the integration comes in with **empty** secrets and the report
says how many must be typed again (Integrations tab of the Console). Re-importing the same file **does not erase**
a secret that was typed in after the first import.

On export, prove that the value did not leave with a `grep` for the real secret in the file (the CI test does this
with an org that has an encrypted secret saved).

## Import

- **Atomic**: all rows go in one transaction of the writer. An error at any point undoes everything — no half-done
  state is left. The blobs are written first (they are content-addressed: writing the same hash again changes
  nothing); if the database refuses, they stay orphaned and retention removes them later.
- **Finds by the table key**: each row is looked up by `id` (or by the columns of the composite primary key). A row
  that does not exist is inserted (`inserted`); a row that already exists is **updated** (`updated`) with the
  value from the file — and that is why the update needs explicit authorization (below). Importing the same file
  twice, with `--overwrite`, leaves the same state, without duplicating anything.
- **Update requires authorization (HR-48e-3)**: without `--overwrite`, the import checks before writing (read-only)
  and, if any row in the file already exists in the destination, **refuses**: it shows the total, the tables and up
  to five examples, and writes nothing. Re-importing an old file into the same org would revert what changed after
  it (agent version, instructions, Jev) — this is the case the refusal protects against. In a destination org
  (`--org`), the org's own row is not counted: it is not touched.
- **Does not delete**: what exists in the destination and is not in the file stays as it is. To rebuild exactly,
  import into a clean instance.
- **Ids preserved**: agents, products, conversations, messages and turns keep their ids, versions and timestamps.
  This is what keeps conversation → agent, message → turn and attachment → message linked.
- **Natural key conflict**: if the destination already has an agent/product with the same **slug** (or
  category/department/group with the same name, or the org with the same slug), with a **different id**, the import
  is refused by the store with the list of what conflicted, even with `--overwrite`. The CLI gives the
  natural-key diagnostic priority over the existing-row diagnostic. The database transaction commits no rows on
  that failure. Blobs written before the transaction follow the retention rule above. Re-importing the same ids
  counts as an update.
- **Unknown column**: if the file carries a column this version of the schema does not have, the import is refused
  with the table and column name (a file from a newer version).
- **Old file**: a file generated before the `origin` column (migration `0003`) does not carry `origin` or
  `author_name`, and can still be imported. Messages come in as `agent`, without an author.

### Blobs

The content of each library file and each attachment goes into the file in base64, with its sha256. On import the
sha256 is checked before writing (a changed or truncated file is refused), the blob is written by `poph-files` into
the folder of the **destination org**, and the rows' `blob_path` is recalculated.

## Re-indexing

After importing, the org's knowledge base and catalog are re-indexed without a manual step (`synchronise_org` of
each), so `poph kb search` and the `buscar_produto` tool already work.

- Without the embedding model installed (`poph model install`), the import **ends with a warning** and the index
  stays pending: run `poph kb reindex` and `poph product reindex` when the model is available. Nothing is saved as a
  silent empty index.
- The report carries `index.knowledge_base` and `index.products` with agents/chunks; the warning, if any, goes
  in `notice` (and in the default error output, in text mode).

## Validation and errors

| Situation | Response |
|---|---|
| truncated file or one that is not JSON | `the file … is not a POP Harness backup (invalid JSON: …)` |
| different `format` | "this file is not a POP Harness backup" |
| unknown `format_version` | "unknown format version: N; this installation understands M" |
| blob whose content does not match the sha256 | "the content of a backup file does not match the recorded sha256" |
| column outside the schema | "the file carries column `x` in `table`, which does not exist in this version of the schema (file from a newer version?)" |
| natural key repeated with another id | list of conflicts, and nothing is written (not even with `--overwrite`) |
| rows that already exist in the destination, without `--overwrite` | total, tables and up to 5 examples, and nothing is written |
| blob missing from disk on export | error with the file name and the sha256 (no path) |

(The CLI messages above are the text the operator sees, phrased in plain English.)

## Limits

- **No compression**: the file is JSON with the blobs in base64 (~4/3 of the byte size). A 16 MB file becomes ~21 MB
  in the backup. Through the API, the body limit is 64 MB.
- **Whole file in memory**: export and import load the file and the blobs into memory. For orgs with many large
  files this weighs on memory; there is no sending in pieces.
- **No secret**: the integration comes back without a credential; whoever imported has to type the secret again.
  Rotating `POPH_CIPHER_KEY` before exporting only removes the field names (`null`), never the value.
- **History**: `--with-conversations` carries the whole live history of the org (retention already deletes what is expired
  first, if it is configured).
- **Concurrency**: this is an offline command. With the server writing at the same time, the snapshot may not reflect
  the last instant of each table (the read uses a single connection, but does not lock the server). Run it with the
  server stopped.
- **Import into an org that already has data**: re-importing the same file updates **only** if it comes with
  `--overwrite` (without it, it refuses with the list of what would be overwritten); a different file with the
  same slugs and another id is always refused. There is no "merge" mode.
- **HTTP**: the same two operations exist in the administrative API (`GET …/backup` and `POST …/backup/import`, with
  `?overwrite=true` to authorize the update) — see `docs/reference/api.md`. The Console uses these routes, not the CLI.
