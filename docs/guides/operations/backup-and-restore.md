# Runbook 3 — Back up and restore an org

**When to use:** before changing a large org, to move an org to another installation, or to rebuild an org on a
new installation.

## What the file contains

| Always included | Included only with `--with-conversations` | Never included |
|---|---|---|
| Org configuration, products, categories, departments | Conversations, messages and attachments (with the bytes) | Administration tokens (they are created again) |
| Agents and instructions | Turns (the "why" behind each reply) | Audit trail (`audit_log`) |
| Knowledge base | Both queues (inbound and outbound) | Integration secret, not even encrypted (only the mark that it existed goes) |
| File library (with the bytes) | Quote carts | Internal path of the files |
| Integrations (without the secret) | Channel and org contacts, with their saved names | |
| Channel-contact sync marks (paused, line-change cutoff; only when present) | | |

Format: JSON with `format: "poph-backup-org"` and `format_version: 1`. A version the installation does not know is
refused.

## Export with the CLI (server stopped)

```bash
cd pop-harness
./target/debug/poph --config /tmp/hr58b-run/a/poph.toml --offline backup export clinica-prova --out /tmp/hr58b-run/backup-clinica.json
```

- `clinica-prova` is the org's slug or id.
- `--with-conversations` includes the history. Without it, the file has no conversations.
- It does not overwrite an existing file. To replace one, use `--overwrite`.
- `--json` gives stable output for scripts.

Output from the verification:

```
Org exported to /tmp/hr58b-run/backup-clinica.json (2 KB).
  agents: 1
Blobs in the file: 0 (one per sha256; the path is recalculated on import).
Conversations were not included (use --with-conversations to take them).
```

(The program prints these messages in English.)

Check that nothing unwanted came out:

```bash
grep -c blob_path /tmp/hr58b-run/backup-clinica.json
grep -c secrets_enc /tmp/hr58b-run/backup-clinica.json
```

Expected: `0` and `0`. In the verification both returned `0` for both files (with and without conversations).

## Restore with the CLI (clean installation)

```bash
cd pop-harness
./target/debug/poph --config /tmp/hr58b-run/b/poph.toml --offline backup import /tmp/hr58b-run/backup-clinica.json
```

- If the installation does not have the org, the import creates it with the same id and name.
- With `--org <slug-or-id>` the import writes into an org that already exists.
- Running it again with the same file, into an org that already has those rows, is **refused** without
  `--overwrite`: the output says how many rows would be updated, in which tables, with up to 5 examples, and nothing
  is written. With `--overwrite`, the import goes ahead and the report shows `inserted` (inserted) and
  `updated` (updated).

Output from the verification on the clean installation: `Org ... created.` ("org created"), `agents: 1 inserted`
("1 inserted"), and the warning that the index is pending (without the embedding model, the knowledge base and the
products have no index until you run the commands below).

## Through the API (same as the CLI)

- Export: `GET /admin/v1/orgs/{org}/backup` (without conversations) or `GET /admin/v1/orgs/{org}/backup?with_conversations=true`.
  Response `200`, `content-type: application/json`, `content-disposition: attachment` with a name like
  `clinica-prova-backup-20261121-1639.json`, and `x-content-type-options: nosniff`.
- Import: `POST /admin/v1/orgs/{org}/backup/import`, with the **text of the file** as the body, in
  `Content-Type: application/json`. It is not multipart. Limit of 64 MB; above that the response is `413`.
- Without `?overwrite=true`, if the import would update rows that already exist in the org, the response is `409`
  with `code: "import_overwrites"`, `details.tables` (table → rows), `details.lines` and
  `details.examples` (up to 5). Nothing is written. With `?overwrite=true`, the import goes ahead.

Example:

```bash
TOKEN=$(cat <file where you stored the admin token>)
curl -s -H "Authorization: Bearer $TOKEN" -H "Content-Type: application/json" \
  --data-binary @/tmp/hr58b-run/backup-clinica.json \
  http://127.0.0.1:18961/admin/v1/orgs/<id-of-org>/backup/import
```

In the refusal test: importing the file into the same org without authorization returned `409` with
`import_overwrites` and nothing changed; with `?overwrite=true`, it returned `200` and the agent went back to
the name in the file. Importing the same file into another org on the same installation returned `409` with the list
of the conflict and the sentence saying nothing was written. The full error codes are in `docs/reference/api.md`.

## Contacts in the backup

Contacts travel only with conversations: use `--with-conversations` (CLI) or
`?with_conversations=true` (API, the Console's "Include conversations" option) or the file carries no contact
lists at all. The two durable sync marks (a paused channel and a line-change cutoff) travel even without
conversations. The full rules are in [`backup-format.md`](../../reference/backup-format.md) and
[`contacts.md`](../../concepts/contacts.md); the operational points:

- **Saved names travel; pictures do not.** The name a user saved in their address book is stored in the file
  because no later search can recreate it. Contact pictures are a cache like avatars: they are never in the file
  and are re-requested from the integration on the next view after a restore.
- **API/Console files exclude personal lines.** A file downloaded through the Console or the API leaves out the
  contacts of member-owned (personal) lines and records `personal_contacts_omitted` with the count, so an
  administrator cannot read in a file what the screens hide. A file made on the server (`--offline` CLI export, or
  a database copy) includes them. Restoring from an API file therefore loses the personal-line saved names: the
  line owner pairs again with the QR code to read that address book back.
- **First search after a restore is additive.** A restored channel shows as never synced (unless it was paused,
  which survives even a no-conversations file) and its first search only adds and updates contacts — it never
  deletes a restored contact and never replaces a saved name, whatever the line number situation.
- **When the QR code is needed again:** after restoring from an API file (personal lines, above); after a line
  changes number or owner (the old address book is deliberately dropped and only a fresh pairing reads the new
  one); and whenever the Console says many contacts have no saved name on an already-connected channel. A normal
  restore from a server-side file with conversations needs no re-pairing for contacts: check the Contacts screen
  after starting the server instead.

## What to check afterwards

- List the orgs and agents on the target installation and compare them with the source.
- If the report says the index is pending, install the model (`poph model install`, needs internet) and run, with the
  server stopped:
  `./target/debug/poph --config /tmp/hr58b-run/b/poph.toml --org clinica-prova --offline kb reindex` and
  `./target/debug/poph --config /tmp/hr58b-run/b/poph.toml --org clinica-prova --offline product reindex`
  (change the `poph.toml` path and the slug to match your installation).
  In the verification, without the model, `kb reindex` only warned that the model was not installed. Reindexing
  with the model present is **not verified** here.
- Integrations come back without the secret. Type the secret again in the Integrations tab of the Console. **Not
  verified** in this run; the rule is covered by the repository's tests.

## If it fails

- Cut-off file or one that is not JSON: the import refuses with "is not a POP Harness backup" ("not a POP Harness
  backup"). Nothing is written (confirmed). Copy the file again.
- Unknown format version: the message says which version the installation understands (confirmed with version `99`).
  Use an installation with the version that exported the file.
- Conflict: "the file id already exists on this instance in another org" ("the file's id already exists on this instance
  in another org"). Nothing is written (confirmed).

## What not to do

- **Do not authorize the overwrite (`--overwrite` or `?overwrite=true`) to undo a change.** Without the
  authorization, the import is refused and shows what would be updated. With it, the rows go back to the file's content:
  in the verification, an agent that was on version 2 (with the Jev configuration changed) went back to version 1
  and lost the change made after the file was created. Read the refusal list before authorizing. To go back in time,
  restore onto a clean installation.
- **Do not import the same file into two orgs on the same installation.** It returns `409`, because the ids in the
  file already exist. Restoring onto a clean installation works. This is a known limit, already recorded in the
  backup deliverables.
- Do not export or import with the server running (see the general rules).
- Treat the file as customer data: with `--with-conversations` it carries messages and attachments.
