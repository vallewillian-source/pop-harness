# Variable documents: fill a PDF from flow data

A PDF in an agent's file library can carry **variable data** fields: marked areas that a flow fills with
what it collected, a fixed value, or nothing, and sends to the customer in the same conversation. The
typical use is a proposal or a pre-contract that leaves the Harness with the customer's name, a date and a
marked acceptance box already filled.

Three parts do the work:

1. **Variable data** on the PDF, in the agent's Files tab — the field areas, names and types.
2. The **Send document** element in a flow — which PDF, and where each field's value comes from.
3. The **system delivery** — after the assistant's reply, the Harness fills a copy of the PDF in an isolated
   process and sends the file, or a public link when the channel cannot take files.

The POP Flow editor draws the element on the canvas, but it is optional: the same element exists in the flow
language, the CLI and the API, and the Harness works end to end without POP Flow. This guide follows that
path.

## 1. Mark fields on a PDF

Open the agent in the Console, go to **Files**, and upload the PDF (the library accepts PDFs up to 16 MB and
keeps the original). The **Variable data** action appears only on PDFs. Readers open the editor in view
mode; saving requires write access.

In the editor:

- Pick **Text** or **Boolean mark**, then drag a rectangle on the page. A boolean field becomes an **X** in
  the box, or stays empty. You can move, resize, rename, change the type and delete fields by mouse or
  keyboard only; undo/redo is in the toolbar.
- Give each field a name (1 to 80 characters, unique in the document ignoring case). The name is the label;
  a stable key is generated from the field's name on the first save and never changes after that, so
  renaming a field does not break flows that already map it. A field already saved with an older key keeps
  that key, and new fields created before the first save take keys from their final names.
- **Preview** fills the document on the server with sample values — the same PDF the customer receives —
  using the fields and sample values as they are in the editor, even before saving. Text that does not fit
  is reported by field name.
- **Save** stores the fields with a version. If someone saved first, your edits stay on screen and a
  **Reload** button offers the newer version instead of overwriting it.

Limits and refusals:

- At most **100 fields** per document, on at most **200 pages**.
- Field areas are fractions of the displayed page, so the zoom and page rotation do not move them.
- A PDF with a password — or any encryption — is refused with an explanation ("send a version without a
  password"), like the library reader already refuses it. Damaged files and files that are not PDFs are
  refused the same way.
- A digitally signed PDF can be marked, with a warning: filling it invalidates the signature.

The storage and API contract behind this screen is in [Files](../concepts/files.md) and the
["Variable document fields"](../reference/api.md) section of the API reference.

## 2. Add the Send document element

In the flow script (or on the POP Flow canvas), the element has one input and one output — it accepts
several incoming connections and goes to a step, a decision, another component or an end. It cannot be the
flow start, and it counts toward the 60 elements of a flow. An optional `message` goes with the file.

```text
send_document(
    id = "send_proposal",
    name = "Send proposal",
    document = "<file id>",
    message = "Here is your proposal.",
    values = [
        document_value("name", source = "collect.name"),
        document_value("acceptance", source = "collect.acceptance", equals = "yes"),
        document_value("validity", fixed = "30 days"),
        document_value("notes", blank = True),
    ],
    goes_to = end("completed", result = "Proposal sent"),
)
```

Every field of the document needs an explicit choice:

- **Collected information** — a value recorded by an earlier step (`collect.name`). For a boolean field, a
  yes/no answer marks the box; for an option answer, use `equals = "yes"` to mark it only when the answer
  equals that option.
- **Fixed value** — literal text (`fixed = "30 days"`), or `fixed = True`/`False` to mark a boolean.
- **Leave blank** — the field stays empty (`blank = True`).

Collected values are converted for text fields: text and options as collected, yes/no as the locale's
yes/no word, dates in the locale's format, numbers with the locale's decimal separator and no thousands
separator (so a CPF or a phone number is never regrouped). A value that is absent at run time stays blank.

What counts as available at the element is computed over **all** paths that reach it, and only an answer
required by the exit of its step counts as guaranteed:

| Situation | Result |
|---|---|
| Collected on every path | OK |
| Collected on some path, or optional | Warning `FLX66`: may come out blank |
| Never collected before the element, or unknown source | Publication blocked (`FLX33`) |
| Incompatible type, or an attachment as source | Publication blocked (`FLX34`) |
| No document chosen | Publication blocked (`FLX30`) |
| Document missing from the org, not a PDF, or unreadable | Publication blocked (`FLX31`) |
| Field without a choice, or field that no longer exists | Publication blocked (`FLX32`) |
| Cycle back to the same point without a step, or element as start | Publication blocked (`FLX35`) |

The full contract of the element is §"Components" in [Flow language](../reference/flow-language.md).

## 3. Publish: the document is frozen

Publishing copies the PDF hash, name and fields into the revision, in the same transaction. From then on,
editing the fields in the Files tab does **not** change the live flow — the editor warns "used in N flows;
publish them again to apply the change" — and deleting a PDF used by an active flow or a running execution
is refused with the list of flows (`document_in_use`). Republishing applies the new fields.

The CLI applies the same validation and freeze, without the POP Flow editor:

```bash
poph --org <org id or slug> flow publish proposal.star
poph --org <org id or slug> flow release <agent id or slug> --flow proposal_document
```

## 4. Delivery: file, or link

The assistant model never fills or sends the document. When the flow crosses the element, the engine
records a `send_document` effect with the values; the delivery loop waits for the assistant's reply of that
turn to finish, fills a copy in the isolated `poph-extractor`, and sends it through the conversation. The
prompt tells the assistant that the system will send the document, so it neither promises a different file
nor claims it cannot send one. The flow itself advances without waiting: a delivery failure never traps the
customer, and the reason appears in the execution history.

Filling rules of note:

- The **original PDF is never changed**; each send fills a fresh copy. Text starts at 12 pt, wraps by word
  and shrinks to 6 pt. **Text that still does not fit is not truncated**: the document is not sent and the
  failure names the field (`text_does_not_fit`).
- The same content is **not sent twice in the same execution**; if the customer corrects a value and the
  flow crosses the element again, a new document goes out. Recording is transactional and keyed by the
  effect, so retrying after a crash does not duplicate the message, the attachment or the outbox item.
- An open, transferred, or flow-closed conversation still receives the document. A conversation closed by a
  person does not.
- The file-or-link choice is made **before** sending. If a file send fails uncertainly, there is no silent
  switch to a link — that could deliver twice.

Where the document lands depends on the channel:

- **Channel with file output** (for example WhatsApp through EvolutionAPI, within its size and type
  limits): the filled PDF arrives as a file message in the conversation, after the assistant's reply. In
  the Console **test chat**, the file arrives the same way, with no outbox item.
- **Channel without file output, file above the limit or of a refused type, or an adapter conversation**
  (email and other external adapters): the customer receives the configured message (if any) plus
  a public link line — see below. Adapter conversations have no file output by design, so they always
  receive the link.

## 5. Public links

When the Harness sends a link, it stores only the hash of a random 256-bit code and builds
`<public_base_url>/d/<code>`. The object stays in the private storage; the Harness route reads it on each
access, so the bucket never becomes public.

Configuration, in `poph.toml` (see [Configuration](../reference/configuration.md)):

```toml
[documents]
public_base_url = "https://app.example.com"
link_ttl_days = 7
```

- `public_base_url` is the address customers reach the Harness at. Locally, `http://127.0.0.1:18491` works
  for tests on the same machine.
- `link_ttl_days` sets the validity, from 1 to 30 days; the default is **7**.
- Without a configured base, a link delivery **fails with a clear reason** in the execution history instead
  of sending a broken link.

Anyone who has the link can open the PDF until it expires — there is no login. Treat a link like the
document itself: it can be forwarded. Responses carry `no-store`, `noindex`, `nosniff` and
`Referrer-Policy: no-referrer`, the code never appears in logs, and accesses are rate-limited per source.
An expired, unknown or removed link answers the same short "link unavailable" page, so the response never
reveals which case happened. Opening a link twice works (messenger previews fetch it too).

## 6. Limits at a glance

| Limit | Value |
|---|---|
| PDF size in the library | 16 MB |
| Pages per document | 200 |
| Fields per document | 100 |
| Field name | 1 to 80 characters, unique ignoring case |
| Rendered text | 12 pt down to 6 pt; below that, `text_does_not_fit` and no send |
| Link validity | `link_ttl_days`, 1 to 30, default 7 |
| Elements per flow (including this one) | 60 |

## 7. Without the POP Flow editor

Nothing above requires POP Flow. Mark fields in the Console Files tab, publish with
`poph flow publish`, release with `poph flow release`, and test in the Console test chat. The POP Flow
editor only appears when the Harness offers the documents list (`GET /documents`, read-only for its
credential); against an older Harness it stays as it was, and flows with the element keep working through
the CLI and API. Background on effects and delivery is in
[Flows and Cases](../concepts/flows-and-cases.md#4-effects), and on how the turn queues the send in
[Turn](../concepts/turn.md#15-flows-in-the-turn).

## Troubleshooting

- **Publication blocked with `FLX31`/`FLX32`** — the document is not in this org (or was deleted), is not a
  readable PDF, or a field has no mapping. Fix the document or the mapping and publish again.
- **Blocked with `FLX33`/`FLX34`** — the source is not collected before the element on every path, or its
  type does not fit the field. Move the collection earlier, make the answer required, or remap the field.
- **History shows `text_does_not_fit`** — the value does not fit its box even at 6 pt. Shorten the value or
  enlarge the box, save the fields and republish.
- **Link delivery failed, missing public base** — set `[documents] public_base_url` and restart; the next
  crossing sends the link.
- **Delete refused (`document_in_use`)** — an active flow or running execution uses the PDF. Publish the
  flow without the element (or withdraw it) first; the refusal lists the flows.

The complete path — Files tab, CLI publish, simulated model, test chat, simulated WhatsApp and adapter
link — is proven by `document_flow_e2e.rs` in the server integration tests.
