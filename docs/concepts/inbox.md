# Inbox: human messaging in the Harness

The Inbox is the part of the Harness that lets a person answer a conversation. The conversation, the
messages, the assignment and the read markers live in the Harness store; Matrix is not on the path
between the attendant and the customer. The Matrix module may run beside it as a mirror, with its own
documentation in [`matrix.md`](matrix.md), but no Inbox route depends on it.

The channel contract stays the one of [`channel-contract.md`](../reference/channel-contract.md): a customer message
enters through the channel, the agent answers through the turn, and a human answer written by an
attendant becomes an outbox item delivered by the same output loop that delivers the agent's answer.
The schema is in [`data.md`](../reference/data.md) §4; the routes are in [`api.md`](../reference/api.md).

## 1. Actors and levels

The actor is `user:<sub>` from the external identity (decision D-33), stored in
`messages.author_id` and `audit_log.actor_id`. The administrative token keeps its own actor id and
behaves as an organization-wide actor. The external role is mapped to a level by
`[auth.external.levels]`; the Inbox groups the levels in three authorities:

| Authority | Roles | What it may do |
|---|---|---|
| viewer | `read` | list conversations of the organization, read history, mark a conversation read (a personal marker) |
| operator | `write` and not `manager` | everything a viewer does, plus write in the conversations they see, self-assign in their department, take over, hand back and use the internal chat |
| manager | `write` with the `manager` role, `admin`, `owner`, platform | everything an operator does, plus assign anyone, change the department composition and remove an internal-chat participant |

The administrative token and a platform identity are managers. The middleware that compares the
required level with the identity level is in `crates/poph-server/src/api/authz.rs`; the Inbox rules
below are checked by each handler, because `403` from the level only says the actor may write.

## 2. Visibility

- **Operator:** sees a conversation when it has no `target_department_id`, when its
  `target_department_id` is one of the departments the actor belongs to (`department_memberships`),
  or when `conversations.assignee_id` is the actor. A conversation outside that set answers `404`,
  never `403`, so the route does not reveal that it exists.
- **Viewer, manager and administrative token:** see every conversation of the organization.
- **Internal conversations:** only the participants read and write them; another actor receives `404`.
- **Events:** the SSE feed applies the rule per event. A manager, an administrative token and a platform identity
  see every event of the organization; any other actor sees an event of a conversation assigned to them, of a
  conversation in a department they belong to, or of an internal conversation they participate in. An event without
  a conversation is visible to the whole organization. A customer conversation with no target department has no
  department membership to match, so its events reach only the assignee and the managers.

The queue is a filter, not a table: `queue=true` selects `status = 'transferred'`,
`assignee_id IS NULL` and a `target_department_id` that is not null. `GET /conversations` also accepts
`assignee` (an actor id or `me`), `unassigned`, `department`, `channel`, `status`, `external_peer`,
`q` (client name, phone or summary), `unread` and `sort=recent`; `unread` and `sort=recent` are
computed by the server.

### 2.1 Preview, tab counters and department counters

Every item of `GET …/conversations` carries the newest message of the conversation:

```json
{"last_message":{"text":"Hello, how can I help?","at":1795300000000,"origin":"agent","author_name":"Bia Attendant"}}
```

`text` is the plain text of the newest message: markdown is removed, whitespace is collapsed and the
result is cut at 160 characters. `at` is the `created_at` of that message. `origin` is `client` for
an inbound customer message, `agent` for the agent, `human` for an attendant and `system` for a device
message or a system role. `author_name` is the agent or member display name, `null` when there is none.
A conversation without messages has `last_message: null`.

The page also carries the counters of the tabs, computed over the same role and department scope as
the list:

```json
{"items":[…],"next_cursor":null,"counts":{"all":18,"queue":3,"mine":4,"ai":9,"unread":7}}
```

`all` counts every conversation in the scope, `queue` the queue (`status = 'transferred'`,
`assignee_id IS NULL` and a department), `mine` the conversations assigned to the caller, `ai` the
ones the agent owns (`status = 'open'` and `assignee_id IS NULL`) and `unread` the conversations with a
message the caller has not read. The counters ignore the tab preset (`queue`, `status`, `unassigned`
and `assignee=me`) and the paging, and honour `channel`, `department`, `assignee` of another actor,
`q` and the role/department scope, so they describe what the list can show.

`GET /admin/v1/orgs/{org_id}/conversations/department-counts` returns the counters of the left menu:

```json
{"departments":[{"department_id":"…","open":12,"unread":5,"waiting":2,"activity":true}]}
```

`open` counts the conversations of the department whose status is not `closed`; `unread` counts those
with a message the caller has not read; `waiting` counts the queue of the department (status
`transferred` and no assignee), the same definition as the Inbox queue filter of §2. An open
conversation owned by the agent does not wait, so reading it clears its department chip to the
unread or activity signal. `activity` is `true` when some conversation of the department, closed or not, has
`last_message_at` (or `updated_at` when it is null) within the last 24 hours. An `operator` gets the
departments they belong to plus the departments of the conversations assigned to them, and outside
their own departments only the assigned conversations are counted. `waiting` and `unread` follow the
same scope as `open`. `viewer`, `manager`, `admin`, `owner` and the administrative token get every
department of the organization. Archived departments are left out, and a department without
conversations answers `waiting: 0` and `activity: false`.

### 2.2 Operation now

`GET /admin/v1/orgs/{org_id}/operation` is the single snapshot behind the Home block that shows the operation
now; the full contract is in [`api.md`](../reference/api.md) ("Operation now"). It repeats the counters of §2.1 in four
blocks and adds the queue age, the busiest department, the AI split by agent and the state of the channels:

```json
{"queue":{"count":3,"oldest_waiting_at":1796580000000,"department_id":"…","department_name":"Reception"},
 "ai":{"count":7,"by_agent":[{"agent_id":"…","name":"Bia Attendant","count":5}]},
 "team":{"count":2,"mine":1},
 "channels":{"connected":2,"total":2,"online":true,"items":[{"channel":"whatsapp","connected":true,"online":true}]},
 "generated_at":1796580000000}
```

`queue` is the same queue filter of this section (`transferred`, no assignee, with a department) and its
`oldest_waiting_at` is the smallest `COALESCE(last_message_at, created_at)` among those conversations; the
department is the one with the most conversations waiting. `ai` is `counts.ai` (`open` without assignee),
split by agent with up to 20 agents. `team.count` is every open conversation with a human assignee and
`team.mine` is its subset assigned to the caller (`status <> 'closed' AND assignee_id = actor`). Every instant
is in milliseconds since 1970, `oldest_waiting_at` and `generated_at` included.

**What feeds the `Online` of the channels slot.** The `channels` block carries one item per integration kind
of the organization (archived integrations are out); `connected` is true when at least one integration of the
kind is `active`. `online` is the health of that channel, and the rule depends on the kind: `whatsapp` has a
stored health signal in `integrations.connection_state`, written by the EvolutionAPI state events, and it is
online only when the state is `connected` (an integration that is `active` but still `awaiting_scan` shows
`connected: true` and `online: false`). Every other kind has no health signal, so its `online` falls back to
the `connected` flag: an active channel with no signal is reported online. The block-level `online` is true
only when at least one channel is connected and all the connected ones are online. The active-channels slot
of the Home block shows Online/Offline from exactly this field, and plugin health (`manifests.situation`)
does not feed it.

Two definitions of this block differ on purpose from the ones of the Inbox, and the difference is a product
decision, not a defect:

- **`team.mine` is narrower than `counts.mine`.** The Inbox counter counts every conversation assigned to
  the actor, a closed one included; the operation block only counts the open ones, so `mine` never exceeds
  `team.count`. A caller with closed conversations assigned sees a smaller number here than in the tab.
- **The waiting slot and the waiting signal of the rail share the queue definition.** Both count the
  queue (`transferred`, no assignee, with a department), the same definition behind the Inbox destination
  `/inbox?scope=queue`; the rail splits it by department through `department-counts.waiting`. An open
  conversation without assignee is owned by the agent (`counts.ai`), not waiting for a person, so it
  never raises the amber waiting chip.

The scope is the one of the list and of the department counters: the organization plus the visibility of the
actor. An org token of another organization is `403` and an unknown org is `404`.

## 3. Sending a human answer

`POST /admin/v1/orgs/{org_id}/conversations/{conversation_id}/messages` takes
`{text, client_message_id, attachment_ids?, author_name?}`:

- `text` is required (at most 16 KiB). The stored message keeps the raw text in `messages.text`; the
  outbox item carries `**[Name]**:` in front of it, exactly as the Matrix delivery path already did
  (`queued_text` in `crates/poph-server/src/matrix_response.rs`). The name is `author_name` when the
  body sends one, otherwise the actor's display name (the token label or the identity subject), cut at
  100 characters.
- `client_message_id` is the idempotency key (1 to 128 characters). The first call answers `201`; an
  identical repetition answers `200` with the stored message and `repeated: true`; the same key with
  another content answers `409 idempotency_conflict`.
- `attachment_ids` are attachments already stored for the conversation (at most 10). The attachment
  list of the response carries the signed URL of each one.
- The first message of a conversation moves it to `transferred`, assigns it to the actor and pauses
  the agent, in the same write that stores the message, the outbox item and the `human_takeover`
  audit; a later message keeps the current assignee when there is one. A closed conversation answers
  `409 conversation_closed`; the customer's next message opens a new one.

The outbox item is delivered by the channel loop (WhatsApp, site chat or plugin). The Inbox does not
call the channel directly, and a channel failure stays in the outbox as any agent answer does.

## 4. Takeover, handback and assignment

| Route | Effect |
|---|---|
| `POST …/conversations/{id}/takeover` | `open` → `transferred`, `assignee_id` = actor, version + 1, audit `takeover` |
| `POST …/conversations/{id}/handback` | `transferred` → `open`, `assignee_id` cleared, version + 1, audit `handback` |
| `POST …/conversations/{id}/assign` | body `{actor_id}` or `{actor_id: null}`; writes `assignee_id` and `assigned_at`, version + 1, audit `assign` |

`takeover` and `handback` require the actor to see the conversation. `assign` follows the authority:

- a manager assigns anyone, including an actor of another department, or releases the conversation
  with `null`;
- an operator self-assigns only a conversation that has a `target_department_id` the operator belongs
  to, and releases only a conversation assigned to themselves; anything else is `403`;
- a viewer is `403`.

The assignment routes emit both `conversation.updated` and `assignment.changed` with
`{conversation_id, status, assignee_id, assigned_at, actor_id}`. The agent answers again only after
the conversation is `open`; `handback` is what makes that happen.

## 5. Read markers and unread

`POST …/conversations/{id}/read` takes `{last_read_message_id}`; an empty body (or a null id) resolves
to the newest message id of the conversation. The marker is personal: the pair (`conversation_id`,
`actor_id`) in `conversation_reads`, so one attendant does not change what another sees. The marker
only moves forward: a request naming a message older than the stored marker is a no-op, and a marker
whose id is unchanged does not write `read.updated`. The route is allowed for a viewer (personal
marker) and does not write an audit row. An empty conversation with no stored marker records a null
marker with the current time.

The server computes unread per actor: a message counts when it has no `author_id` or its `author_id`
is not the actor, and it comes after the marker. With a message id, the comparison is by id; ids are
UUID v7, so it is chronological. A legacy marker with a null message id counts as read up to its
`updated_at`, so messages received after that moment are unread again (no migration is needed). With
no marker at all, every message by another actor is unread. `GET /conversations?unread=true` filters
by that count. The same route works for an internal conversation, with the same table and the same
visibility check.

Each item of `GET /conversations` and `GET /conversations/{id}` carries `unread` (the number of
messages by other actors after the caller's marker) and `last_read_message_id` (the caller's marker,
or `null`). `counts.unread` in the list page counts conversations with at least one unread message, not
messages. The Console opens a conversation on the first unread message captured from the marker, follows
the history pages to the end (up to 2000 messages, then "load more"), and refreshes after the newest
loaded id. It marks the conversation read up to the newest message shown once the history has loaded
and the tab is visible, marks again when new messages arrive while it is open, and includes viewers;
a conversation that failed to load or that the operator left is not marked. A failed `read` keeps the
badge and retries on the next message, focus or visibility change, with at most three timed retries.
The main menu "Conversas" badge shows the server conversation count; department chips show waiting,
else unread, else the activity dot. Menu, department chips and list rows refresh on `message.created`,
`read.updated` and `assignment.changed` without a loading skeleton, and a stale response never
overwrites a newer one.

## 6. Attachments

`GET …/conversations/{id}/attachments/{attachment_id}` serves the bytes from the Harness blob. The URL
must carry `exp` and `sig`: an HMAC-SHA256 over `{org_id}/{conversation_id}/{attachment_id}/{exp}`,
keyed by `POPH_MEDIA_SIGNING_KEY`, with a 600-second lifetime. A missing, invalid or expired signature
is `403 invalid_signature`; an attachment of another organization or conversation is `404`. Without
the signing key the route answers `404`.

The message listing issues these URLs in `attachments[].url`; the Console renders the media from the
Harness, without the `mxc://` proxy.

## 7. Events

`GET /admin/v1/orgs/{org_id}/events` is a `text/event-stream` over the append-only `org_events` table.
Each frame carries the monotonic `seq` in `id:` and the kind in `event:`; the data is the stored event:

```json
{"seq":42,"org_id":"…","conversation_id":"…","kind":"message.created","payload":{…},"created_at":1795300000000}
```

| Kind | Written when | Payload |
|---|---|---|
| `message.created` | a customer, agent or human message is stored | `conversation_id`, `message_id`, `direction`, `origin`, `author_id` (and `role` when the writer records it) |
| `message.created` (internal chat) | an internal message is stored | `conversation_id`, `channel`, `message_id`, `author_id`, `author_name`, `participants` |
| `conversation.updated` | status, assignee or department change | `conversation_id`, `status`, `assignee_id`, `target_department_id` (the assignment routes add `assigned_at` and `actor_id`) |
| `conversation.updated` (internal chat) | a participant is added or leaves | `conversation_id`, `channel`, `participants`, `actor_id` (a removal adds `removed_id`) |
| `assignment.changed` | takeover, handback or assign | the same payload as the assignment's `conversation.updated` |
| `read.updated` | a read marker is stored | `conversation_id`, `actor_id`, `last_read_message_id` |
| `message.reactions` | the visible reaction aggregate or `can_react` of a message changed | `conversation_id`, `message_id`, `revision` (ids only, §11) |
| `conversation.avatar` | the stored visible contact picture version changed (new, replaced or absent) | `kind` (`contact`), `version` (opaque or `null`; §12) |

`after` (query) and `Last-Event-ID` (header) are cursors; the stream resumes after the greater of the
two. The server polls the log every 200 ms and sends a keep-alive comment every 15 seconds. The feed
is scoped to the organization and to the visibility of the actor, and an invalid cursor is `422`. An
open stream also ends when the external actor that opened it was offboarded: each poll reads that
actor's cutoff once and, when the token's `iat` is older than the stored cutoff, closes the connection
before delivering an event appended after the cut; reconnecting answers `401`. The
cluster has no event bus: the stream belongs to the instance that owns the connection and drops when
that instance restarts (the cursor lets the client recover what it missed).

## 8. Internal chat

An internal conversation is a row in `conversations` with `channel = 'internal'`, stored `closed` so
that the customer message route refuses it, with a reserved archived agent as the required agent
column. It has no integration, no turn, no outbox item and no Case. Its participants live in
`conversation_participants` with role `creator` or `member`; a direct conversation has two
participants and a group has more.

| Route | What it does |
|---|---|
| `POST /internal-conversations` | body `{title?, participant_ids}`; the creator is added first, at most 100 `participant_ids`, title up to 120 characters |
| `GET /internal-conversations` | conversations of the actor, in id order with cursor |
| `GET` / `POST /internal-conversations/{id}/messages` | history and a new message (at most 16 KiB); the write publishes `message.created` and writes no outbox item |
| `POST /internal-conversations/{id}/read` | personal read marker, same rules as §5 |
| `POST /internal-conversations/{id}/participants` | body `{actor_ids}`; only a participant adds participants |
| `POST /internal-conversations/{id}/leave` | any participant leaves |
| `DELETE /internal-conversations/{id}/participants/{actor_id}` | the creator of the group or a manager removes a participant; a direct conversation answers `409 direct_conversation` |

Every participant change publishes `conversation.updated` with the full participant list. The Console
shows the internal chat in the same Inbox area, with its own list and thread.

Each item of `GET …/internal-conversations` carries the `last_message`
(`{id, author_id, author_name, text, created_at}`, `null` when there is no message, `text` normalized to at
most 160 characters), `unread` and `event_seq`, and each participant carries `display_name`. `unread` counts the
messages by other actors newer than the actor's read marker — a legacy marker with a null message id counts as
read up to its `updated_at`, and no marker means all unread — and `POST …/read` zeroes it. The Console follows
the same automatic read marking as the customer conversation. `event_seq` is the org's greatest `org_events.seq` read
with the list: the Console seeds the badge from `unread` and ignores replayed events with `seq <= event_seq`, so
the log that the feed replays does not inflate the counter. `GET …/members` answers
`actors: [{actor_id, display_name}]` next to `actor_ids`, in the same order.

The display name comes from the issuer's `name` claim, remembered per actor in `actor_profiles` by the
internal-chat and members handlers ([`data.md`](../reference/data.md) §4); without it the Harness falls back to the newest
`author_name` of the actor and then to the short id. The internal `message.created` payload carries the author
name and never the message text, so an org token or an admin that reads `org_events` does not read the
conversation (D-35 in [`decisions.md`](../project/decisions.md)).

## 9. Web Push

The server sends a Web Push notification for a new message and for a new assignment (VAPID, keys in
`POPH_VAPID_PRIVATE_KEY`, `POPH_VAPID_PUBLIC_KEY` and `POPH_VAPID_SUBJECT`). The subscription belongs
to the actor; repeating the same endpoint updates the keys instead of creating a second row.

| Route | What it does |
|---|---|
| `GET …/push/key` | public VAPID key (`{enabled, public_key}`); `enabled: false` when the server has no key pair |
| `POST …/push/subscriptions` | body `{endpoint, keys: {p256dh, auth}}`; `201`, or `503 push_disabled` without a key pair |
| `DELETE …/push/subscriptions/{id}` | removes the subscription of the actor; `204`, `404` for another actor |

The notification carries the department and the channel, never the customer name or the message text.
A customer-channel event triggers it only for an inbound message not written by the subscriber; an
internal-chat message triggers it for any participant except its author, and an assignment triggers it
for the new assignee.

## 10. Configuration and limits

- `[auth].mode` chooses the identity: `token` keeps the administrative token, `external` trusts the
  configured issuer and `token+external` accepts both while an installation migrates.
- `POPH_MEDIA_SIGNING_KEY` signs the attachment URLs; without it the route is `404`.
- The VAPID variables are all-or-nothing: none disables Web Push, and a partial set is a warning in
  the log with Web Push left off; the server still starts.
- `[avatars]` configures the contact and account picture cache, the download hosts and the quotas; the full table of
  defaults and clamps is in [`configuration.md`](../reference/configuration.md#contact-avatars), and
  `data.avatars` moves the cache folder.
- The Inbox needs no `[matrix]` section. With the Matrix module absent or disabled the server still
  starts, the WhatsApp webhook still stores and answers messages, and no Application Service route is
  mounted; the Console navigation has no Matrix item, and the Inbox does not read the module. With
  `[matrix]` enabled the mirror keeps working as in [`matrix.md`](matrix.md), in parallel with the Inbox.

## 11. Message reactions

A WhatsApp reaction is shown as a pill under its message: up to three emojis with their counts and the total.
Opening the pill shows who reacted: the contact by its WhatsApp name, each group participant by name (or
"Participant N"), and the account's own reaction as "You" or "You (by <operator>)" for a reaction sent from
the Console. One reaction per person: choosing another emoji replaces, choosing the current one removes, and
several people add up under the same message.

- **Who may react.** Any actor who may write and can see the conversation, on an open WhatsApp conversation
  whose message has a WhatsApp identification. A viewer sees the reactions and their authors but the trigger
  is disabled and the send routes answer `403`; a closed conversation, a non-WhatsApp channel or a message
  without identification answers `409`. Visibility is the one of §2 for reads and for the event alike: an
  operator outside the conversation's department who is not its assignee receives `404` and no event.
- **How it arrives.** The webhook route applies the reaction and writes one `message.reactions` event with
  ids only (§7); the Console fetches the aggregate by revision (50 ms debounce, batched) and patches the pill
  in place, without refetching the message page, moving the list or reloading. A dropped delivery is recovered
  by the per-chat reconciliation of [`whatsapp-evolution.md`](../guides/whatsapp-evolution.md#incoming-messages-webhook-hr-26b).
  The field, route and error contract is in [`api.md`](../reference/api.md#message-reactions).
- **What it never does.** A reaction creates no message, conversation, inbox item or turn, and it changes no
  unread counter, no `last_message_at` and no list order, in either direction. The account's send is inline
  through Evolution (persisted only on confirmation, with optimistic rollback in the browser), so a reaction
  is never queued behind a turn.
- **Interaction.** Hover or focus shows the trigger beside the bubble; on touch, a 450 ms long press opens
  the same quick bar (six frequent emojis plus the full picker with search). One send per message is in
  flight; fast switching coalesces to the latest choice. The full keyboard path (trigger, arrows, Enter or
  Space, Esc, focus return) and both themes use the same components.

**Isolated proof.** `python3 scripts/reactions-sim.py --binary <poph> --out <dir>` is the single entrypoint:
it starts a temporary Harness with fresh data and throwaway secrets (preferred ports 18795–18797, next free
when busy), a fake Evolution and a counting fake LLM, seeds two organizations with fictitious contacts and
group participants through the real API and webhook route, drives the real Console in Chrome through
`console/scripts/reactions-proof.mjs` (contact, account-from-phone, group A/B/C, two operators, read-level
viewer, add/change/remove, rapid switching, duplicate/reversed/early deliveries, a dropped delivery recovered
by reconciliation, a Harness restart, foreign department and second organization, keyboard, touch long press
and both themes), then stops everything and writes `<dir>/report.json` with every scenario, the 30 latency
samples and the LLM request count. It exits 0 only when every scenario passes; screenshots in
`<dir>/screenshots/` are labeled SIMULATED. The fake Evolution and LLM are test doubles inside the script;
no real data, number or the 18491 stack is touched.

## 12. Contact avatars

A WhatsApp contact or account picture is cached by the Harness and served through the authenticated admin API; the
browser never talks to a WhatsApp host. The picture appears only when `channel = "whatsapp"` and the conversation
has an integration and a non-empty peer. The scope and limits are in the
[Evolution guide](../guides/whatsapp-evolution.md#contact-and-account-avatars) and the settings in
[`configuration.md`](../reference/configuration.md#contact-avatars).

- **Where it shows.**
  - Conversation list row (32 px, neutral ring) and conversation header (36 px desktop, 32 px phone, `clients`
    ring): the contact's picture; for a group conversation, the group picture.
  - Message head (24 px): `in` messages of a 1:1 WhatsApp conversation use the contact picture; `origin = device`
    messages use the connected account picture; agent, operator, system and group-participant messages keep their
    existing initials and rings. Internal chats, site conversations, the control strip, the right panel and every
    other surface are unchanged.
  - The photo is inside the existing `SofaAvatar` box with `object-fit: cover`, decorative `alt=""` and the same
    sizes as today; loading, missing, failed or expired pictures show the existing initials with no layout shift.
    Both themes use the existing tokens and no new colours, copy keys or primitives.
- **Loading and live updates.** The Console fetches `/admin/v1/orgs/{org_id}/conversations/{id}/avatar` with the
  bearer token, turns the bytes into a `blob:` URL and keeps an in-memory LRU cache with the `max-age` returned by
  the server. The Console CSP allows `blob:` in `img-src`; the browser never requests `pps.whatsapp.net` or any other
  external host. A `conversation.avatar` event updates the list row and the open conversation in place, without
  refetching pages, moving the scroll or reloading.
- **Freshness.** The store serves the last ready picture until hard expiry (`max_age_days`, default 20) and starts a
  refresh on demand from the soft window (`refresh_after_days`, default 14). The server fields `avatar_version` and
  `account_avatar_version` are `null` when the picture is missing, absent, expired or the channel is not WhatsApp;
  the route then answers `404 avatar_unavailable`. Because a refresh happens only when a contact is viewed or
  written to, a changed WhatsApp picture can take up to 20 days to replace the cached one; running
  `poph avatars purge` for the integration and opening the conversation lists it sooner. The sweep and purge are in
  [`retention.md`](retention.md#contact-avatars-and-the-cache).
- **Isolation.** The key includes the organization, integration, kind and peer (for the account, the integration's
  own number). Visibility is the one of the conversation list and message reads: another organization, another
  department, an operator outside the conversation's department who is not its assignee, and non-WhatsApp or
  foreign conversations answer `404` and receive no event. The route, headers, payloads and event are in
  [`api.md`](../reference/api.md#contact-avatars).
- **Isolated proof.** `python3 scripts/avatars-sim.py --binary <poph> --out <dir>` runs the full SIMULATED proof:
  fake Evolution, fake CDN and fake LLM against the real binary and real Console, genuine webhook seeding, live
  arrival, list/header/history, LID and alias lookups, device account picture, group fallback, site/internal
  unchanged, latency and call counts, failures and backoff, organization/department/integration isolation, browser
  network and CSP, controlled-time day-14/day-20 and picture swap, keyboard, layout stability and dark/light
  screenshots at 1440, 768, 390 and 320. It exits 0 only when every scenario passes and leaves `report.json` and
  SIMULATED screenshots in the output folder; no real data, number or service is touched.
