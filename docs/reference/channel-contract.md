# Channel contract (integration) and turn events

> Describes what exists in the code today. The source of the types is
> `crates/poph-types/src/integration.rs`; the external-process plugin protocol is in
> [`plugin-protocol.md`](plugin-protocol.md); the full example is in [`channel-plugin-example.md`](../guides/channel-plugin-example.md).
> If the code changes, this document changes in the same commit. Section 7 lists what **does not exist** and
> would be needed for a channel that observes the conversation (the Matrix case); it is a survey, not a decision.

## 1. Roles

A **channel** is the customer's end: messages arrive from there and the reply goes back there. There are two
kinds today, with the same contract:

- **Native:** WhatsApp through EvolutionAPI (`crates/poph-evolution`), a Rust module that implements the
  `Integration` trait.
- **External process:** any program that speaks the JSON-lines protocol over stdio, supervised by
  `poph-plugins`. The `poph-plugin-eco` plugin is the model.

Each integration belongs to **one agent** (`integrations.agent_id`) and to an org. The protocol version is
`PROTOCOL_VERSION = 1`; a difference in the handshake is refused.

## 2. Manifest

The channel describes itself in the handshake (`Manifest`). The wire names below are the serialized keys and do not change:

| Field | What it is for |
|---|---|
| `name`, `kind`, `version`, `protocol` | identification; `kind` is the same as in the `integrations` table |
| `capabilities` | `text`, `image_in`, `file_in`, `file_out`, `typing`, `read_receipt`, `contacts`, `start_conversation`, `reply` (absent = false). `contacts` means the channel can feed contact observation batches (the server-side `ContactObservation` batch of [`contacts.md`](../concepts/contacts.md)); `start_conversation` means it can reach a peer that has never written, after the server's peer verification; `reply` means the channel can quote messages (see Replies in §3) |
| `limits` | `max_attachment_bytes` (default 16 MB; plugin channels only — the native WhatsApp channel is governed by `[media] max_file_bytes`, default 100 MiB, in [`configuration.md`](configuration.md#conversation-media-media-and-medias3)), `max_text_bytes` (0 = no declared limit), `accepted_kinds` |
| `configuration` | JSON Schema of the configuration form (the Console draws it from this) |
| `secrets` | JSON Schema of the secrets the operator fills in |

Secrets travel only in the handshake and never in an event, command, error or log. The server does not keep the
manifest: it asks the plugin declared in `[plugins].integrations` and keeps the result in memory
(`plugin-protocol.md` §8.1).

## 3. Input: `InboundEvent`

What the channel delivers to the Harness:

| Field | Meaning |
|---|---|
| `integration` | integration that received it |
| `external_id` | id of the message in the channel; **idempotency key** (required) |
| `peer` | the other party: phone, jid, room (required) |
| `sender` | who wrote it, when different from `peer` (group) |
| `text` | text received; empty when it is only an attachment |
| `attachments` | list of `InboundAttachment`: `blob` (already stored: name, mime, sha256, size) or `bytes` (base64 in the event) |
| `occurred_at` | ms since the epoch (required, positive) |
| `metadata` | channel data without a field of its own (mentions) |
| `reply` | `InboundReply` when the message quotes another one; absent when it does not (see Replies below) |

`InboundEvent::validate` refuses an event without `external_id`, without `peer`, without a time, or with an invalid
attachment (sha256 that is not 64 hex characters, zero size, no name or mime).

**Customer name (`push_name`, MX-32).** The WhatsApp plugin puts the contact's name in
`metadata["push_name"]` when the message is from an individual contact received: it is not sent for a message
we sent (`fromMe`, which carries the instance owner's name) nor for a group (which carries the name of whoever
wrote it). Without the field, the conversation keeps the name it already had. The field is not part of
`InboundEvent` as a field of its own, so the channel contract does not change. It is written by
`receive_from_channel`, inside the message transaction (`data.md`, migration `0008`), and not by
`ConversationChannel`: the WhatsApp webhook does not go through it.

**What the Harness does with it** (`input-and-output.md`): it writes the message and the `inbox` item in one
transaction, with the unique key `(integration_id, external_message_id)`; a duplicate returns success without a
second turn; the OK to the channel only goes out after the commit. The `inbox` item stores only
`{conversation, message}` (`EventEntry`); the content is in `messages` and `attachments`. The item is only
completed when the turn ends, so a failure in the middle makes the dispatch repeat (at least once).

### Replies

A channel that can quote declares `capabilities.reply` (absent or `false` by default, and omitted from the JSON
when `false`). Adding `reply` does not change `PROTOCOL_VERSION` (still 1): every `reply` field is optional, is
omitted when empty, and a payload from before the field existed parses with no reply.

`InboundEvent.reply` (`InboundReply`) is present only when the message quotes another one. `external_id` (the
quoted message's id in the channel) is required; the rest is optional: `peer` (the quoted message's conversation,
only when it is not this conversation), `from_account` (the account itself sent the quoted message),
`author_address` and `author_name`, `kind`, `text`, `duration_ms`, `file_name`, `mime`, and `thumbnail`
(`{mime, data}`, base64, at most 16 KiB before encoding). `kind` is one of `text`, `image`, `video`, `gif`,
`sticker`, `voice`, `audio`, `document`, `location`, `contact`, `poll`, `other`; an unknown value reads as
`other`. `text` holds at most 600 characters. `InboundEvent::validate` refuses a reply past either limit.

`SendText.reply` and `SendFile.reply` are `OutboundReply`: the same content fields, plus `external_id`,
`chat_address` (the quoted message's conversation address, instead of `peer`), `author_address` and
`from_account`. A quoted command goes only to a channel that declares `capabilities.reply`; every other channel
receives the plain command, unchanged. The full wire contract is in [`plugin-protocol.md`](plugin-protocol.md).

What the server does with a reply, beyond the wire fields above:

- **Inbound is stored in isolation.** The message is written first and the quote in a savepoint after
  it: a quote that fails validation or storage loses only the quote, never the message or its turn.
  The channel should still cap its own summary (600 characters, 16 KiB decoded thumbnail, with a
  mime type whenever a thumbnail is sent), because `InboundEvent::validate` refuses a past-limit
  reply outright on the plugin path. Inbound quotes are stored and shown even when the channel does
  not declare `reply`; the capability gates new quotes, not received ones.
- **A linked quote is re-summarized from the local record.** When the quoted message exists in the
  same conversation, author, kind and text come from the stored message, not from the inbound
  summary. When the original belongs to another conversation of the same contact, only the received
  summary is kept (`scope = chat`) and no internal id is ever exposed; a quote from another chat on
  the channel (`scope = elsewhere`) never links. An original that arrives later links pending
  quotes once, and the clients refresh that message through the usual `message.updated` event — no
  extra channel traffic.
- **Outbound is resolved at send time.** The outbox item stores only the internal id of the quoted
  message. When the item is processed, the server resolves the external reference and builds
  `OutboundReply` from the stored summary: `external_id` and `chat_address` always present,
  `author_address` when known, content fields as stored (an empty text stays absent; kind `other`
  is omitted on the wire). A retry resolves again, so the quote survives the original still being
  queued. When no external reference exists, the server sends the plain command and records the
  delivery as skipped; the channel never sees a half-built quote.
- **Only the first piece quotes.** With several files the client puts the target on the first upload
  only, and a text split into pieces quotes on the first piece. One command, one quote.

**Checklist for a new channel.** Someone implementing replies from this document alone needs to: (1)
declare `capabilities.reply: true` in the manifest; (2) read the quote out of every inbound payload
shape the channel produces and fill `InboundEvent.reply` (required `external_id`; `peer` only when
the quoted message lives in another conversation; `from_account` when the account itself sent the
quoted message); (3) summarize the quoted content — kind, text or caption, duration, file name, mime
type and, when available, a thumbnail within the limits above; (4) accept `OutboundReply` on
`send_text` and `send_file` and render the quote from those fields, tolerating a summary that holds
little beyond the id; (5) keep the plain path identical when `reply` is absent. The native WhatsApp
channel is the worked example ([`whatsapp-evolution.md`](../guides/whatsapp-evolution.md)); the plugin
wire shapes are in [`plugin-protocol.md`](plugin-protocol.md).

### Unsupported WhatsApp content

Audio, video, sticker, contact, location and poll are **not downloaded**. The webhook
(`poph-evolution`) writes the message with a fixed history text, so the agent knows the customer sent
something and can ask for text; `UnsupportedContent` (`poph-types`) owns those texts, because the Matrix
mirror (`poph-matrix`) recognises them too. Product decision A, 22/11/2026, copies POP Atende
(`core/conversations/whatsapp_media.py`): the same texts, with one exception — the poll is labelled
"a poll" instead of "a message of an unsupported type".

| Type | History text |
|---|---|
| audio | `[The customer sent an audio, which the system cannot open]` |
| video | `[The customer sent a video, which the system cannot open]` |
| sticker | `[The customer sent a sticker, which the system cannot open]` |
| contact | `[The customer sent a contact, which the system cannot open]` |
| location | `[The customer sent a location, which the system cannot open]` |
| poll | `[The customer sent a poll, which the system cannot open]` |

In the Matrix room the mirror replaces that text with an `m.notice` — "The customer sent an audio. This type of message is not supported yet." — only when the text matches **exactly**: any difference (space,
punctuation, case) makes it ordinary text. Known limit: a customer who types exactly one of these bracketed
sentences sees the `m.notice` in place of the text, because there is no message-type column to tell the two
apart.

## 4. Output: `OutboundCommand`

What the Harness tells the channel to deliver. Every command carries an idempotency key `turn_id:seq` (except
presence).

| Command | Fields | Note |
|---|---|---|
| `send_text` (`SendText`) | `idempotency`, `peer`, `text`, `reply?` | on WhatsApp, text longer than 4000 characters is cut with `…`, in a single message |
| `send_file` (`SendFile`) | `idempotency`, `peer`, `name`, `mime`, `size_bytes`, `sha256`, `blob_ref`, `caption?`, `reply?` | only files from the agent's library (D13); `blob_ref` is `<org>/<sha256>` |
| `set_presence` (`SetPresence`) | `peer`, `state` (`typing` or `paused`) | |

States of an `outbox` row: `pending`, `sending` (saved **before** calling the channel), `sent`, `failed`. On
resume, what was left in `sending` is sent again: this is the only situation in which the customer can receive a
duplicate (D11). Default backoff 500 ms × 2 up to 60 s.

## 5. State, health and the trait

The channel reports changes with `StateEvent`: `connected`, `disconnected`, `qr`
(code and expiry) and `error` (error: code, message, whether to retry). The health question returns
`Health { ok, detail }`.

The trait that both kinds of channel implement:

```rust
pub trait Integration: Send + Sync + 'static {
    fn manifest(&self) -> Option<Manifest>;          // empty before the handshake
    fn state(&self) -> IntegrationState;             // Starting, Ready, Restarting, Down, Closed
    fn send_text(&self, command: SendText) -> CommandFuture;
    fn send_file(&self, command: SendFile) -> CommandFuture;
    fn set_presence(&self, command: SetPresence) -> CommandFuture;
    fn health(&self) -> HealthFuture;
}
```

Whoever receives what the channel produces implements `EventSink::receive(IntegrationEvent)`, with
`IntegrationEvent::Inbound(InboundEvent)` or `IntegrationEvent::State(StateEvent)`. The call is synchronous on
purpose: the receiver enqueues and returns. The ready connection between the contract and the queues is in
`poph-agent/src/queue_integration.rs` (`InboxChannel`, `SendByChannel`).

Supervision of an external plugin: a size limit per line, a timeout per command, restart with backoff and a
failure limit; a plugin that hangs, crashes or emits garbage does not bring down the server or the other
integrations (`plugin-protocol.md` §5).

## 6. Turn events

`TurnEvent` (in `poph-agent/src/turn/mod.rs`) is what the turn reports to whoever follows it: `Started`
(start), `Text` (pieces of the reply), `Base` (retrieved sources), `Tool` (tool name and round),
`Handoff` (department, risk type, whether guidance was sent) and `End` (end: state and reason).

- They are delivered to an `Observer` **inside the process**. On the integration side (WhatsApp, plugin) the
  observer is null: the reply goes out through the `outbox`. In the Console test chat, the events become SSE
  (`start`, `text`, `base`, `ferramenta`, `transferencia`, `end`; contract in [`api.md`](api.md)).
- What is **recorded** and can be queried later: `messages`, `turns` (Jev decisions, timings, tokens, tools),
  `conversations.status` and `target_department_id`, `audit_log`. The API reads it through
  `GET /admin/v1/orgs/{org}/conversations`, `…/{id}`, `…/{id}/messages`, `…/{id}/turns`, and reopens through
  `POST …/{id}/reopen`.

## 7. What an observing channel (Matrix) would require and does not exist today

> Note: the bridge that lets the Element read and close POP Harness conversations through the Python
> backend (repasse) is not an observing channel and is not described here. See
> [`python-handoff.md`](../project/history/python-handoff.md).

Survey done by reading the schema and the code on 21/11/2026. The direction approved by the maintainer: a
removable module in a separate crate, with few changes to the core, and a second integration role, that of
observer of the conversation. **None of this is specified or implemented.**

1. **There is no way to send events out of the process.** `EventTurn` only reaches observers in memory. For a
   module in a separate crate to receive a copy of each message and of the transfer, a publishing point is
   missing (or incremental reading of what is already recorded).
2. **The contract is for a customer channel.** `Integration` serves one peer at a time and belongs to an agent.
   An observer follows all conversations of an org (or of a department) and does not reply to a `peer`. The
   type for the role and the rule for which conversations it receives are missing.
3. **A human agent's message has nowhere to go.** `messages.direction` accepts `in`/`out` and
   `messages.role` accepts `user`, `assistant`, `tool`, `system`: there is no role for a human agent.
4. **A send started by a human has no turn.** `outbox.turn_id` is required and the idempotency is
   `(turn_id, seq)`. A reply typed in Element would arrive without a turn and would need another key.
5. **Pausing the agent when the human replies.** Today only the transfer (G1/G4) pauses, through
   `conversations.status = transferred` (D12). A human who takes over without a transfer has no state.
6. **Several instances.** Routing between instances today covers `POST /webhook/evolution/{org_id}/{instance}`
   and `/admin/v1/orgs/{org_id}/…`, because the org is in the path. A Synapse webhook would only serve the same
   mechanism if it also carried the org in the path. **Assumption**: not tested.
7. **Synapse being down must not delay the customer.** The copy to Matrix would have to go out through its own
   queue, after the reply to the customer. Today the only durable queue mechanism is the `outbox` of the customer
   channel.
8. **Connection to Cases** and to the per-department rooms does not exist in the Harness (Cases are out of scope).

Before writing the Matrix specification, points 1, 3, 4 and 5 are the ones that touch the core; the others stay
inside the new module.
