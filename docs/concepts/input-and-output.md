# Input and output — idempotency, durable queue and resumption

> Depends on HR-07 (storage) and HR-11 (actors).
> Code: `crates/poph-agent/src/entry_output.rs`; persistence in
> `crates/poph-store/src/repos/boxes.rs` (`inbox`/`outbox`).
> Decisions that govern this: PRD §6 steps 1 and 8, D11 (delivery at least once), D-05
> (inactive agent does not open a turn), D-07 (2,000 msg/s per instance).

## 1. The design at a glance

```
webhook ──► Flow::receive_message ──► [single transaction] messages + inbox ──► ACK to the channel
                                              │
                                              ▼
                       Flow::despachar (or cycle) ──► conversation actor (HR-11)
                                              │             │
                                              │             ▼
                                              │      turn (HR-13): LLM, tools...
                                              │             │
                                              │             ├─► outbox.enfileirar (turn_id, seq)
                                              │             └─► Flow::concluir_entry
                                              ▼
                        Flow::send_pending ──► TransportOutput (Evolution/plugin/console)
                                     pending ──► sending ──► sent | failed
```

Two durable queues, no critical state held only in memory:

| Where | What it guarantees |
|---|---|
| `inbox` | the customer's message enters once (unique key `(integration_id, external_message_id)`) and only leaves the queue when the turn completes |
| `outbox` | the reply leaves once per `(turn_id, seq)`; `sending` survives a crash and is resent on startup (D11) |
| memory (`Flow`) | who is already in flight, who is being sent right now, and when each item can be retried (backoff). Lost on restart on purpose: the database is the source of truth |

Two **in-memory reservations** avoid duplicate work when two cycles run at the same time in the same process: one
for the inbound item (it stays reserved from dispatch until the turn completes) and one for the outbound item (it
stays reserved only while being sent). They do not replace the database — what guarantees "once" after a crash is
`inbox`/`outbox`.

## 2. States

### Inbound (`inbox`)

| Column | Meaning |
|---|---|
| `processed_at` null | still in the queue; it will be dispatched |
| `processed_at` filled in | the turn completed — successfully or with a turn error |
| `attempts` / `last_error` | how many times it was completed and why, when there was an error |

The item is **not** marked as processed at dispatch. That is what makes the `SIGKILL` test pass: if the process dies
with the event already handed to the actor (but not yet processed), the `inbox` stays pending and resumption
dispatches it again. The cost is "at least once" on input as well.

### Outbound (`outbox`)

| State | Meaning | Who writes it |
|---|---|---|
| `pending` | created by the turn, not yet attempted | `enqueue_output` |
| `sending` | **already recorded before calling the channel**; if the process dies here, resumption resends | `start_send` |
| `sent` | the channel confirmed | `confirm_send` |
| `failed` | definitive error or attempts exhausted | `fail_send` |

`attempts` counts **real send attempts** (not state transitions). A transient failure keeps the item in `sending`
with `last_error`, and the in-memory backoff decides when to try again; if the process restarts, the item is retried
right away (the in-memory backoff is lost — this is the desired behavior on startup).

## 3. What the turn consumes

```rust
// 1. Write the customer's message and the inbox item in one transaction, and only then ACK.
let gravado = flow.receber_mensagem(org, MensagemRecebida {
    integration_id, external_id, conversation, text, attachments_json,
})?;                            // ReceivedComMensagem { situation, item, message }
// gravado.situation == Received::Duplicate → answer OK to the channel and do not generate a turn

// 2. Dispatch (the server worker calls ciclo at each interval, or this):
flow.despachar(org)?;          // RelatoDespacho { despachados, adiados, invalidos, desistentes }

// 3. In the actor's processor (implements poph_agent::actors::Processador):
fn processar(&self, tarefa: Task) -> Futuro {
    // tarefa.entry: Some(inbox_id) when it came from an integration, None in the CLI chat
    // ... turn: context window, Jev, RAG, LLM, tools ...
    // reply:
    flow.enqueue_output(org, NovaOutput { conversation_id, turn_id, seq, kind, conteudo_json })?;
    // at the end, always (with or without error):
    if let Some(entry) = tarefa.entry {
        flow.concluir_entry(org, entry, erro_do_turno)?;
    }
    Ok(())
}

// 4. Sending (the real transport comes in HR-25/HR-26; in CI it is the TransporteDeTeste):
flow.send_pending(org, transporte.as_ref()).await?;

// 5. On process startup, before accepting new work:
flow.retomar(transporte.as_ref()).await?;   // resends what was left in sending and drains the inbox
```

Other useful signatures: `flow.statistics(org)` (queue sizes), `flow.orgs()`,
`flow.update_medidores()`, `flow.start_loop(transport)` (background loop every
`interval_cycle`).

`Task` (from `actors`) gained the field `entry: Option<InboxId>` and the constructors `Task::new`
(no inbox) and `Task::of_entry`. It is the only hook the dispatch needed in HR-11; nothing else in the actor
changed.

## 4. Resumption on startup

`retomar` does, in this order:

1. counts the items in `sending` (these are the ones that may have left without confirmation) and adds them to
   `poph_flow_resends_resumption_total`;
2. dispatches the pending `inbox` of all orgs;
3. sends `pending` + `sending` of all orgs.

Resending `sending` may duplicate the message on the channel. This is decision D11 (WhatsApp does not recognize
resends; the alternative would be losing the reply).

## 5. Backoff

`Backoff { base, factor, cap }`, default 500 ms × 2 up to 60 s. It applies to:

- dispatch refused by the actor (queue full, actor stopped);
- sending with a transient failure.

`max_attempts` (default 8) decides when to give up:

- **inbound**: the item stays recorded with `last_error` and `processed_at` filled in (the customer's message is in
  `messages`, nothing is lost, but it is not answered) and counts in `poph_flow_entries_abandoned_total`;
- **outbound**: it goes to `failed` with a readable reason and counts in `poph_flow_outputs_exhausted_total`.

An invalid payload in the `inbox` does not enter a retry loop: it is recorded with the parser's error and counts in
`poph_flow_entries_invalid_total`.

## 6. Metrics

| Name | Type | What it measures |
|---|---|---|
| `poph_flow_inbox_pending` | gauge | items not processed, summed across orgs |
| `poph_flow_outbox_sending` | gauge | items in `sending`, summed across orgs |
| `poph_flow_entries_new_total` | counter | new deliveries |
| `poph_flow_entries_duplicated_total` | counter | redeliveries discarded |
| `poph_flow_entries_invalid_total` | counter | unreadable payload |
| `poph_flow_entries_deferred_total` | counter | dispatches postponed by backoff |
| `poph_flow_entries_abandoned_total` | counter | dispatch gave up after the attempts |
| `poph_flow_entries_finished_total` | counter | items completed by the turn |
| `poph_flow_outputs_sent_total` | counter | replies confirmed |
| `poph_flow_outputs_transient_total` | counter | failures that will be retried |
| `poph_flow_outputs_definitive_total` | counter | failures that will not be retried |
| `poph_flow_outputs_exhausted_total` | counter | items that became `failed` after attempts |
| `poph_flow_resends_resumption_total` | counter | items in `sending` on startup |

The gauges are per instance (summed across orgs). Counting per org is HR-21/HR-20, which has labels.

## 7. How the tests prove it

`crates/poph-agent/tests/input_output.rs` — 14 tests, all in `scripts/ci.sh`:

| Required group | Test |
|---|---|
| same message 2× = 1 processing | `same_message_delivered_two_times_processed_once` (the 2nd delivery answers `Duplicate`, a single turn) |
| `SIGKILL` between recording and processing | `sigkill_between_write_e_process_not_perde_a_message` (real child process killed with `SIGKILL`; resumption processes it and the customer's message is still there) |
| `SIGKILL` between `sending` and `sent` | `sigkill_between_sending_e_sent_reenvia_a_time` (resend 1 on resumption; a second resumption does not resend) |
| repeated failure → `failed` | `failure_repeated_goes_for_failed_with_reason_e_counter` (3 real attempts, readable reason) |
| backoff grows and stops at the cap | `backoff_cresce_e_for_no_cap` + `item_in_backoff_not_e_reenviado_before_of_hour` (injected clock, no sleeping) |
| no read crosses orgs | `boxs_not_cruzam_org` |

Extras: `failure_definitive_not_retenta`, `output_idempotent_by_turn_e_sequencia`,
`queue_cheia_adia_e_not_perde_o_event` (queue of size 1: the postponed items are processed later),
`two_despachos_concorrentes_not_duplicam_o_event` and `two_sends_concorrentes_not_duplicam_a_output`
(the in-memory reservations).

There is also `measure_ingestao`, marked `#[ignore]`: it measures the throughput and latency of the atomic ingestion
ACK. It does not run in CI because it is a measurement, not a check:

```
cargo test --release -p poph-agent --test input_output -- --ignored --nocapture measure_ingestion
```

The two `SIGKILL` tests run the same test binary again with `--exact <child name>`: the parent waits for the child to write a marker (the controlled point) and sends `SIGKILL`.
There is no simulation.

## 8. What is not covered

- **Integration secrets** are encrypted at rest when a cipher key is configured; without the key, an
  integration secret is refused rather than written in clear. The `inbox` payload itself is not
  field-encrypted.
- **Concurrency between processes**: the design is one writer per process and one process per database. Sending for
  an org within a cycle is sequential (a slow channel delays the following items of that pass); orgs are also walked
  in order. Parallelizing sending per org is HR-20.
- **Orphan reservation**: if the turn accepts the event and never calls `concluir_entry` (a defect in HR-13), the
  item stays reserved until the process restarts. On startup, resumption picks it up again.
- **Long load** (HR-55): memory leak of the in-memory schedules (`schedule_entry`/`schedule_output` only lose an entry
  when the item is completed/sent; an item that is never retried because it is completed leaves). No test over hours.
- **ARM64**: `poph-agent` depends on `poph-store` (SQLite in C), so it stays out of the workstation's aarch64
  `cargo check` (D-02/D-10); verification and measurement are HR-56, on the ARM64 test machine.

## 9. Closed conversation and the next message

Closing a conversation (`POST …/conversations/{id}/close`) changes its status to `closed` and stops counting as an
active service. A closed conversation is not terminal: the next eligible customer message reopens it, in the same
write transaction as the message.

The intake (`conversation_route` in `crates/poph-store/src/repos/conversation_route.rs`, called from
`crates/poph-store/src/repos/boxes.rs`) resolves the contact in this order, all inside the same write
transaction — a company conversation and a personal one can coexist on the same line and the same number,
so "the active conversation of this contact" is no longer a single row:

1. the conversation that owns the quoted message, when the customer quotes a known message;
2. otherwise, the conversation that **last wrote to the customer** on this line and number
   (`conversations.last_outbound_at` is the newest of its accepted or uncertain-result outbound sends),
   reopened when closed;
3. otherwise, the company conversation by the standing rules below — never a personal conversation on a
   company line as the default. When the destination from (1) or (2) would be the personal conversation of
   a person who has left or is inactive, the company conversation is used instead and the quoted
   personal text is omitted.

Inside the chosen scope the standing rules still apply:

1. an `open` or `transferred` conversation is reused as today;
2. otherwise, the most recent `closed` conversation in scope — reopened when its
   `agent_id` is still the integration's current agent and its channel is one of `whatsapp`, `site` or `test`
   (the allowlist in `docs/reference/data.md`). The reopening reuses the conversation id, moves the conversation to
   `open` with no assignee, reopens its Case and writes one `reopen` audit row (`system`/`auto_reopen`) with
   `publish = false`, so the intake still publishes exactly one `conversation.updated` at the end;
3. otherwise, a new conversation with a new Case, as before. This covers a different current agent (the closed
   conversation keeps its old agent and stays closed) and channels outside the allowlist. A new conversation
   on a member-owned line is born personal (`personal_owner_id` = the line's active owner); a new one on a
   company line is a company conversation.

Examples on a company line, same number, department conversation (Sales) and Ana's personal one: Sales wrote
last, then Ana — a reply without a quote goes to Ana; Ana wrote last, then Sales — to Sales; a reply quoting
Ana's message always goes to Ana. Reactions, receipts and media follow the message they belong to, and a
message typed on the device uses the same route. There is no content guess and no expiry: a customer who
changes subject without quoting can land in the conversation that wrote last.

A message typed on the device (`receive_from_device`, `from_me`) is accepted on every WhatsApp integration:
`process_event` sets `Policy.accept_from_me = true`, so webhook, websocket and catch-up share the same path. The
WhatsApp message time is `occurred_at` (P). Unless stale (below), the message **pauses the AI** in the same write
transaction that stores it, in every organization and with or without Matrix: it writes the message (`direction
out`, `role assistant`, `origin device`, `author_name NULL`, no turn), the channel reference, moves
`last_message_at`/`updated_at`, publishes `message.created` and `conversation.updated`, and audits
`device_takeover` with `{"transferred": bool, "message_id": …}`. State changes: `open` → `transferred`, `version +
1`, existing assignee kept (none added on company lines); a `transferred` conversation keeps status, version and
assignee (unassigned stays in the queue; someone else's assignee stays); a closed conversation reopens as
`transferred` without an assignee, with the `reopen` audit (trigger `device`) plus `device_takeover`; no
conversation is created `transferred`; a company line without assistant keeps assignee and department; on a
personal line the channel's active owner becomes the assignee (an inactive or absent owner keeps the assignee);
groups follow the individual rule. On an AI line left `transferred`, unassigned and without a department, the
agent's handoff department is filled, else its default department when active. A running turn is not cancelled; a
queued customer message ends as a skipped turn (status is checked when the turn starts). The device message never
opens a turn, creates an `inbox` item, sends push or marks unread; reactions never enter this path.

A message is **stale** when, for the same conversation, either holds: (S1) an `audit_log` row `handback`, `close`
or `reopen` with `actor_kind = 'admin_token'` (the Console `handback` written as `human` also counts) was created
after P + 999 ms; or (S2) an `agent` reply exists whose turn (`turns.messages_json`) includes a customer message
sent after P, using the inbox payload `channel.occurred_at` or the message `created_at` when that row was pruned.
A stale message is recorded in its conversation and nothing else changes: no status, assignee, department or
version change, and a closed conversation stays closed; it writes the channel reference, moves timestamps,
publishes the same events and audits `device_message` with `{"message_id": …, "stale": true}`. The rule is the
same for webhook, websocket and catch-up.

Echo invariant: a message this server sent never creates a device message, never pauses and never reopens. Because
the same number can now have a company and a personal conversation, the unresolved-send guard is not limited
to the selected conversation: it scans every conversation of the same peer on the integration, so the echo of
a personal send is never stored in the department conversation (and the reverse). Echo guards run inside the
same write transaction, before any creation, reopening or insertion, in this order:
confirmed outbox `external_message_id` (joined through the conversation's integration, so another line of the same
organization is unaffected); duplicate stored message external id in the same integration; unresolved sends. The
unresolved-send guard covers `pending`/`sending` text matching the WhatsApp-rendered text; `pending`/`sending`
file items matching caption and media family, or name and size for uncaptioned media; `sent` rows without an
external id and `sent`/`failed` rows with more than one attempt when P falls between 60 s before `created_at` and
1 h after `COALESCE(sent_at, created_at)`; a `notify_whatsapp` flow effect of the same integration in
`sending`/`sent`/`failed` with the same rendered text and window (the peer is not compared); and, for an
unresolved `@lid` peer, the same comparison against the whole integration. A closed candidate with a
`pending`/`sending` outbox item is also an echo. Ambiguous captionless media against a `pending`/`sending` file
send is deferred until the sending receipt resolves; the confirmed external id then decides. Over websocket an
expired deferral schedules a catch-up for that channel so a genuine phone photo is not lost (webhook answers 503
for Evolution to resend), and nothing pauses before the doubt is settled. Same external id delivered twice
produces one row. An echo records nothing and answers `{"received": true, "effect": "echo"}`.

Media typed on the device never becomes an empty bubble or disappears: an image or document without caption
becomes the `UnsupportedContent::File.history_text()` placeholder (a document with caption keeps it), and phone
audio, video, sticker and other unsupported content becomes its `UnsupportedContent` history text instead of being
ignored. The device path does not download the media.

Duplicate webhook deliveries never reopen twice: the `inbox` insert is ignored first, so a redelivery returns
before any reopening and writes no second audit row. After a customer reopening, `last_message_at` is the new
message time, so an auto-close cycle right after does not close the conversation again.

When the conversation's agent is a reserved anchor (a channel without an assistant, §15), the reopening follows the
no-assistant rule instead: `Customer`, `Device` and `Manual` leave the conversation `transferred`, assigned to the
channel's active owner when the channel is member-owned and otherwise with no assignee; `Human` leaves it
`transferred` with the sender; and the conversation never returns to `open`. `assigned_at` is set whenever the
reopened conversation keeps an assignee.

Proof: `crates/poph-store/tests/auto_reopen_inbound.rs` (same id, most recent of two closed, changed agent,
duplicate delivery, auto-closed conversation, existing `transferred`),
`crates/poph-store/tests/device_message.rs` (pause state table, department fill, staleness, device reopening and
the echo guards, including confirmed ids inside the writer, cross-line isolation, unresolved sends and the
captioned/captionless media correlation and deferral),
`crates/poph-server/tests/webhook_evolution.rs`, `crates/poph-server/tests/evolution_websocket.rs`,
`crates/poph-server/tests/device_media_echo.rs` and `crates/poph-server/tests/turn_whatsapp.rs` (device message
over webhook, websocket text and binary frames and catch-up; placeholders for phone media; pause, skipped turns and
Console parity; stale messages by webhook and catch-up; text and media echo guards before confirmation; genuine
phone media; resume after handback and close),
`message_after_closure_reopens_conversation` in `crates/poph-server/tests/api.rs` and
`closed_conversation_reopens_and_turn_replies` in `crates/poph-server/tests/turn_whatsapp.rs` (the turn runs on the
reopened conversation instead of being skipped).

## 10. The human attendant's reply

When an attendant replies through Element, the event arrives through the Matrix Application Service routes
(`api/matrix_as.rs`) and is processed in `matrix_response.rs`. The reply enters the `outbox` through the same atomic
operation as MX-04 (`Messages::register_response_human`): a message (`direction out`, `role assistant`,
`origin human`, with the author's name and the Matrix event id in `external_id`), a queue item with `text` and `seq 0`,
a conversation moved from `open` → `transferred`, and an `human_takeover` audit record, all in a single write. From
there on, the path is the same as any reply: the outbound consumer picks up the item and delivers it through Evolution.

Three details matter for anyone changing this:

- **Idempotency is the `event_id`.** Synapse resends the transaction when it does not receive a 2xx; the second write
  returns `Duplicate` and nothing is queued again. A resend never becomes a second send.
- **The queue text is in Markdown**, `**[Name]**:` followed by the body as the attendant wrote it. The conversion to
  the WhatsApp format (`to_whatsapp`, which also cuts at 4,000 with `…`) happens **once**, at sending — converting
  here would make sending convert again and `**bold**` would arrive as italics.
- **Our database failure becomes 5xx**, never 4xx: Synapse treats any non-2xx as "Application Service down" and holds
  the queue for minutes. Unknown room and closed conversation are `200` (for the closed one, with a notice in the room
  for the attendant).

Proof: `crates/poph-server/tests/matrix_response.rs` — 9 end-to-end tests with a fake Synapse and a fake Evolution
(prefix and single send, `transferred`, resend without a second send, isolation between orgs, closed conversation,
unknown room, database failure with resend, media, name cache).

## 11. Customer name on intake

`receive_from_channel` records the customer's name (`pushName`, in `metadata["push_name"]` of the event) together with the
message, in the same transaction. The name is written in its own savepoint: if it fails, the message still gets in,
and the failure shows only as a log line with a short code. A repeated message (redelivery) does not rewrite the name.
Rules and columns: `data.md`, migration `0008`.

Proofs: `crates/poph-store/tests/customer_name.rs` (delivery records the name, a name failure does not drop the message,
redelivery does not rewrite it) and `crates/poph-server/tests/webhook_evolution.rs` (create with the name, last name
wins, cleanup, group and echo do not record, isolated failure, log canary).

**After active contact.** Opening a conversation schedules the same profile lookup in the background, without
holding the answer (per-line profile limits apply, and a failure or a private photo simply keeps the formatted
phone and the initials). When the customer's reply later brings a name, or the lookup succeeds, the missing
name is filled on the org contact and on the conversation; a name a person edited by hand is never replaced.
The refresh events follow the visibility of §9's routing scope: an update visible only inside a personal
conversation is announced only to its owner (`inbox.md` §2).

## 12. The conversation state in the room

The message loop carries the text to the room; the state loop (`matrix_state.rs`) carries what happens to the
conversation. On each pass it reads the changed conversations (cursor on `updated_at` + id, `data.md` §11.5) and
compares the situation with what the room has already mirrored:

- **`open → transferred`**: notice "atendimento humano assumiu" ("human service took over", with the department, when
  there is one) and metadata rewritten. This is what the attendant sees when they take over the conversation in Element.
- **`transferred → open`**: notice "the automatic agent resumed the service".
- **`* → closed`**: notice "conversa encerrada" ("conversation closed") and metadata with `status = closed` — the only
  situation value that Element distinguishes.
- **Same situation**: no notice and no write to Synapse. The conversation is re-evaluated on each change (a new
  message raises `updated_at`), but it only writes when the situation changes.
- **New department** (transfer to another department): the room changes space (`m.space.child` in the new one, leaves
  the old one) without a repeated notice.
- **Customer name that arrives later** (MX-33): the room is renamed (`m.room.name`), the metadata is rewritten with the
  conversation's current state, and the customer's ghost receives the new name; **without** `m.notice` — renaming is
  not a service event. The name is only marked as mirrored (`matrix_rooms.client_name_mirrored`, `data.md` §11.7)
  after the three calls, so repeating the pass writes nothing.

The notice goes out through the Application Service bot when it is already in the room; since MX-11 does not invite the
bot to the service room, the normal case today is sending through the agent's ghost — the room's owner. The notice's
`txnId` is (conversation, instant of the change, situation): repeating the pass after a failure does not duplicate the
notice, and a second transfer of the same conversation has its own notice.

Proofs: `crates/poph-server/tests/matrix_state.rs` — 23 tests with a real database and a fake Synapse (transitions,
repetition without writing, situation race, space change, transient failure without advancing the cursor, two
conversations in the same millisecond, room being created, organization turned off, and the customer's name arriving
after the room).

Wired into `poph serve` by MX-20 (`matrix_beginning.rs`).

## 13. Wiring on the server

See [Matrix runtime rules](matrix.md) for the worker behavior and operational limits.

The Matrix module enters `poph serve` through `matrix_beginning::start`, called in `serve_in` before the server accepts
connections. It assembles the ready parts — client, ghost ids, spaces and the three real ports over the database —,
injects the process numbers (`State::matrix_metrics`) and starts the message loop (MX-14), the state loop (MX-15)
and the Application Service receiver with delivery of the attendant's reply (MX-16 + MX-18).

- **Off** (`[matrix]` absent or `enabled = false`): no task enters the runtime, no `poph_matrix_*` is declared, and
  the Synapse routes answer `404` (A8). If a token is missing with the module on, the same happens — with a short error
  code in the log, without bringing the server down.
- **Turning an org on and off** does not require a restart: both loops reread `matrix_orgs` on each cycle/pass.
  Turning an org off pauses its work until the next cycle; what was written while it was off stays out on purpose
  (turning it back on moves the backfill cutoff, P8).
- **Synapse down** does not stop the server from serving: a light probe (`GET /_matrix/client/versions`) runs every
  30 s and marks the module as connected or degraded, with the wait doubling up to 60 s while it keeps failing. The loops
  retry at their own pace; the customer's turn and output do not depend on the module. The state is readable at
  `State::matrix_connected()` (`None` = module off).
- **Orderly shutdown** (`Ctrl-C`): the loops receive the stop request and finish what they are doing before leaving,
  with a 10 s wait per task (`SHUTDOWN_TIMEOUT`). If a task exceeds that wait, the server logs a warning and moves
  on. The cursor advances after success, so the next startup continues from the same point. Repeating the send uses
  the same `txnId`.
- **Customer name in the room**: the provisioning port passes `conversations.client_name` (MX-32) to
  `ConversationToRoom.client_name`, so the room and the ghost are created with the name WhatsApp sent; without a name,
  they fall back to the identifier.

Proofs: `crates/poph-server/tests/matrix_beginning.rs` — 8 tests with a real database and a fake Synapse (off, with no
task and `404`; Synapse down at startup without stopping `serve`; probe marking connected and going back to degraded;
room created with the customer's name and a mirrored message; turning an org off and on without restarting; orderly
shutdown without losing a pending message; and the attendant's message, delivered through the Application Service
route, entering the outbound queue with the conversation transferred).

## 14. Notice when the human reply fails for good

When the attendant's reply enters the outbound queue and WhatsApp does not accept it for good (the item becomes
`failed`), the attendant needs to know, in the room, that the customer did not receive it. The service
`crates/poph-server/src/matrix_failure_notice.rs` does this on each pass (once every 5 s in the background loop, enabled
by `matrix_inicio`):

1. finds the `failed` items whose message is a human reply (`origin = 'human'`, by `turn_id`) of the orgs with the module
   on, which do not yet have an outcome in `matrix_failure_notices`;
2. writes in the room `I could not deliver your message to the customer: <short reason>` ("I could not deliver your message
   to the customer: <short reason>"), as `m.notice`, on behalf of the conversation's agent ghost. The reason is one of
   three fixed texts: "WhatsApp did not answer after several attempts" ("WhatsApp did not respond after several
   attempts"), "o WhatsApp recusou o envio" ("WhatsApp refused the send") or "no reason given";
3. records the outcome (`notified`, `without_room` or `refused`) with the reason code.

What changes in practice:

- **One notice per failure**, even after restarting Harness: the mark is in the database.
- **A transient failure does not notify.** While the queue keeps retrying (item in `sending`), nothing appears in the
  room. If the next attempt succeeds, the attendant gets no notice at all.
- **Synapse down does not lose the notice**: the failure stays for the next pass. A definitive error from Synapse marks
  `refused` and is not repeated (it appears in the log and in the error metrics by class).
- **Conversation without a room** is marked `without_room`, with no attempt on Synapse.
- **Human replies only.** A failure of the agent's output or from another channel does not generate a notice.
- **No customer data.** The notice and the log do not carry customer text, phone number or the raw queue error.

Limit: the notice goes out on behalf of the agent's ghost. If that ghost is no longer in the room, Synapse refuses the
notice for good, the failure stays as `refused`, and there is no new attempt.

Proofs: `crates/poph-server/tests/matrix_failure_notice.rs` (11 tests, including the background loop).

## 15. Channel without an assistant

A WhatsApp channel can exist without an assistant (`ChannelIntegration.has_assistant = false`). The channel's
`integrations.agent_id` points to the reserved `no-assistant` anchor agent, which is archived and never opens a
turn. The inbound path still receives real customer messages, but it never produces an automatic reply.

**Routing on intake.** The routing is resolved inside the inbox write transaction from the current integration
row, not from a snapshot taken before an await. `receive_from_channel` and `receive_from_device`
(`crates/poph-store/src/repos/boxes.rs`) read `ChannelIntegration.has_assistant`,
`ChannelIntegration.agent_id` and `ChannelIntegration.department_id` with the inbox insert, so a message that
arrives after a channel switches to no assistant (including while media is downloading) lands as `transferred`
under the anchor and department instead of opening or reusing a conversation for the old assistant.

**New conversation.** In `conversation_from_contact` (`crates/poph-store/src/repos/boxes.rs`), a channel without an
assistant and a contact with no `open` or `transferred` conversation gets a new conversation that is:

- `status = 'transferred'`, `assignee_id = NULL`, `agent_id` = the reserved anchor;
- `target_department_id` = the channel department when it exists in the organization and is `active`; when the
  department is archived, deleted or absent, the field is `NULL` and the inbound still succeeds. The department
  never fails the delivery;
- accompanied by an open Case whose `agent_id` is the anchor, exactly as a regular conversation.

**No turn.** `receive_from_channel` writes the `inbox` row with `processed_at = now` when the integration has no
assistant. The deduplication key `(integration_id, external_message_id)` does not change: a redelivery still
answers `Duplicate`. Because `list_pending` selects only `processed_at IS NULL`, the dispatcher never picks the
item up and no turn is created. The intake still publishes `message.created` and `conversation.updated`, the same
messages and events as a channel with an assistant.

**Existing conversations.** An `open` or `transferred` conversation of the same integration and contact is reused\n(subject to the §9 routing order when several conversations exist for the same peer);\nthe message is appended normally and a human attendant can take over, answer, transfer, close and reopen it. A
message typed on the device (`receive_from_device`) pauses the AI as on any line: it audits `device_takeover` (or
`device_message` with `stale: true` when stale), keeps the conversation `transferred`, its assignee and its
department, and applies the same echo guards (a stale message on a closed conversation leaves it closed).

**Reopening and guards.** Closing a conversation and receiving the next customer message reopens it as
`transferred` with no assignee and reopens its Case, without a turn. A manual reopen of a `closed` anchor
conversation does the same. The manual reopen of an anchor conversation that is not `closed` and the `handback`
route (`assume_audited(false)`) are refused with `409 conversation_without_assistant`
(`DomainError::ConversationWithoutAssistant`): nothing changes in the conversation row, the audit log or the
events. Takeover, human replies and close remain available.

**Channel owned by a member.** A member-owned channel is an assistant-less channel whose integration has
`owner_actor_id` set (`ChannelIntegration.owner_kind() == "member"`, [`data.md`](../reference/data.md)). The owner
is resolved inside the same write transaction by `conversation_route` and `reopen_conversation_conn`
(`crates/poph-store/src/repos/boxes.rs`, `crates/poph-store/src/repos/conversations.rs`), which also checks
`actor_offboarding_state.inactive_at IS NULL`. An owner that was released (`owner_actor_id = NULL`), offboarded or
inactive falls back to the ownerless no-assistant behaviour described above; the inbound never fails. A new
conversation is created `transferred` with `assignee_id = owner`, `assigned_at = now`, `target_department_id = NULL`,
`personal_owner_id = owner`, the anchor agent and the anchor Case. An existing conversation is reused subject
to the §9 routing order when several conversations exist for the same peer. The inbox row is stored already processed, so there is no turn, no model call
and no outbox, and the same `message.created` and `conversation.updated` events are published. An existing `open` or
`transferred` conversation is reused as is and keeps any reassignment. Reopening a `closed` conversation as
`Customer`, `Device` or `Manual` assigns the channel's current active owner with `assigned_at = now`; `Human` keeps
assigning the sender; a released or inactive owner falls back to unassigned. A message typed on the device on a
personal line assigns the channel's active owner (an inactive or absent owner keeps the assignee), keeps the
`transferred` status, runs zero turns and uses the same echo guards and `device_takeover` audit (or `device_message`
when stale).

A human reply sent from the Console on a personal (member-owned) channel carries no sender-name header: the queued
text is the body as written, with no `**[Name]**:` prefix, because the customer is talking to the member's own
number; the stored message still records `author_name`. Company lines, with an assistant or without one, keep the
header.

**Defense in the turn engine.** `TurnEngine::run` (`crates/poph-agent/src/turn/mod.rs`) checks whether the
conversation's agent is reserved and, when it is, finishes without calling the model or the tools and without
recording a response. The normal intake already avoids this path because the inbox item is processed on insert.

**Operation counters.** The `ai.by_agent` split of the Operation snapshot excludes reserved agents, so the hidden
anchor never appears as an assistant with open conversations.

Proof: `crates/poph-store/tests/no_assistant_inbound.rs` (queue state, department fallback, no department, reuse,
duplicate, assistant regression, handback and reopen guards, reopen on customer message and manual reopen, close
without Case, operation counter, queue filter), `crates/poph-store/tests/member_inbound.rs` (owner assignment on
new inbound, reuse keeping a reassignment, duplicate, customer/device/manual reopen to the current owner, human
sender reopen, released and inactive owner fallback, assistant and ownerless regression, zero turns and outbox),
`crates/poph-store/tests/device_message.rs` (device message on a channel without an assistant),
`crates/poph-store/tests/auto_close.rs` (a waiting customer stays),
`crates/poph-server/tests/webhook_evolution.rs` (real webhook payload and the member-owned channel),
`crates/poph-server/tests/turn_whatsapp.rs` (dispatcher with a counting model stub: zero calls on the
assistant-less and member-owned channels, the assistant channel still replies) and
`crates/poph-server/tests/conversations_inbox.rs` (`handback` 409 and the human workflow).
