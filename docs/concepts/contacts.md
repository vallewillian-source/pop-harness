# Contacts: channel lists, the org list and new conversations

A *channel contact* is one person as seen by one integration (a channel): the entry the integration knows for that
peer, with the names each source gave it. An *org contact* is one person across the organization's channels: it is
created when that person sends an individual message to a company channel, and also when active contact verifies
their number on a company line (see [Who is a contact of the org](#who-is-a-contact-of-the-org)). The Console and the app show both lists, open
the same details from either, and can start a conversation with any visible contact. This page is the generic
contract; the WhatsApp-specific limits are in [What WhatsApp does not guarantee](#what-whatsapp-does-not-guarantee) below.

## Capabilities

An integration declares two capabilities in its manifest (`Capabilities`, absent = false):

| Capability | Meaning |
|---|---|
| `contacts` | The integration can produce contact observations and full-list snapshots. Zero or more channels of the org may declare it; screens only look at the flag, never at the kind name. |
| `start_conversation` | The integration can reach a contact that has never written, after the server verifies the peer (see [New conversation](#new-conversation)). |

The instance capability flag `contacts.available` in `GET /capabilities` says the server serves the contacts API; the
app shows its Contacts tab only when it is true, so a new app against an older server keeps working without the tab.
The sibling flag `active_contact.available` says the server serves the active-contact routes; against an older
server without it, the new-conversation modal and sheet offer only a colleague (internal chat).

## The observation batch (the input contract)

Every integration feeds contacts through one batch type, `ContactObservation`. WhatsApp is the first producer; any
integration with an address book produces the same shape:

| Field | Rule |
|---|---|
| `external_key` | The same key the conversations use for the peer (`conversations.external_peer`): digits of the phone number, or the full alternative id (for example a LID) when there is no phone. |
| `phone` | Digits only, or `null`. The server never invents or removes digits (for example a mobile `9`); a verification step may correct the key before a first send. |
| `alias` | An alternative identifier for the same peer (for example the LID beside a phone), or `null`. When an alias later arrives with a phone, the two records merge into one, in the channel and in the org; repeating the merge changes nothing. |
| `address_book_name` | `Keep`, `Clear` or `Set(text)`: what the user's own address book calls this peer. Only address-book events may set it. |
| `business_name`, `profile_name` | Text or `null`. `null` never erases a known name. |
| `details` | Versioned JSON (`"version": 1`), known keys only, at most 8 KiB. The current known keys are `about` and `business` (`email`, `website` up to 3 entries, `description`, `category`, `address`), each cleaned and length-capped (name 200 chars, note 700, description 1000, control characters removed). The temporary picture URL and the raw upstream answer are never stored. |
| `source` | `address_book_event`, `snapshot`, `message` or `profile`: where the observation came from. |
| `line_phone` | The connected number of the channel line when the observation was made, or `null`. `null` never means "the number changed". |
| `observed_at` | Milliseconds. An older observation never wins over a newer one. |

Identity follows from the batch: in a channel, a contact is unique by org, channel and `external_key`; in the org, by
`phone:<digits>` when a phone is known, otherwise by channel plus key. The same person on two company channels is one
org contact with two origins. Groups, broadcasts, newsletters, status and the line's own number are filtered out by
the producer and never become contacts. A contact known only by an alternative id, with no conversation, stays hidden
from the channel list (the sync state reports the hidden count).

## Names

In a channel, the display name is the first available of: address-book name, verified business name, profile name,
formatted phone. In the org, it is the most recent address-book name among the visible company channels, then business
name, then profile name. Details show the name used in each visible channel. After active contact, the profile is
fetched in the background and a name that arrives later fills a missing name on the contact and the conversation;
a name a person edited by hand is never replaced.

The address-book name is **not a cache**. The periodic search reads the integration's stored list, which does not
carry the address-book name back (see below), so no search, profile fetch or message can recreate it; only an
address-book event, an edit on the device, or a fresh pairing (QR code) brings it. A name equal to the peer's own
number counts as no saved name. Three deliberate actions erase saved names, and only those: the line changes its
number (the address book belongs to another device), the line changes owner or goes from personal to company (the
address book belonged to the previous owner), and the channel is deleted or purged with `poph contacts purge`.

Ordering is accent- and case-insensitive; letters `A`–`Z` come first and `#` (digits, symbols, emoji, unnamed) is
always last, with the contact id as tie-break. The list payload carries per-letter counts and offsets computed with
the same visibility filter as the items, so the letter index never promises rows the reader cannot see.

## Presentation and UX across Console and mobile

The Console and the mobile app share the same integration presentation helper (`console/src/contacts/contactOrigin.ts`,
imported by mobile through `@console/contacts/contactOrigin`) and localized contact labels:

- **Grouped source picker and rich channel metadata.** Sources are grouped under **Organization** and **Channels**.
  Each channel entry reads the additive API fields (`primary_identifier`, `owner_kind`, `owner_display_name`,
  `connection_state`) and renders the integration icon and type, formatted line number for WhatsApp (falling back to
  label or "Identifier unavailable", never inferring from contact phone or integration id), owner role and name
  (`Assistant · {name}`, `Internal user · {name}`, role alone when unnamed, or "Owner unavailable"), and connection
  state ("Connected", "Connecting…", "Disconnected", or "Connection status unavailable"). In the Console picker modal,
  the selected entry shows a straight vertical indicator bar.
- **Personal-channel privacy in labels.** When `personal` is `true`, both Console and mobile replace the raw channel
  label with the localized personal label ("My WhatsApp" / "Meu WhatsApp") in the picker, header and origin rows so
  private labels are not leaked.
- **Origin presentation.** Origin rows show the primary integration icon and text (green WhatsApp glyph for
  `whatsapp`, neutral channel glyph and translated "Channel" for unknown kinds, or "No known origin" when empty), a
  `+N` count for extra origins, and an accessible label listing every visible origin.
- **Letter-grouped sections and `#` rail.** The letter index rail puts `#` ("Numbers and symbols") first followed by
  `A`–`Z`, dimming letters with zero contacts and supporting click, pointer drag, and keyboard navigation
  (`ArrowDown`, `ArrowUp`, `Home`, `End`) on the Console. The Console table and channel directory also reorder the
  rendered `#` section ahead of `A`–`Z` while preserving the server's offset-based paging contract. On mobile, the
  rail keeps `#` first and switches to an `A–Z` full-target sheet when vertical height would clip the strip; the
  scrollable list keeps the server's section order with a sticky pushing header.
- **Details hierarchy and New conversation.** Contact details order information consistently across Console and
  mobile: identity (avatar, name, formatted phone with copy button), actions (**New conversation**), **Origins**
  (icon, label, name used, first/last contact dates), **Contact information** (note, email, safe `http(s)` websites,
  description — omitted when empty), **Recent conversations** (up to five visible conversations, never another
  person's personal conversation), and the updated-at footer. The new-conversation modal and sheet (active contact) show the same rich channel metadata, disable ineligible
  channels with their translated reason, and open the conversation with the composer ready — they send no
  message; the first text is typed in the conversation itself.
- **States and search.** Both apps distinguish loading skeletons, org empty, channel empty (never-synced vs synced),
  syncing, disconnected, many-unnamed hint (`>= 3` unnamed contacts on a WhatsApp channel), offline, list load error
  with retry, sources load error with retry, and no-results search. The Console search field hides the native WebKit
  cancel button so only one clear control is rendered.

## Synchronization

A channel with the `contacts` capability keeps its list current through four triggers: first seen or reconnected, an
address-book event (applied in seconds), an inbound message (same transaction that stores the message), and a daily
search or a manual **Sync**. The search returns the whole stored list in one response (up to 32 MiB, no pagination —
the upstream list has no stable order); the server applies it in the background in batches of 200, one sync per
channel at a time, outside the message queue, so a 10k-contact sync does not delay inbound messages (measured: at
most 1 s, see the CTT-17 load evidence in the PR). Absence from a search never deletes anyone. A failed search keeps
the previous list, reports the error in the sync state and retries with backoff.

Each channel contact records the line number it was seen on. A cleanup removes only the previous line's contacts, and
only when both the recorded and the currently connected numbers are known and differ; an unknown number on either
side never deletes, and records from the upstream store that predate the change are ignored. A disconnected channel
keeps its list and shows the last update. Deleting a channel deletes its contact list; the org contact stays, with a
"removed channel" origin.

Address-book events are never dropped to make room: on a webhook they are stored before the `200` answers (a `503`
asks the upstream to retry, and re-applying the same batch is a no-op); on a websocket there is no retry, so pending
events are flushed on graceful shutdown, and a crash can still lose the not-yet-stored ones — the screen then hints
at re-pairing with the QR code.

Read routes (`GET`) never call the upstream. Only sync, detail refresh and starting a conversation have external
effects.

## Who is a contact of the org

People enter the org list in two ways:

- **Inbound:** a person who **sent** an individual message to a company channel, created in the same
  transaction that stores the message (`record_inbound`): if the contact write fails, the message still lands and the
  error is counted for the daily repair.
- **Active contact:** starting a conversation from a verified number on a **company line** creates or reuses the
  org contact in the same transaction that opens the conversation — also when the destination is a personal
  conversation on that line. Without a name yet, the formatted phone is the display name until the profile or a
  reply provides one. The contact carries **no trace of the personal conversation**: no author, no conversation
  date and no link to it, so the org list never reveals that a personal conversation exists. A member-owned
  line ("My WhatsApp") never creates an org contact, by either path.

`poph contacts backfill` creates org contacts from existing conversations that already
received at least one inbound message, without calling the upstream; it is a dry run unless `--apply` is given and
can be repeated safely.

## Privacy

Visibility is decided in one place (`visibility_of`) and applied inside the queries, so list, totals, letters, search,
detail, picture and events share the same filter:

| List | Line owner | Attendant | Manager/admin | Reader |
|---|---|---|---|---|
| Company channel | — | Channels without a department, or of their department | Yes | Yes |
| Personal line | Yes (only the owner) | No | **No** | No |
| Org | — | If at least one origin channel is visible | Yes | Yes |

An invisible contact answers `404`, identical to a nonexistent one, including detail, picture and sync of that
channel. An org contact whose channels were all removed stays visible to manager, admin and reader only. Contact
visibility is not conversation visibility: an org contact created by active contact on a company line is a normal
org contact (name and phone, origins), but **no manager, administrator or token sees the personal conversation
behind it** — a personal conversation (`personal_owner_id` set) is visible only to its owner, and contact detail
lists only recent conversations the caller may see. Logs carry
internal ids and counts, never names, phones or notes. Contacts are excluded from MCP (personal data) and are not
sent to the assistant. The `contacts.changed` event carries only `scope` (`org` or `channel`) and `integration_id`
(or `null`), at most one per 5 s per channel; for a personal line it is delivered only to its owner.

Org contacts live until purged; channel contacts live while the channel exists. `poph contacts purge` removes by
org, channel or contact (dry run by default, warning how many saved names will be lost). Someone purged who writes
again becomes a contact again.

## Details, pictures and refresh

Opening details shows what is stored immediately. If the stored profile data is older than 30 days, the screen asks
the integration to refresh it, under per-channel limits (6 per minute, 200 per day); at the limit, what is stored
stays. Pictures reuse the avatar cache and its current limits, include contacts without a conversation, and give
conversations priority over the list. The picture route applies the same visibility rule and never returns the
upstream temporary URL.

## New conversation

The Console modal and the app sheet (active contact) are explicit and send nothing: the user picks a colleague,
an org contact, a channel contact or a new number, a compatible line (`start_conversation`, visible, connected;
a personal line only by its owner, and only for a personal destination) and a destination — personal (the
default) or a department. The server verifies the number on WhatsApp **before** creating anything (outside the
transaction; a number the provider says does not exist, a disconnected line
and a failed check each create neither conversation nor contact), then creates, reopens or takes over the
conversation in one transaction, assigned to the opener with the composer ready. A colleague target opens the
existing direct internal conversation. The reopen matrix — which existing conversation is reused for each
destination, and that history never crosses the personal/company boundary — is in
[`inbox.md`](inbox.md#starting-a-conversation-active-contact); the routes, error codes and limits are in
[`api.md`](../reference/api.md#active-contact). For a department with an active assistant, the opener may ask
for the conversation to return to that assistant after the first human message; a personal conversation never
uses an assistant.

The older per-contact route (`POST …/contacts/{contact_id}/conversations`, kept for apps already installed)
keeps its own contract — first text plus `client_message_id`, **Send** — and now applies the same server rules
inside: number verification, the reopen selection, the org contact on a company line and the personal
visibility gate. A repeated `client_message_id` (double click, network retry, background resume) produces
exactly one message; the same id with different content conflicts.

## A non-WhatsApp example: a mailbox integration

A fictional `mailbox` integration (plain email) fits the same contract without changes:

- `external_key` is the normalized address (`person@example.com`, lowercased); `phone` is `null`; `alias` is the
  CRM contact id when the mailbox syncs with a CRM.
- The mail client's address book produces `address_book_name` observations (`source: address_book_event`) whenever the
  user renames a sender; the mailbox's own directory search produces `snapshot` observations with `profile_name` =
  display name; each received mail produces a `message` observation, so the sender enters the org list exactly like a
  WhatsApp sender.
- `details` carries `{"version": 1, "business": {"email": "person@example.com"}}` when the CRM knows more.
- `contacts: true` enables the channel list and sync from the mailbox directory; `start_conversation: true` makes
  "New conversation" compose a first mail, with the peer verification replaced by address validation (an invalid
  address answers `not_on_channel`, an unreachable mailbox `channel_check_failed`).

Nothing in the server, Console or app branches on the kind name: capabilities decide what appears.

## What WhatsApp does not guarantee

The current upstream bridge (and the versions after it) has these known gaps, which is why the harness keeps its own
list instead of reading the bridge's contacts table at view time:

- **No reliable "saved in the address book" mark.** The bridge mixes the saved name and the profile name into one
  name field and overwrites it: an inbound message writes the profile name over the saved one, an outbound message
  from the phone writes an empty name, and renaming does not update the stored list. The saved name therefore only
  arrives through address-book events at pairing time and on each edit on the phone.
- **Full saved names may require re-pairing.** On channels already connected, the complete saved names arrive only
  with a new QR-code pairing (or a later edit on the phone). Until then the list works with the names the bridge
  already has and improves with use. The Console hints at this when many contacts have no saved name.
- **Deleting a contact on the phone is not reported reliably.** At best it arrives as a name equal to the number,
  which the harness treats as "no saved name"; the contact stays in the list. Deleting the channel or running
  `poph contacts purge` is the deliberate way to remove contacts.
- **Name loss after a number change or QR re-pairing.** Disconnecting does not clear the bridge's stored contacts:
  pairing another number on the same instance leaves the old address book in the bridge's list. The harness protects
  what it already stored (previous-line contacts are removed only under the rule above, and pre-change records are
  ignored), but saved names of a previous line are not recreated by a search — use the QR code (see
  [backup and restore](../guides/operations/backup-and-restore.md)).
- **Profile extras are per-person fetches.** Note, email, websites and business description only come from individual
  profile requests (about five upstream calls per person), which is why refresh is rate-limited and never runs for
  the whole list.

## Backup

Contact tables travel only with conversations (`--with-conversations`, "Include conversations" in the Console),
under the same protection as the rest of the customer data, except `channel_contact_sync`, which always carries
just its two durable marks (paused, ignore-before) when they exist. Saved names are not a cache, unlike pictures:
pictures are rebuilt on demand after a restore, saved names are not (see
[What WhatsApp does not guarantee](#what-whatsapp-does-not-guarantee)). A backup downloaded through the Console/API
excludes personal-line contacts and records how many were omitted (`personal_contacts_omitted`); a server-side
export (`poph --offline`) includes them. After a restore, a channel shows as never synced (unless paused) and its
first search only adds and updates — it never deletes a contact or replaces a saved name.

Details: [backup format](../reference/backup-format.md), [data](../reference/data.md) (migration `0045`),
[retention](retention.md) and the [backup-and-restore runbook](../guides/operations/backup-and-restore.md).
