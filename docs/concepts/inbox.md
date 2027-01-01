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
| manager | `write` with the `manager` role, `admin`, `owner`, platform | everything an operator does, plus assign anyone, change the department composition and remove an internal-chat participant. A manager authority is **not** a personal-conversation authority: another person's personal conversation stays invisible (§2) |

The administrative token and a platform identity are managers. The middleware that compares the
required level with the identity level is in `crates/poph-server/src/api/authz.rs`; the Inbox rules
below are checked by each handler, because `403` from the level only says the actor may write.

## 2. Visibility

- **Operator:** sees a conversation when it has no `target_department_id`, when its
  `target_department_id` is one of the departments the actor belongs to (`department_memberships`),
  or when `conversations.assignee_id` is the actor. A conversation outside that set answers `404`,
  never `403`, so the route does not reveal that it exists.
- **Viewer, manager and administrative token:** see every **company** conversation of the organization
  (`personal_owner_id` null). The personal gate below comes before this role rule, so none of them sees
  another person's personal conversation.
- **Internal conversations:** only the participants read and write them; another actor receives `404`.
- **Events:** the SSE feed applies the rule per event. A manager, an administrative token and a platform identity
  see every event of a company conversation and every event without a conversation; an event of a personal
  conversation reaches only its owner, manager or not. Any other actor sees an event of a conversation assigned to them, of a
  conversation of a member-owned channel they own, of a conversation in a department they belong to, or of an
  internal conversation they participate in. An event without a conversation is visible to the whole
  organization. A customer conversation with no target department has no department membership to match, so its
  events reach only the assignee and the managers.

A **company** conversation of a **member-owned channel** (`integrations.owner_actor_id IS NOT NULL`) is private to the channel
owner and the conversation's current assignee. The owner sees every company conversation of their channels even after a
reassignment; the assignee sees only the conversation assigned to them. Another operator, including one in a
department, does not see it anywhere. Channels without an owner keep the rules above unchanged. A personal
conversation on such a channel follows the personal gate instead (only `personal_owner_id`; §2 below), not this
assignee rule.

| Actor | List and counters | `GET …/conversations/{id}` | SSE feed | Web Push target |
| --- | --- | --- | --- | --- |
| Channel owner | visible (every conversation of the channel, even reassigned) | `200` | visible | yes |
| Current assignee after a reassignment | visible (the assigned conversation) | `200` | visible | yes |
| Second operator | absent | `404` | no event | no |
| Operator in a department | absent | `404` | no event | no |
| Manager, admin or org token | company: visible; another person's personal: absent | company: `200`; another person's personal: `404` | company: visible; another person's personal: no event | company: existing target rules; another person's personal: no |

**Changed behavior (active contact): a manager does not see personal conversations.** Before migration `0048`,
a manager, an administrator or the organization token could read every conversation, personal ones included.
Now a personal conversation (`personal_owner_id` set) is visible only to its owner, whatever the caller's role:
the owner alone lists, reads, writes, closes and reopens it, and receives its events and pushes. Transfer,
assignment and handback do not apply to a personal conversation at all — another actor receives `404` and the
owner receives `409`. Whoever operates the server database or holds the company line's phone is outside this
application rule.

The same rule gates the `all` and `mine` counters, the department counters, the operation snapshot, the single
read (`404` outside it), attachments, files, media, reactions, avatars, replies and the SSE feed. It also gates every
conversation mutation (`transfer`, `close`, `reopen`, `assign`, `read`, `takeover`, `handback` and the human
message) and the Cases and flow executions linked to conversations: a second operator gets `404` before any state
change, response, conversation load, event or audit row, and the Case and flow-run lists filter those private
Cases before pagination. A standalone Case (no linked conversation) stays visible. For channels without a member
owner, Cases whose conversation was transferred to a department remain visible to its department members and to its
assignee as the existing department rule says; a member-line conversation stays private to its channel owner and
current assignee.

**Personal conversations come before the role rule.** A conversation whose `personal_owner_id` is set is visible
only to the person that owns it, identified by the external identity without platform scope; manager, admin, org
token and platform identities do not see it, and a conversation without `personal_owner_id` stays a company
conversation under the rules above. The rule is applied inside each query before pagination and before the role
check in the conversation list, search, counters, single read, messages, attachments, files, media, reactions,
avatars, replies, contact detail recent conversations (up to five visible conversations), the Case list, the
flow-run list and the SSE and Web Push targets. Another person sees neither the conversation nor its Case, flow
run, attachment, file, avatar or reaction and receives `404` with the exact address in hand. A flow execution of a
Case without a conversation stays visible.

`transfer` is the exception to the department visibility of a mutation: any identity with write authority moves
a company conversation (`personal_owner_id` null) outside a member-owned channel to any department of the
organization, even a department the caller does not belong to, while lists and detail stay filtered as above. A
personal conversation or a conversation of a member-owned channel keeps its privacy rule: another actor receives
`404` and the owner of a personal conversation receives `409`.

The queue is a filter, not a table: `queue=true` selects `status = 'transferred'`,
`assignee_id IS NULL` and a `target_department_id` that is not null. `GET /conversations` also accepts
`assignee` (an actor id or `me`), `unassigned`, `department`, `channel`, `status`, `external_peer`,
`q` (client name, phone or summary), `unread`, `line`, `line_owner` and `sort=recent`; `unread` and
`sort=recent` are computed by the server.

`line` splits the list by conversation ownership: `line=company` selects the conversations whose
`personal_owner_id` is null, and `line=personal` selects the conversations whose `personal_owner_id`
is set. Without `line`, every line is listed, as before. `line_owner=me` is only allowed with
`line=personal` and narrows it to the personal conversations whose `personal_owner_id` is the caller.
Any other `line` or `line_owner` value, and `line_owner` without `line=personal`, returns `400` with
the field in the error details. The role and department visibility scope is unchanged and still
applies on top of the line filter. The conversation owner is the only personal owner: a conversation
with `personal_owner_id` null is a company conversation even when its channel is member-owned.

The Console Atendimento list always asks for `line=company`, so its scopes, tab counters and
department view never include personal-line conversations, and the rail Atendimento badge reads
`counts.unread` of that same company scope. The tab title counter keeps every line
(`assignee=me` with `unread=true` and no `line`), so an unread personal conversation still raises
attention there. The rail Internas item carries its own counter: unread personal conversations
(`line=personal&line_owner=me&unread=true`, `counts.unread`) plus the unread of every internal
conversation, refreshed on the same shell events as the other rail counters.

The personal visibility rule reaches the indirect surfaces too. A personal conversation is visible only to
the person in `personal_owner_id`; a manager, an administrator, an org token or another person never reads it
through the Console assistant query tool, the MCP tools (`conversations_list` accepts `line` and `line_owner` like the
REST route), the conversation analytics, the SLA analytics, the operational summary, or the Matrix mirror,
which skips its messages and never creates a room for it. Analytics totals, breakdowns and stale items exclude
personal conversations for everyone. A Console backup omits personal conversations and the rows that belong
to them and records `personal_conversations_omitted`
([backup format](../reference/backup-format.md)); the full server export still carries them.

### Starting a conversation (active contact)

The Console modal and the app sheet share one server flow (`POST …/active-contact/check`, then
`POST …/active-contact`; see [`api.md`](../reference/api.md)). Opening a conversation **sends nothing**:
the conversation opens assigned to the person who opened it, with the composer ready, and the customer
receives nothing until that person sends the first message. The number is verified on WhatsApp outside the
write transaction, and the state is re-read inside it; a failed check creates no conversation and no contact.
Only an identified person with write authority may open one: a reader or a token without a person is
refused (`403 actor_required`, readers `403`).

**Reopen matrix.** "Same conversation" means the same organization, line and normalized number; another
line is always another conversation. History never crosses the personal/company boundary.

| Destination chosen | Already exists | Result |
|---|---|---|
| Department | A company conversation (open or closed, any department) | The same conversation is reused: it moves to the chosen department and is assigned to the opener, history kept |
| Department | Only my personal conversation | A new department conversation is created; the personal history does not travel |
| Department | Only another person's personal conversation | A new department conversation is created, with no hint of the other one |
| Personal | My personal conversation (open or closed) | My conversation is reopened |
| Personal | Another person's personal conversation | A new personal conversation of mine is created, with no hint of the other one |
| Personal | A company conversation | The check preview suggests reopening and taking over the company one (the default); choosing "separate" creates or reopens my personal one instead |
| Any | Nothing | A conversation is created at the chosen destination |

With several company conversations left by older data, the most recent active one wins, or the most recent
closed one when none is active. Taking over a conversation that is open with someone else requires the
version seen in the preview: a stale `expected_version` answers `409 conversation_changed` with the current
state and writes nothing. Repeating the same satisfied request answers the same conversation (`unchanged`).
For a department with an active assistant, the opener may ask to hand the conversation back to **that**
assistant after the first human message (`assistant_after_first_message`); until that message is sent the
opener stays responsible, and a personal conversation never uses an assistant. A colleague target opens the
existing direct internal conversation instead of creating a second one.

**Where the customer's reply lands.** One WhatsApp thread can hide a company conversation and a personal
one on the same line. Inbound routing is evaluated in this order, in the write transaction (full rules in
[`input-and-output.md`](input-and-output.md) §9): (1) the conversation that owns a quoted message;
(2) otherwise the conversation that last **wrote** to the customer (`last_outbound_at`), reopened when
closed; (3) otherwise the company conversation by the standing rules — never a personal conversation on a
company line as the default; (4) when the destination would be a personal conversation of a person who has
left, the company conversation, with any quoted personal text omitted. So with the same number, a customer
reply without a quote goes to whoever wrote last (Sales, then a personal thread: the personal thread; a
personal thread, then Sales: Sales), and a reply quoting the personal thread always goes to that personal
thread. A departed owner's personal conversations stay stored and inaccessible through the application;
changing a line's owner never re-points them.

### 2.1 Preview, tab counters and department counters

Every item of `GET …/conversations` carries the newest message of the conversation:

```json
{"last_message":{"text":"Hello, how can I help?","at":1795300000000,"origin":"agent","author_name":"Bia Attendant"}}
```

`text` is the plain text of the newest message: markdown is removed, whitespace is collapsed and the
result is cut at 160 characters. `at` is the `created_at` of that message. `origin` is `client` for
an inbound customer message, `agent` for the agent, `human` for an attendant, `device` for a message
sent from the connected device and `system` for a system role. `author_name` is the agent or member
display name, `null` when there is none.
A conversation without messages has `last_message: null`.

The page also carries the counters of the tabs, computed over the same role and department scope as
the list:

```json
{"items":[…],"next_cursor":null,"counts":{"all":18,"queue":3,"mine":4,"ai":9,"unread":7}}
```

`all` counts every conversation in the scope, `queue` the queue (`status = 'transferred'`,
`assignee_id IS NULL` and a department), `mine` the conversations assigned to the caller with
`status <> 'closed'` (a closed conversation is no longer with anyone, even though closing keeps
`assignee_id`), `ai` the
ones the agent owns (`status = 'open'` and `assignee_id IS NULL`) and `unread` the conversations with a
message the caller has not read. The counters ignore the tab preset (`queue`, `status`, `unassigned`
and `assignee=me`) and the paging, and honour `channel`, `department`, `assignee` of another actor,
`q`, `line` and `line_owner` and the role/department scope, so they describe what the list can show.

An `assignee` filter (including `assignee=me`) never returns a closed conversation, with or
without an explicit `status`: `assignee=<actor>&status=closed` answers an empty page. The closed
conversation stays reachable with `status=closed` and no `assignee` filter.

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
department of the organization for company conversations; another person's personal conversation is
removed by the personal gate before any counter runs. Archived departments are left out, and a department without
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

One definition of this block differs on purpose from the Inbox one, and the difference is a product
decision, not a defect:

- **`team.mine` uses the same assignment rule as `counts.mine`.** Both count the conversations assigned
  to the actor with `status <> 'closed'`, so `mine` never exceeds `team.count` and a closed conversation
  assigned to the caller is counted by neither.
- **The waiting slot and the waiting signal of the rail share the queue definition.** Both count the
  queue (`transferred`, no assignee, with a department), the same definition behind the Inbox destination
  `/inbox?scope=queue`; the rail splits it by department through `department-counts.waiting`. An open
  conversation without assignee is owned by the agent (`counts.ai`), not waiting for a person, so it
  never raises the amber waiting chip.

The scope is the one of the list and of the department counters: the organization plus the visibility of the
actor. An org token of another organization is `403` and an unknown org is `404`.

**Line scope.** Every conversation counter of this snapshot uses the company line (`line=company` of §2):
a conversation counts only when its `personal_owner_id` is null. Personal conversations
(`personal_owner_id` set, on a company line or on the owner's own line) never count here, in any
block — queue, `oldest_waiting_at`, busiest department, `ai.count`, `ai.by_agent`, `team.count` or
`team.mine` — so each Home card matches the Atendimentos list opened from it (queue, AI and mine scopes,
which always ask for `line=company`). The `channels` block is not a conversation counter and still lists
every integration kind of the organization. A `popbot` conversation has no integration, so it is company
line: when it is assigned to the caller it counts in `team.count`/`team.mine`, exactly as the mine list
(`line=company` with `assignee=me`) shows it. The visibility and role scope above still applies on top of
the line rule.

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
  audit; a later message assigns it to the actor too (the sender becomes the assignee; with no known
  sender the existing assignee is kept). A closed conversation answers `409 conversation_closed`; the
  customer's next message opens a new one.

The outbox item is delivered by the channel loop (WhatsApp, site chat or plugin). The Inbox does not
call the channel directly, and a channel failure stays in the outbox as any agent answer does.

### Sending a file

`POST /admin/v1/orgs/{org_id}/conversations/{conversation_id}/files` sends exactly one file as one
message to a WhatsApp conversation. The body is `multipart/form-data` with `file` (exactly one field),
`client_message_id` (1 to 128 characters) and an optional `caption` (up to 1024 characters). The same
authorization, visibility, `If-Match`, closed-conversation and takeover rules of `POST …/messages`
apply: the first human file transfers the conversation, assigns it to the actor and pauses the agent;
a later one assigns it to the actor (the sender becomes the assignee; with no known sender the current
assignee is kept). Only `channel = whatsapp` accepts files; another channel answers
`409 files_not_supported`.

- **One file, one message.** The file is written to the local copy first and, with `[media]
  backend = "s3"`, put in the bucket. The message (text = caption), the attachment with `stored_at`
  and a `file` outbox item are written in one transaction; delivery uses the normal outbox and the
  configured limit. An Evolution failure leaves the outbox item `failed` and the message and file in
  the conversation.
- **Real bytes.** The route streams the multipart file to a temporary file on disk while receiving
  it, never holding the whole body in memory, counts the streamed bytes (never `Content-Length`), and
  aborts at `max_file_bytes + 1` with `413 file_too_large` and `details.limit_bytes`. A file of
  exactly `max_file_bytes` passes; the limit is `[media] max_file_bytes` (default 104,857,600 bytes).
  The Console pre-checks `File.size` and shows the server reason in the chip when the route refuses
  it.
- **Types.** Images (JPEG, PNG, WebP, GIF), PDF, Office (DOC, DOCX, XLS, XLSX, PPT, PPTX),
  OpenDocument (ODT, ODS, ODP), text formats (TXT, MD, CSV, TSV, JSON, XML, YAML, LOG, ICS, VCF,
  HTML, RTF), audio (MP3, M4A, AAC, AMR, OGG/Opus, WAV, FLAC, AIFF) and video are accepted; the real
  type comes from the content, not the name. Executables, scripts, SVG, archives and a content that
  does not match the extension are `415 file_type_not_accepted`; a missing or empty file is `400`.
  The accepted file is stored with the hashed blob written from the temporary file and, with
  `[media] backend = "s3"`, streamed to the bucket from the stored file.
- **Idempotency.** An identical repetition of `client_message_id` with the same file and caption
  answers `200` with the stored message and `repeated: true`; the same key with another content
  answers `409 idempotency_conflict`.
- **Store outage.** When the media store is unavailable the upload answers
  `503 storage_unavailable` and **nothing** is recorded: no message, no attachment row and no outbox
  item. The Console keeps the failed chip with its retry; a retry after recovery sends the file with
  the same `client_message_id`.
- **Internal chat.** `POST /admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/files`
  has the same fields and limits, but only a participant may upload, the message has no outbox item
  and the internal message JSON carries `attachments`. A file-only message has an empty text and its
  `last_message.text` preview is the file name.

The limit and the store are described in [`configuration.md`](../reference/configuration.md#conversation-media-media-and-medias3);
the inbound path, the download authorization and the reconciler are in §6.

## 4. Takeover, handback and assignment

| Route | Effect |
|---|---|
| `POST …/conversations/{id}/takeover` | `open` → `transferred`, `assignee_id` = actor, version + 1, audit `takeover` |
| `POST …/conversations/{id}/handback` | `transferred` → `open`, `assignee_id` cleared, version + 1, audit `handback`; refused with `409 conversation_without_assistant` on a conversation without an assistant |
| `POST …/conversations/{id}/assign` | body `{actor_id}` or `{actor_id: null}`; writes `assignee_id` and `assigned_at`, version + 1, audit `assign` |
| `POST …/conversations/{id}/transfer` | body `{department_id?, reason, expected_version?}`; status `transferred`, target department swapped, assignee cleared, version + 1, audit `transfer`; a stale `expected_version` answers `409 conversation_changed` with the current conversation and writes nothing |

`takeover` and `handback` require the actor to see the conversation. `transfer` requires write authority and a
company conversation, accepts any department of the organization, and may receive the expected version in the
body (`expected_version`) or in `If-Match`; two concurrent transfers with the same expected version let one win
and refuse the other with `409` without a partial write. `assign` follows the authority:

- a manager assigns anyone, including an actor of another department, or releases the conversation
  with `null`;
- an operator self-assigns only a conversation that has a `target_department_id` the operator belongs
  to, and releases only a conversation assigned to themselves; anything else is `403`;
- a viewer is `403`.

The assignment routes emit both `conversation.updated` and `assignment.changed` with
`{conversation_id, status, assignee_id, assigned_at, actor_id}`. The agent answers again only after
the conversation is `open`; `handback` is what makes that happen.

A conversation of a channel without an assistant arrives directly in the department queue: it is created
`transferred` with no assignee and the channel's active department, so it appears under the `queue` filter and in
`department-counts.waiting`, and it never opens a turn. The attendant works it normally (takeover, reply, transfer,
close and reopen), but `handback` and the manual reopen that would move it to `open` answer
`409 conversation_without_assistant` and write nothing. Closing it and receiving the next customer message reopens
the conversation as `transferred` with no assignee; the manual reopen of a closed conversation also returns
`transferred` instead of `open`. See [`input-and-output.md`](input-and-output.md) §15.

A conversation of a channel owned by a member (an assistant-less channel with `integrations.owner_actor_id`)
is created `transferred`, assigned to that member with `assigned_at` set and `target_department_id = NULL`: it
is not in the department queue, publishes the same events and never opens a turn or an outbox item. An existing
`open` or `transferred` conversation is reused and keeps a reassignment made by an attendant. Closing it and
receiving the next customer or device message, or reopening it manually, returns it `transferred` assigned to
the channel's current active owner; an internal user's reply reopens it assigned to the sender. When the owner
was released (`owner_actor_id = NULL`) or is inactive, reopening leaves it unassigned as on an ownerless channel
without an assistant; `handback` still answers `409 conversation_without_assistant`. See
[`input-and-output.md`](input-and-output.md) §15. Offboarding the owner releases the channel the same way and
leaves the personal conversations with that owner, inaccessible through the application; a new customer message
goes to a company conversation.

### Changing the owner of a channel

`PATCH /admin/v1/orgs/{org_id}/integrations/{integration_id}` changes the owner of a connected channel between an
assistant, a member of the team and nobody, keeps the same Evolution instance, phone and connection state (no new
QR and no Evolution call) and re-points its conversations in the same transaction (body combinations, validation
and the full contract are in
[`api.md`](../reference/api.md#org-level-integrations-and-channels-without-an-assistant)). Changing a channel to a
member owner, or changing the owner or assistant of a member-owned channel, requires the manager authority; a
`PATCH` that changes the owner or assistant refuses `config_json.evolution_instance_name` (`422 validation_error`),
so the instance binding cannot change in the same request. Personal conversations (`personal_owner_id` set) are
never re-pointed by an owner or assistant change: they stay with the previous owner, with state, assignee and
department unchanged.

- **A→B:** non-closed conversations of the integration and their open Cases move to B; state, assignee and
  `target_department_id` stay; each altered conversation gets `version + 1` and one `conversation.updated`.
- **A→none:** non-closed conversations and their open Cases move to the hidden `no-assistant` anchor. Conversations
  in `open` become `transferred` with `assignee_id = NULL`, `assigned_at = NULL` and `target_department_id` equal to
  the channel department; `transferred` conversations keep their state, assignee and target department. Each
  altered conversation gets `version + 1` and one `conversation.updated`.
- **none→A:** non-closed conversations and their open Cases move to A; state, assignee and target department stay;
  `version + 1` and one `conversation.updated` per altered conversation.
- **A→member / none→member:** non-closed conversations and their open Cases move to the hidden `no-assistant`
  anchor, so the channel stops answering with AI. Conversations in `open` and unassigned `transferred` become
  `transferred`, assigned to the new owner with `assigned_at = now` and `target_department_id = NULL`, and land in
  the owner's "Comigo"; `transferred` conversations already assigned to a human keep their state, assignee and
  target department. Each altered conversation gets `version + 1`, one `conversation.updated` and, when its
  assignment changes, one `assignment.changed`.
- **member→other member:** `open` and unassigned `transferred` conversations move to the new owner as above;
  conversations already assigned to a human (including the previous owner) keep their state, assignee and target
  department. The channel stays on the anchor, so conversations already assigned are not rewritten.
- **member→A:** non-closed conversations and their open Cases move to A; state, assignee and target department
  stay; each altered conversation gets `version + 1` and one `conversation.updated`; `owner_actor_id` becomes
  `NULL`.
- **member→none:** conversations stay on the anchor; conversations in `open` become `transferred` with
  `assignee_id = NULL`, `assigned_at = NULL` and `target_department_id` equal to the channel department;
  `transferred` conversations keep their state, assignee and target department.
- **Closed conversations** are not changed, and their Case stays closed with the old agent. The auto-reopen of
  [`input-and-output.md`](input-and-output.md) §9 only reuses a closed conversation whose agent is still the
  integration's current agent: after moving the pointer to another assistant or to/from the anchor (`A→B`,
  `A→none`, `A→member`, `none→A`, `member→A`), the next customer message opens a new conversation, while a
  same-anchor owner change (`member→other member`, `none→member`, `member→none`) leaves the closed conversation
  eligible and the next customer message reopens it to the channel's current active owner (or unassigned when no
  active owner remains). A conversation already pointing to the target owner and state is not rewritten and
  publishes no event.
- The write records the `integration_agent_changed` audit row, an `integration.owner_changed` audit row whenever
  `owner_actor_id` changes, and an `integration.updated` organization event; the per-agent routes keep refusing
  `agent_id` and `owner_actor_id`.
- A turn already in progress finishes with the assistant it started with; the next turn uses the new assistant or,
  on a member-owned channel, no assistant at all.

## 5. Read markers and unread

`POST …/conversations/{id}/read` takes `{last_read_message_id}`; an empty body (or a null id) resolves
to the newest message id of the conversation. The marker is personal: the pair (`conversation_id`,
`actor_id`) in `conversation_reads`, so one attendant does not change what another sees. The marker
only moves forward: a request naming a message older than the stored marker is a no-op, and a marker
whose id is unchanged does not write `read.updated`. The route is allowed for a viewer (personal
marker) and does not write an audit row. An empty conversation with no stored marker records a null
marker with the current time.

Closing a conversation marks every message of it as read, on every close path (manual, by-agent and
automatic by inactivity), in the same write that closes it: the stored marker of each actor who has
one moves to the newest message, and actors known to the organization without a marker on that
conversation (actor profiles, department memberships, participants, readers in the organization, the
assignee, the channel owner, message authors and the actor who closed it manually) receive one at the
newest message. A closed conversation also reports zero unread to any actor, so a conversation closed
before this rule shows no unread while it stays closed. A message received after the close reopens the
conversation and is unread as usual; the messages from before the close stay read for the actors above.
The one residue is an actor with no footprint at all in the harness at close time: while the
conversation stays closed they still see zero unread, but if it reopens before they ever mark anything
read, the pre-close messages count again alongside the new one.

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

Conversation attachments have three origins: a file sent from the Console (WhatsApp or internal
chat), media received from WhatsApp through Evolution, and rows created before the media store
existed. Every attachment keeps the local working copy in the org's blob folder and, with
`[media] backend = "s3"`, is also put in the bucket under
`<prefix>orgs/<org>/attachments/<sha256>`; `attachments.stored_at` records when the object was
confirmed in the store. The local copy is not a second source of truth for the Console: both readers
fall back to it when the store is unavailable or an object is missing.

### 6.1 Accepted types, limits and real bytes

Inbound, every media kind is stored as a real attachment: image, audio and voice note, video and
round video, sticker, and document of any extension up to the limit below. Contact, location and poll
are not files and stay history texts. Outbound, the accepted types are the images, PDF, Office and
OpenDocument formats, the text formats, audio and video listed under "Sending a file" above; executables,
scripts, archives and a content that does not match the extension are refused (`415`). The server detects
the type from the content (the file name only supplies the display name and is checked against the detected
family). Received executables, scripts and archives arrive with the dangerous flag, are never shown inline
or read by the assistant, and are available for download only.

`[media] max_file_bytes` is the single per-file limit, default **104,857,600 bytes** (100 MiB),
configurable from 1 byte to 104,857,600 bytes. It is enforced on the real bytes:

- the Console checks `File.size` before enqueueing the upload;
- both upload routes count the streamed multipart bytes and answer `413 file_too_large` with
  `details.limit_bytes` at `limit + 1`; their body cap is `limit + 1 MiB` for the multipart overhead;
- inbound download skips a file whose declared `fileLength` is above the limit and rejects a decoded
  body above it;
- outbound `sendMedia` refuses a file above the limit before calling Evolution;
- the read route uses the same limit.

Exactly `limit` bytes pass everywhere; `limit + 1` fails everywhere.

### 6.2 Inbound from WhatsApp

The webhook (and the websocket) parses every media kind from `interpret_media` — image, audio and
voice note, video and round video, sticker, and document of any extension — and records the message
and its `pending` attachment in one transaction before answering immediately. A WhatsApp GIF arrives
as a `videoMessage` with `gifPlayback: true` and `mimetype: video/mp4` (Evolution 2.3.7 forwards the
raw Baileys message content; `ptvMessage` is round video and stays a video). That attachment is
converted on download to its first frame as a single-frame `image/gif` through the isolated
`poph-extractor prepare-image gif` (host `ffmpeg`), so the assistant receives it as a customer image
with the GIF first-frame context and the Console/App show the first frame; if the frame cannot be
prepared (missing tool, corrupt file, unsupported codec or too large), the original MP4 is stored as
`video` and the assistant keeps the ordinary video notice. Real GIF images (`image/gif`) keep the
original bytes and follow the same image path with the same context note. The download runs in
the background through Evolution `POST /chat/getBase64FromMediaMessage/{instance}`; the WhatsApp URL,
the thumbnail, `directPath` and `mediaKey` are never persisted or returned. The attachment stores its
safe descriptor atomically with the message (kind, declared size, duration, voice, forwarded); the
worker downloads to a temporary file, stores the local blob, puts it in the media store (with
`stored_at`) and marks the attachment `ready`, publishing `message.updated` from the same
transaction. A media failure never loses the message: the reason is `expired`, `too_large`,
`download_failed` or `storage_low`.

- Retries are scheduled with a growing delay for up to **24 h** and at most **12 attempts**; the
  attempt count is advanced before any failed or rejected download is put back in the queue, and an
  exhausted window or attempt ceiling marks the attachment `failed` with `download_failed` (or
  `expired` when that was the cause) instead of cycling.
- Downloads above **20 MiB** are serialized in the single large-transfer slot of each server, one
  transfer at a time; files at or below 20 MiB keep up to 4 parallel slots. A large file waits for
  the slot **without holding its lease**: the 30-minute lease starts only when the file is admitted
  to the slot and the transfer begins, so queue wait does not consume the lease. An individual
  transfer that runs longer than its 30-minute lease can still have its completion rejected; the
  attempt guard then advances the count and schedules a retry or marks the attachment `failed` as
  above.
- When the media store is unavailable the local copy is kept, the attachment is marked `ready` with
  `stored_at = NULL`, and the reconciler uploads it after recovery.
- Contact, location and poll remain history texts (`[The customer sent a contact…]`,
  `[The customer sent a location…]`, `[The customer sent a poll…]`). File messages no longer carry a
  fixed `[The customer sent…]` text.
- Before a download above 20 MiB (or of unknown declared size) the worker checks free space; below
  10 GiB it waits with `storage_low` and a retry, and `poph doctor` warns. Device media keeps the echo
  protection and the AI pause, and its descriptor is persisted in the same transaction after the echo
  decision.

**Evolution 2.3.7 measured rule (ARQ-00).** A document sent with `mediatype = "document"` preserves
the exact source bytes and requires a `fileName` for base64 requests; a file sent with
`mediatype = "image"` is re-encoded to JPEG by Evolution 2.3.7 and is not byte-preserving. The client
therefore sends a WhatsApp file as `document` whenever the exact bytes matter. A document near the
100 MiB limit may make the Evolution download fail or take minutes; the client allows a 600-second
attempt with a 960-second budget and one retry on transient failures. Text extraction reads at most
50 MiB per file and cuts at 60,000 characters; a larger file still arrives and is marked
`extraction_status = "failed"` with reason `too_large`.

### 6.3 Download and authorization

`GET /admin/v1/orgs/{org_id}/conversations/{conversation_id}/attachments/{attachment_id}` requires a
bearer identity of the org and the conversation visibility of §2; an internal conversation requires
participation (§8). Another organization, another conversation, an invisible conversation or a
non-participant answers `404`. A viewer reads and downloads but cannot upload. `exp` and `sig` are
optional: when either is sent the signature must be valid, otherwise the route answers
`403 invalid_signature`; the Console uses the bearer fetch and does not need `POPH_MEDIA_SIGNING_KEY`.

Bytes come from the store when `stored_at` is set, falling back to the local copy when the object is
missing or the store is unavailable; otherwise they come from the local copy, falling back to the
store. Both sources are streamed. The response keeps the content headers (`Content-Type`,
`Content-Length`, `Content-Disposition`, `Accept-Ranges`, `ETag`, `x-content-sha256`, `nosniff`, the
restrictive CSP and `private, max-age=0`). Only common images (JPEG, PNG, WebP, GIF), PDF and
`audio/*` are displayable and served `inline`; everything else, including HTML, SVG, executables,
documents and text, is served as `application/octet-stream` with `Content-Disposition: attachment`,
and a `dangerous` attachment is never displayable. A single `Range` header answers `206` with
`Content-Range` and the range length, or `416` with `Content-Range: bytes */total` when invalid or
outside the stored length; access and signature checks run before range handling. The Console
fetches the bytes with its bearer token and renders them from a `blob:` URL; it never receives a
WhatsApp URL or a presigned bucket URL. The signed URL path remains for integrations that already
use it.

### 6.4 Reconciliation and sweep

A server task uploads attachments whose `stored_at` is `NULL` and whose local copy exists: it runs on
start and then every 5 minutes, handles at most 50 rows per pass, one at a time, marks
`stored_at` only after the store confirmed the put, and stops the pass on a store error, retrying in
the next one. It also covers rows created before the instance switched to S3. The metrics are
`poph_media_pending_uploads` and `poph_media_uploads_total{source="reconciler",outcome="ok|error"}`.

Once an hour, per existing org, it lists `orgs/<org>/attachments/` and deletes objects whose hash no
attachment row of the org references and whose `LastModified` is older than one hour (following
retention). The list of an org is assembled in memory, so a very large org uses memory proportional
to its object count during the sweep. The sweep only walks orgs that still exist in the Harness:
objects under the prefix of a deleted organization are not swept automatically. The configured
`[media.s3] prefix` must end with `/` to keep the `orgs/` namespace; without the slash the keys are
concatenated directly.

### 6.5 Failure semantics and privacy

- Store down: a Console upload answers `503` and records nothing; an inbound message is recorded and
  reconciled; a download falls back to the local copy.
- Evolution down: the outbox item of a sent file becomes `failed` after the configured attempts and
  the message and file stay visible; a later retry is an operator action.
- Inbound failure: the message always exists. The attachment carries `media_state` (`pending`, `ready`,
  `failed`) and `media_reason` (`expired`, `too_large`, `download_failed`, `storage_low`); reading and
  transcription failures are separate fields and never remove the file. Only contact, location and poll
  arrive as history texts.
- Logs carry org, conversation, attachment id, size, detected MIME, outcome code and latency. They do
  not carry file names, captions, phone numbers, JIDs, WhatsApp media URLs, `directPath`, `mediaKey`,
  bucket credentials or any secret. The API returns no WhatsApp media URL either. A conversation may
  expose the pre-existing `metadata.remote_jid` (a chat JID, not a media URL) from the inbound event;
  that field is outside the attachment and media contract.

### 6.6 What the assistant receives: reading, images and transcription

After the download, the processing worker reads the file and transcribes the audio, then publishes
`message.updated` (ids only) so the Console and app refresh the card without a reload. The assistant waits
for reading and transcription up to 90 s from arrival before answering; after that it answers knowing the
content is not available yet, and no second automatic reply is sent when it lands later.

- **Reading.** Extracted text (at most 60,000 characters per file, 120,000 per answer, newest first) reaches
  the assistant inside an untrusted-data block with its status: `ok`, a recorded reason (`password`,
  `damaged`, `timeout`, `too_large`, `no_text`, `unsupported`, `dangerous`), or a partial-reading mark when
  cut. A password, damaged or scanned PDF therefore arrives as a file the assistant cannot read, and it says
  so instead of inventing content. Scanned (image-only) PDFs are not read in this delivery.
- **Images.** The newest images have priority (at most 8 per answer). A large image is reduced to at most
  2048 px on the longest side only for the model call; the stored original is intact. With
  `[llm] vision = "auto"` the provider's model list decides; without vision the assistant is told an image
  arrived that the model cannot see.
- **Transcription.** Every WhatsApp audio up to 2:00 — `round(duration_ms / 1000) <= max_seconds`, measured
  duration first — is transcribed when `[transcription]` is configured (voice notes, attached audio,
  forwarded audio, company and personal lines, conversations without the assistant, and device-sent audio).
  The screen shows the transcript under the player; the assistant receives it as customer text under a
  header such as `[The customer sent an audio of 0:42. Automatic transcription, it may contain errors:]`.
  Audio over 2:00 makes no provider call (`transcription_status = "too_long"`); failures end as `failed`,
  `unsupported`, `disabled` or `empty`, and the audio still plays. Turn `[transcription]` off to stop the
  calls — see [`configuration.md`](../reference/configuration.md#audio-transcription-transcription) for the
  provider contract, privacy and cost fields.
- **Outbound audio.** MP3, M4A, AAC, AMR and OGG/Opus leave as playable audio (`mediatype: audio`); WAV,
  FLAC and AIFF leave as documents, because phones may not play them as audio. A media send that times out
  is not resent automatically: the server waits up to 5 minutes for the WhatsApp confirmation and then
  shows "Send not confirmed" with a resend button, so a large file cannot arrive twice by itself.

### 6.7 Migration, backup and rollback

Migration `0039_attachment_storage` is additive: it adds `attachments.stored_at` and the partial
index `ix_attachments_unstored` on `created_at WHERE stored_at IS NULL`. The previous binary opens
the migrated database; the backup format version is unchanged, but the serialized `attachments`
rows now include the nullable `stored_at`. A backup made before the migration has no `stored_at`
value and imports into the migrated schema as `NULL`, so the reconciler uploads those rows; a backup
taken after 0039 carries the column and is refused by a binary whose schema predates it as a file
from a newer version. A restore needs the local blobs (the bucket is not part of the org backup)
for the attachment content. Rollback is the previous binary plus `[media] backend = "disk"`: the
rows and local copies remain and the bucket objects are kept; use a pre-upgrade database backup as
the restore point for the previous binary and do not delete the bucket as part of a rollback.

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
| `contacts.changed` | a channel or org contact list changed (sync, address-book event, inbound message or refresh) | `scope` (`org` or `channel`), `integration_id` (or `null` for org scope); at most one per 5 s per channel, and for a personal line only its owner receives it ([Contacts](contacts.md)) |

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
| `POST /internal-conversations/{id}/files` | one multipart file (§3 and §6); participant only, no outbox, message JSON with `attachments` |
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
| `POST …/push/subscriptions/lookup` | body `{endpoint}`; `{registered, id}` for the calling actor in this organization |
| `POST …/push/subscriptions/remove` | body `{endpoint}`; removes the calling actor's subscription for the endpoint; `204`, also when absent |
| `POST …/push/test` | body `{endpoint}`; sends one test notification (`kind: "test"`, `url` to the Console inbox) to the calling actor's subscription; `{delivered, status, reason}` with `ok`, `expired`, `rejected`, `unreachable` or `not_registered`; `429` once per actor every 10 seconds and `503 push_disabled` without a key pair |
| `DELETE …/push/subscriptions/{id}` | removes the subscription of the actor; `204`, `404` for another actor |
| `GET …/notifications/events/{seq}` | `{notify: false}` or `{notify: true, notification: {...}}` for the event and the calling actor, with the same target rule and payload as Web Push; works without VAPID and answers `{notify: false}` for an event of another organization, an unknown sequence, a non-notifying kind or a non-target actor |

The targets of a conversation are its assignee, the owner of its member-owned channel, the members of its
target department and the internal-chat participants; a personal conversation notifies only its owner.
A closed conversation is excluded; an internal-chat
conversation carries the closed status in its row and stays eligible through its participants. The endpoint is
a capability URL: it travels only in request bodies, never in paths, logs or error messages. The notification
carries the department and the channel, or only the channel when there is no department, never the customer
name or the message text.
A customer-channel event triggers it only for an inbound message not written by the subscriber; an
internal-chat message triggers it for any participant except its author, and an assignment triggers it
only for the new assignee and never for the actor who made the change; returning a conversation to the
queue sends no push. On a member-owned channel, an operator who is neither the owner nor the assignee
of a company conversation is not a target even if they belong to a department, and a personal conversation
pushes only its owner.

The worker reads `org_events` from its cursor and delivers concurrently up to eight requests in flight
per batch, at most one per endpoint at a time, so a slow endpoint cannot occupy every slot or hold the
others. The cursor advances per event; a store error is logged and skipped and never causes earlier
pushes of the batch to be sent again. Each request carries `Urgency: high` and a `Topic` derived from the conversation id (hex without
dashes, at most 32 URL-safe characters) so push services collapse pending duplicates, and a VAPID JWT
signed per request with `exp` one hour ahead. Delivery logs carry the HTTP status code and the push
service host only, with a distinct reason for `400`, `401`, `403`, `413`, `429` and `5xx`, never the
endpoint path, query or keys. A `404` or `410` removes the subscription row; any other failure leaves
it in place.

## 10. Configuration and limits

- `[auth].mode` chooses the identity: `token` keeps the administrative token, `external` trusts the
  configured issuer and `token+external` accepts both while an installation migrates.
- `[media] max_file_bytes` (default 104,857,600; range 1 to 104,857,600), `[media] backend`
  (`disk` or `s3`) and `[media.s3]` (endpoint, region, bucket, prefix, path style and the names of the
  credential variables) are described in
  [`configuration.md`](../reference/configuration.md#conversation-media-media-and-medias3). With
  `backend = "s3"` a missing credential variable refuses startup by name; a failing `HEAD bucket`
  only logs an error and leaves uploads at `503` until the store recovers. The server still starts
  and the inbound path continues on the local copy.
- `POPH_MEDIA_SIGNING_KEY` signs the attachment URLs; exp/sig are optional and the Console does not
  need the key. Without it the route serves bearer downloads and only a request that sends `exp` or
  `sig` is `403`.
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

An inbound individual message also creates or updates the sender's channel contact in the same transaction that
stores the message, and the org contact when the channel belongs to the company; a failure there never loses the
message. Active contact is the one outbound-first exception: after the number is verified on a company line,
the org contact is created in the same transaction that opens the conversation — also when the destination is
personal — with no author, date or link to that conversation; a member-owned line ("My WhatsApp") never
creates an org contact. The contact rules themselves are in [Contacts](contacts.md).

## 12. Contact avatars

A WhatsApp contact or account picture is cached by the Harness and served through the authenticated admin API; the
browser never talks to a WhatsApp host. The picture appears only when `channel = "whatsapp"` and the conversation
has an integration and a non-empty peer. The scope and limits are in the
[Evolution guide](../guides/whatsapp-evolution.md#contact-and-account-avatars) and the settings in
[`configuration.md`](../reference/configuration.md#contact-avatars).

- **Where it shows.** External faces are plain: the photo or the initials only, with no colored identity
  ring. Internal users keep their colored identity ring (`members` purple), and assistants keep a colored
  ring drawn from their configured border color: each assistant can upload a custom photo and pick one of
  eight border colors (blue by default), and the custom photo inside the chosen ring shows everywhere the
  assistant appears — the control strip, the assistant's own messages and streaming reply, and the right
  panel owner card — while the initials stay inside the same ring when no photo is uploaded. An
  `agent.avatar` event patches the open conversation and invalidates the cached photo for that assistant,
  so a change made elsewhere appears in place without a reload; conversations of other assistants are
  untouched. The browser only ever loads the photo through the authenticated API as a `blob:` URL.
  - Conversation list row (32 px) and conversation header (36 px desktop, 32 px phone): the contact's picture
    as a plain avatar with no ring; for a group conversation, the group picture, also plain. Site customers are
    plain in both places too.
  - Message head (24 px): `in` messages are plain — a 1:1 WhatsApp conversation uses the contact picture without
    a ring, and site or group-participant messages keep their initials without a ring and never fetch a photo.
    `origin = device` messages use the connected account picture and keep the `members` ring; operator
    and system messages keep their initials and colored rings, and agent messages show the assistant's
    custom photo (or initials) inside its configured border-color ring.
  - Reaction sheet: external reactors (`contact` and group `participant`) are plain, with initials only; the
    connected account (`account`) keeps the `members` ring.
  - Internal chats, the control strip, the right panel, the mobile bar and every other internal or assistant
    surface keep the colored identity rings unchanged.
  - The photo is inside the existing `SofaAvatar` box with `object-fit: cover`, decorative `alt=""` and the same
    sizes as today; loading, missing, failed or expired pictures show the existing initials with no layout shift.
    Both themes use the existing tokens and no new colours, copy keys or primitives; the plain treatment removes
    the border, padding and background in dark and light themes alike, so the image or initials fill the box.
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
  department, an operator outside the conversation's department who is not its assignee, another person's
  personal conversation, and non-WhatsApp or foreign conversations answer `404` and receive no event. The route, headers, payloads and event are in
  [`api.md`](../reference/api.md#contact-avatars).
- **Isolated proof.** `python3 scripts/avatars-sim.py --binary <poph> --out <dir>` runs the full SIMULATED proof:
  fake Evolution, fake CDN and fake LLM against the real binary and real Console, genuine webhook seeding, live
  arrival, list/header/history, LID and alias lookups, device account picture, group fallback, site/internal
  unchanged, latency and call counts, failures and backoff, organization/department/integration isolation, browser
  network and CSP, controlled-time day-14/day-20 and picture swap, keyboard, layout stability and dark/light
  screenshots at 1440, 768, 390 and 320. It exits 0 only when every scenario passes and leaves `report.json` and
  SIMULATED screenshots in the output folder; no real data, number or service is touched.

## 13. Automatic close

The server can close the conversations whose customer went quiet, on its own periodic cycle inside
`poph serve` (`crates/poph-server/src/auto_close.rs`). It is off by default; the `[auto_close]` keys,
defaults, ranges, excluded channels and environment overrides are in
[`configuration.md`](../reference/configuration.md) (Automatic close section).

- **Rule.** Every `interval_minutes` (default 20) the cycle walks each org of the local database and closes
  at most `max_per_cycle` (default 500) conversations in total, oldest customer message first; the remainder
  waits for the next cycles. A conversation closes when its newest customer message (`in`/`user`) is older
  than `inactivity_minutes` (default 60) and the guards hold: the customer is not waiting for a first reply
  (an outgoing message exists at or after that newest customer message), no human or device outgoing message
  and no assignment inside the inactivity window, no running turn and no pending or sending outbox item, and
  the channel is configured (default `whatsapp`) and never one of `internal`, `assistant`, `test` or `site`.
  The full predicate is in [`data.md`](../reference/data.md) (Cases and the service timeline). Each close
  re-evaluates the predicate inside its own write transaction, so a customer message stored after the
  selection still prevents the close. Cycles never overlap, and the first cycle runs only one full interval
  after boot, which lets the turn loop drain a backlog left by a long stop. At shutdown the handle is aborted
  after the HTTP server drains; because each close is atomic in the single writer, an abort between closes
  leaves no partial state.
- **Effects.** The close goes through the same shared path as the manual close: status `closed`, version
  incremented, every message marked read for every actor (§5), the Case closed with `closed_by = 'system'` (active flow executions abandoned), a
  `system`/`auto_close` audit row and one `conversation.updated` event, so the list, the counters (`counts.mine`
  already excludes `closed`) and an open conversation in the Console reflect it at once. **No message is sent
  to the customer**: automatic close creates no outbox item, no message and no push. `closed` is not terminal:
  the customer's next message reopens the same conversation (and its Case) on the WhatsApp intake path — see
  [`input-and-output.md`](input-and-output.md) §9 — and the fresh customer message keeps the next cycles from
  closing it again.
- **Operation.** Enable, tune or disable with `[auto_close]` in `poph.toml` or the auto-close variables
  of the `poph serve` process environment and a restart — nothing to rebuild, and no per-org
  configuration. In a container the variables go in the container environment and the cycle logs go to
  `docker logs`; under systemd they go in the unit environment and the logs go to `journalctl`. At boot the
  server logs the effective interval, inactivity and channels once, or `auto close disabled`. A cycle logs at
  `info` only when it closed something or hit a failure (`closed`, `candidates`, `orgs`, `duration_ms`,
  `capped`); an empty cycle stays at `debug`, and a per-org failure logs a warning with the org and an error
  code while the cycle moves on. The logs carry no message text, phone or name. Progress is on `/metrics`
  (`poph_auto_close_conversations_total`, `poph_auto_close_cycles_total`,
  `poph_auto_close_cycle_failures_total` for cycles that ended with at least one failure, and
  `poph_auto_close_last_cycle_duration_seconds`). To audit past closes, query `audit_log` for
  `actor_kind = 'system'` and `actor_id = 'auto_close'`.

## 14. Message replies

A **reply** quotes one earlier message. The replying message carries a quote block between its header and
its content; the block never contains another block. The Harness stores a summary of the quoted message —
author, kind, text (at most 600 characters), duration, file name, mime type, a protected flag and a
thumbnail in base64 (at most 16 KiB decoded; one page of messages carries at most 1 MiB of base64
thumbnail data, newest first, and the rest return without a thumbnail). The block stays readable after
the original is deleted or expires; only its thumbnail goes away when the original attachment expires.
When the original is in the same conversation, the summary comes from the Harness record, not from what
the channel sent, so a customer cannot put words in an agent's mouth through a forged quote. The stored
form and its rules are in [`data.md`](../reference/data.md) §13.

Every message that answers another one reports a `state`: `linked` (the original is in this conversation
and the block jumps to it), `missing` (the original was in this conversation and is gone), `other_conversation`
(the original belongs to an earlier conversation of the same contact) or `other_chat` (the original
belongs to another chat on the channel, or to a status). Only `linked` carries the internal
`message_id`. Outbound replies also carry a `delivery`: `pending` while sending, `sent` when the quote
went out on the channel, `skipped` when the message was delivered without the quote — the bubble then
shows "Sent without the quote on WhatsApp". Received and internal replies have no delivery state
(`null`). An original that arrives after the reply links late: the block starts jumping without a reload.

**Sending.** Any of the four send routes (customer text and file, internal text and file) accepts an
optional `reply_to_message_id`; the quoted message must belong to the same organization and conversation
and be visible to the caller, and system, tool and definitively-failed messages cannot be quoted. The
contract, its errors and the `can_reply`/`reply` response fields are in [`api.md`](../reference/api.md).
The outbox item stores only the internal id of the quoted message; the external address is resolved
from `message_channel_refs` at send time, so a retry keeps the quote even when the quoted message was
still queued at send time. When no external address exists at send time the message still goes out, the
delivery is marked `skipped` and the bubble warns. With several files, only the first one carries the
quote; the client sends `reply_to_message_id` on that upload only.

**Choosing a message to quote.** In the Console: the hover or focus actions next to a bubble (menu:
Reply, React, Copy text), a double-click on the row space outside the bubble, or `Alt+R`, which quotes
the focused message or, from the composer, the latest received quoteable one. A banner appears inside
the composer frame, focus moves to the field, and sending attaches the quote. `Esc` closes an open menu,
emoji list or dialog first and only then cancels the quote; the typed text is never deleted. The draft
(text plus quote) is kept per conversation and the quote is cleared only after the send is accepted; if
the target disappeared meanwhile, the banner closes, the text stays and the Console advises that the
message being replied to no longer exists. In the app: swipe the bubble right (the gesture starts after
12 px sideways, gives up past 10 px vertical, follows to at most 72 px and arms at 56 px with a light
haptic; it does not start on the audio bar or on the 24 px left edge reserved for the system back), or
long-press (450 ms) for a sheet with Reply and Copy text; the bubble also exposes a Reply accessibility
action. The banner sits above the composer bar, Android back closes the sheet, then the keyboard, then
leaves the conversation keeping draft and quote, and a failed send retries with the same quote. Internal
chats use the same mechanism and the same block in direct and group conversations; in the Console the
internal bubbles offer Reply and Copy text with no reactions, and the mobile internal thread does not
render quotes yet, although the API fields are the same. Tapping or clicking a block jumps to the
original when `linked` (scroll, focus, 1.6 s highlight; instant movement under reduced motion) and
shows an explanatory notice for the other states. A channel that does not declare reply support shows
no Reply action (`can_reply` false, or absent on an older server) while received quotes still render.
For the assistant, the model history gains one line before the text — `[In reply to your message: "..."]`,
`[In reply to the team's message: "..."]` or `[In reply to an unavailable message]`, at most 280
characters with quotes, brackets and line breaks neutralized — while risk analysis and knowledge search
keep receiving the plain text. What a channel must declare and send is in
[`channel-contract.md`](../reference/channel-contract.md) and [`plugin-protocol.md`](../reference/plugin-protocol.md).
