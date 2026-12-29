# POP Harness: history retention

Deletes history that is older than each org's retention period. Default: 30 days (PRD §7.4). `0` = never delete.

## Commands

```
poph retention run [--dry-run] [--json]     # all orgs
poph --org <slug|id> retention run [...]    # one org only
poph retention show [--json]                # retention days for each org
poph --org <slug|id> retention show         # one org only
```

- The CLI loads the instance configuration and applies pending database migrations when it opens the store.
- `run` deletes. `run --dry-run` shows what would be removed, leaves history and files in place, and
  records the simulated sweep in the audit log.
- The period comes from `retention.days` in `orgs.config_json`. Without that key, the instance setting `retention.days` applies (default 30).
- An invalid value (negative, text, decimal, above 36,500) is an error. The whole org is skipped, and the message says "Nothing was deleted in this org". No org is ever deleted "by default".
- Output: `0` when no org had an error; `1` when any org did; `2` is incorrect usage.
- `--json` has `version_report: 1`. In `run`, the field `database.ids_conversations` lists the affected conversations (what the dry run shows so you can check before deleting).

## What gets removed (only what is expired, in the org being swept)

| Table | Criteria |
|---|---|
| `messages` (and their `attachments`) | `created_at` earlier than the cutoff, even if the conversation is open |
| `outbox` | `state = 'sent'` and sent before the cutoff |
| `inbox` | `processed_at` filled in and earlier than the cutoff |
| `turns` | `state` other than `running`, finished before the cutoff, with no unsent output and no message pointing to it |
| `conversations` | created before the cutoff and **empty**: no messages, turns, output or cart |
| `document_links` | `expires_at` reached at sweep time (its own expiry, independent of the cutoff) |
| blobs in `<blobs>/<org>/` | sha256 with no live attachment or library file and not cited by an active published revision or a running execution (see below); abandoned `.tmp` files |

A conversation is only removed after the cutoff has deleted its messages. A conversation created before the
cutoff that has a recent message stays in full.

Transcription is part of the message: `transcription_text` and its language, model and cost columns are
deleted with the expired message and its attachments, and the underlying blob is swept like any other
unreferenced blob. Pending (`media_state = "pending"`) attachments have no blob yet and are ignored by the
blob sweep and by backup until they become `ready` or `failed`.

## What is never removed

Knowledge base (groups and items), products and categories, the agent's file library, orgs, agents,
instructions, integrations, tokens, departments, cart and `audit_log`. Channel and org contacts
(`channel_contacts`, `org_contacts`, `org_contact_origins`, migration `0045`) are never removed by retention
either: they are the address book the org works from, and a saved name cannot be rebuilt after deletion (see
[Contacts](contacts.md)). Contacts leave only with their channel, with the org, or through the deliberate
`poph contacts purge` command.

Flows and Cases (FX-34) are not removed either:

- **Cases** (`cases`): the Case is the record of the attendance and outlives the conversation (PRD L12). If the
  sweep deletes the conversation, the Case stays and loses only its link: `conversation_id` becomes null
  (`ON DELETE SET NULL`). Its `status` does not change; closing the Case is the end of the attendance, not the
  retention.
- **Executions, steps, events and effects** (`flow_executions`, `flow_execution_steps`, `case_events`,
  `flow_effects`): what happened in the attendance. All stay, including those of a Case whose conversation has
  already been removed.
- **Flows, published revisions and agent permissions** (`flows`, `flow_revisions`, `agent_flows`): a published
  revision is immutable and only leaves with the whole flow (deletion with `force`) or with the org.
- **Variable-document PDFs cited by a revision** (`flow_revision_documents`, migration `0047`): the frozen hash stays
  referenced while the revision is the current revision of an active flow, or while a `flow_executions` row on that
  revision is still active. The sweep therefore never removes the blob of a document a live flow can still send, even
  when the expired attachment that carried a copy is deleted. Once the flow is inactive or superseded and no execution
  is running on the revision, the hash stops being referenced and the blob is collected like any other orphan. The
  library row and its template (`file_library`, `document_templates`) are never removed by retention, as above.
- **Unexpired document links** (`document_links`): a link whose validity has not been reached survives the sweep,
  whatever the cutoff; only links at or past `expires_at` are deleted.

There is no retention for Cases: while the product decision does not change, a Case does not expire.

Pending items are never deleted: unprocessed inbox entries, output in `pending`, `sending` or `failed`, and
a turn in `running`.

## How it works internally

- The clock is passed in as a parameter (`Options::now_ms`). Tests simulate the future without sleeping.
- The deletion rule lives in `poph-store` (repository `retention()`). The `poph-retention` crate decides the
  cutoff, reads the config and gathers the files.
- Order per org: read the retention → delete in the database (one transaction per org) → list the blobs with no
  owner → delete the blobs → write the audit entry.
- If the database fails, no file is deleted.
- With `--dry-run`, the database runs the same calculations inside a savepoint and rolls back at the end. The
  counts match the real run.
- Blobs: only a file whose name has 64 lowercase hexadecimal characters (the sha256) or ends in `.tmp` is
  considered. Folders and symbolic links are never considered. A file modified in the last hour is kept (fixed
  grace period), so a blob that another request just wrote and has not yet registered is not deleted. A missing
  blob folder for an org simply has no orphans.
- A failure in one org does not stop the others: `run` without `--org` keeps going and reports each org.
- Audit: one `audit_log` row per org swept, with `action = retention`. The actor kind is `cli` (command line) or
  `system`. It holds the counts (`mensagens`,
  `attachments`, `turnos`, `inbox`, `outbox`, `conversas`, `arquivos_sem_dono`, `arquivos_apagados`), the cutoff and
  `simulacao` (`true` in a dry run). No row is written for a skipped org.

## Contact avatars and the cache

The contact avatar cache is outside the history retention. Its rows (`contact_avatars`, migration `0038`) and its
files (`<data>/avatars/<org>/<sha256>`) are not in the retention tables or the blob sweep: deleting expired history
never deletes a contact picture and evicting an avatar never deletes an attachment blob (the folders are separate;
the attachment blob store is unchanged).

The avatar cache has its own cleanup, documented in the
[Evolution guide](../guides/whatsapp-evolution.md#contact-and-account-avatars) and [`data.md`](../reference/data.md):

- **Hourly sweep** (started by `poph serve` with the refresh worker): removes entries of integrations that no longer
  exist, entries whose key has no WhatsApp conversation and no matching channel contact (existing contacts keep their
  picture without a conversation), entries seven days past hard expiry, and files in the avatar
  folder that no entry references after a one-hour grace period. Deleting an integration or an organization cascades
  its rows.
- **`poph avatars purge [--org <id|slug>] [--integration <id>] [--apply]`**: removes cached entries and files for the
  selected organizations and, optionally, one integration. The default is a dry run that only prints the counts
  (`entries`, `files`); `--apply` deletes them. It works directly on the database with the server stopped or idle,
  like the other offline commands. After a purge, the next list/detail view requests the picture again, so an owner
  can refresh a changed WhatsApp picture before the 20-day hard expiry.
- **Backup**: `contact_avatars` and the avatar folder are not exported and not imported; see
  [`backup-format.md`](../reference/backup-format.md). The cache is rebuilt on demand after a restore from the
  Evolution data.
- **Files**: one content-addressed file per stored image; files are `0600` and folders `0700`. Quota eviction
  deletes the oldest least-recently-requested entries and only the hashes no other entry references.

## Known limits

- **Sweep without a date index.** The query for expired messages reads the whole table of the org. It shows up
  with a lot of history (millions of messages). Medium severity; measure it in the load test.
- **Empty-conversation check without an index on `outbox(conversation_id)`.** Same cause; with many candidate
  conversations the sweep becomes slow. Medium severity; fix with an index in a future migration.
- **Audit written after the files.** If the audit row fails after the blobs have been removed, the report marks an
  error, but the files are already gone. The next sweep does not repeat the database deletion. Low severity.
- **Crash in the middle of blob removal.** What is left becomes orphaned and is removed in the next sweep. No live
  data is lost. Low severity.
- **Fixed 1-hour grace period**, not configurable. Low severity.
- **Does not run by itself.** The worker in `poph serve` and the scheduling are left for the integration; today it
  only runs through `poph retention run`. Run it with the server stopped or without load, as with `poph migrate`.
- **A message deleted in an open conversation does not come back.** This is the retention rule, not a defect.

## Dependencies and why

- `rusqlite` (dev-dependency only): the tests seed data that the repository does not create yet (attachments,
  library, knowledge base, products) directly in the test `harness.db`. It is not used by the crate itself.

## Tests

- `tests/database.rs` runs the sweep against the real database: a `Store` in a temporary folder, with the clock
  injected. The expired and recent data for each case is seeded directly in `harness.db`.
- `tests/execution.rs` runs the sweep against an in-memory fake of the warehouse, with real files in a temporary
  folder per org. Those tests cover the order of the deletion, the orphans, the invalid config and the failure
  paths.
