# Turn: minimal engine and `poph chat`

> Phase 1 milestone: the conversation works end to end through the CLI. This document explains the design,
> the decisions, what the next task consumes, and what is **not** covered.
> Code: `crates/poph-agent/src/turn/` (engine) and `crates/poph/src/chat.rs` (CLI).

## 1. The path of a turn

```
customer message
   │
   ├─ chat:  messages.gravar(entry) ─────────────────────────────┐
   └─ integration: Flow::receive_message (message + inbox, atomic)
                            │
                    Flow::despachar → conversation actor (HR-11)
                            │
                    ProcessadorTurn → Engine::run
                            │
   1. conversation + agent (D-05: an inactive agent does not open a turn; D12: a transferred conversation does not reply)
   2. group = tail of customer messages that still have no reply
   3. turns.iniciar (state=running)
   4. turn slot (Limits: org, agent, instance) + provider slot
   5. prompt = stable prefix + volatile block + context window (HR-11)
   6. tool loop (limit of rounds and of calls per message, D-04)
   7. reply = messages.gravar(output) + outbox.enfileirar(turn, seq 0)
   8. turns.finalizar (times, tokens, model, reason, error)

   (HR-29) if the Jev's G1 decided to transfer, the turn ends at step 6½:
     6½. risk question → guidance text + automatic message → messages.gravar +
         outbox.enfileirar → conversas.transferir(status=transferred, audit) → turns.finalizar
         The text model is NOT called; the following turns fall into step 1 (D12).

   A successful terminal HTTP tool (`terminal = true`) ends the turn inside step 7 instead:
      one last round with no tools writes the reply with the tool result, the reply is stored,
      then conversas.transferir(status=transferred, audit naming the tool) runs. The following
      turns fall into step 1 (D12) as well.
                            │
        Flow::send_pending(transport) → customer
```

`Engine::run` returns `SummaryTurn` (turn recorded, state, text, messages handled, times,
tokens). It returns `Err` only when storage fails before the turn is opened. An inactive agent, a
transferred conversation, an already-answered message, and a provider error all end as a `SummaryTurn`
with `state` and `error` set. The processor has to close the entry in both cases.

## 2. Grouping

- The turn starts **as soon as the message arrives**: the engine never pauses before answering, in any channel
  and in any situation.
- The engine reads the conversation and groups **all** consecutive customer messages that still have no reply.
  That is why a "hi" followed by "I'd like a quote", already stored when the turn opens, becomes a single turn
  with one call to the model, while a message that arrives after the reply opens another turn.
- A message that arrives while a turn is running waits in the conversation queue and is answered by the next
  turn, which groups whatever is still without a reply. There is no cancellation nor recomposition of the turn
  that is running.
- The turn records the ids of the messages it answered in `turns.messages_json`, written with the turn itself.
  A customer message that sits before the last reply and is not in that list arrived too late for it: the engine
  orders the reply before those messages in the history it assembles, so the next turn sees them and answers
  them. Membership, not the clock: a message that shares the millisecond of the turn start and is in the list is
  answered, and one stored after the conversation was read but before the turn was recorded is not.
- There is no grouping wait to configure or to measure: the turn starts when the message arrives.

## 3. Stable prompt (PRD §6.1)

Message order:

1. `system`: the markdown from the composer (HR-09), **byte-for-byte identical** between turns of the same agent.
   It comes from `agent_instructions.markdown` and is never recomposed during a turn (it may have been edited by hand).
2. `system`: volatile block delimited by `<turn_context>`: time (UTC), channel, conversation id,
   service state, and summary (when HR-14 writes one).
3. history: the last messages, within the agent's token budget (HR-11).

When RAG (HR-17), files (HR-23), and the Jev (HR-28) come in, they go **after** the prefix, in the volatile
block (or as a following message), never inside it. The history itself also replays the tool exchange of
the earlier turns of the conversation as real messages (§6, XFER-01).

The **Jev** came in with HR-28 and **does not** touch the prompt: it runs in parallel with the search, decides the
gates, and writes the result to `turns.jev_json` ([`jev.md`](jev.md)). G1 has had effect since HR-29
(it transfers the conversation and ends the turn before the model) and G4 since HR-32 (it chooses the
transfer department, validated by the code). The effect of G3
(skip the search, HR-31) is still missing. All of them start disabled and only turn on after being measured.

## 4. Tool loop (D-04)

- Only the tools **enabled on the agent** *and* implemented in the process are offered to the model.
  In this task the production registry (`WithoutTools`) is empty: `consultar_base` is HR-17,
  `buscar_produto`/cart are HR-18/19, `send_file` is HR-24, and `transferir` is a native tool that works
  with or without the Jev (EOF-03).
  Each one registers in `RecordTools` without touching the loop.
- The tool registry **does not depend on the knowledge base** (HR-46f): `send_file` and the four cart
  tools use only the database and are always registered; `consultar_base` and `buscar_produto` only appear
  when the embedding index has opened. Without `poph model install`, the request to the model still includes
  `send_file`, so the agent can still send files.
- `transferir` (EOF-03) is the native handoff tool. It is registered next to the closing tool, so it exists
  with or without the knowledge base, and it is offered to the model only when all conditions hold:
  the tool is enabled in the structured instructions, `agents.human_handoff_enabled = 1` (`handoff_active`),
  a destination resolves — `human_handoff_department_id`, else `default_department_id` — and the conversation
  channel is not `site` (a site conversation cannot be transferred). If any condition
  fails, the tool is removed from the offered list, so the model cannot promise a transfer that will not happen.
  At offer time the configured `handoff_situations` from the agent's `jev_json` are appended to the tool
  description, so the reasons reach the model even with the Jev off. The description tells the model to call
  the tool when the customer asks for a person, or when the case is outside what the agent may answer
  (including when a principle's fallback is transfer), and never to promise a transfer in text instead.
- Executing `transferir` takes an optional `reason` argument (cut at 300 characters) and, in one audited
  store operation, sets the conversation status to `transferred`, records `target_department_id` as the
  resolved destination, and writes an audit row naming the tool. The turn then emits `TurnEvent::Handoff`
  once and drops `transferir` from the rest of that turn. The result text tells the model to confirm to the
  customer that a person from the team continues the service, without promising a time or deadline.
  A second call on an already transferred conversation is idempotent: it reports "already transferred" and
  writes no second audit row. A call on a closed conversation returns a clear error and changes nothing,
  as does a call made while handoff is disabled or no destination resolves.
- The Jev keeps precedence when it is enabled: G1 transfers the conversation before the model runs, G7
  transfers after the reply, and the terminal-tool path still closes the turn through
  `close_for_terminal_tool`. `transferir` is the path that works when the Jev is off; `guard_answer_state`
  already counts its executions when guarding the answer.
- A disabled (or invented) tool call becomes an **error result** for the model, not an execution.
- `max_tool_rounds` limits the rounds: on the last pass the request goes **without tools**, which is how the
  turn ends in text. `max_tool_calls_per_message` limits the calls in one reply; the calls past the limit
  receive a limit error.
- Arguments arrive whole before the tool runs (HR-10 guarantee).

## 5. Streaming, cancellation, and errors

- Each `EventLlm::Text` goes to the `Observer` right away: `chat` prints the piece (text) or a JSON line
  (`--json`).
- Ctrl-C in `chat` requests `Cancellation`; the provider closes the stream with `ErrorLlm::Cancelled` and the
  turn is recorded as **failed** with the reason. The partial reply is **not** sent or recorded as an agent
  message: it never reached the customer, and saving it would make the next turn "think" the agent had already
  answered that.
- Provider error: turn `failed` with the reason and nothing in the `outbox`. In `poph serve`, the entry is
  postponed and retried, with a limit (see section 11, "Model failure"). In `poph chat`, the turn ends there, as before.
- **No slot available** (instance, org, or agent slot, or provider call slot): the turn is recorded as failed and
  the entry goes into the same ladder as a model failure (section 11, HR-26k). There is no longer any unlimited
  retry on this path. The wait for a slot inside the turn is `wait_slot` (5 s).
- `time_maximum_turn` (default 180 s) closes the turn with an error instead of leaving the actor stuck.

## 6. Record in `turns`

`timings_json` stores the stages and, alongside them, `model` and `end_reason` — `turns` has no column of its
own for these two. The group the turn answered is `turns.messages_json` (migration `0030`); every other schema
change needs the maintainer's authorization.

```json
{"queue_ms":2002,"assembly_ms":0,"first_text_ms":3719,"total_ms":4181,
 "tool_rounds":0,"model":"gemini-3.8-flash-tiered","end_reason":"completed"}
```

- `queue_ms`: from the arrival of the message that triggered the turn until the turn starts (the wait in the conversation queue).
- `assembly_ms`: assembling the prompt and the tools.
- `first_text_ms`: from the start of the turn to the model's first piece of text.
- `total_ms`: the whole turn (includes the tool rounds).
- `input_tokens`/`output_tokens`: summed across the turn's calls.
- `tools_json`: record of the turn's tools. It stores `{"names": [...], "calls": [...]}`:
  `names` is the list published as `tools` (every call that reached the loop, including the refused one, as
  before), and `calls` holds the per-call detail (HR-47b, see below). `cost_micros` stays at 0: the config
  still has no price table per model (known limit from HR-10).

### Record of tool calls

Each call the model makes goes into `calls`, in the order it happened:

```json
{"name":"consultar_base","round":0,"order":1,"state":"executada","reason":null,
 "duration_ms":12,"arguments":"{\"consulta\":\"prazo\"}","result":"Deadline of 5 business days."}
```

- `state` (state): `executed` (the tool ran, even when it returned a content error to the model) or
  `refused` (refused, did not run).
- `reason` (reason) for a refusal, only when `refused`: `not_enabled` (not on the agent's list, D-04),
  `unknown` (a name the process does not register), `argument_invalid` (invalid argument),
  `execution_error` (execution error), `call_limit` (per-message ceiling), `outside_turn`
  (G3 at `nada`, or a catalog already consulted in the turn), and `already_done` (a terminal HTTP
  tool that already executed successfully in this conversation).
- `duration_ms`: execution time; zero for refusals before running.
- `arguments` and `result`: **text summaries**, cut at 1024 characters with the mark `…[truncated]`
  (cut). In the arguments, a field whose name indicates a secret (`token`, `senha`, `secret`, `key`,
  `api_key`, `password`, `authorization`, `credencial`) has its value replaced with `[redigido]` (redacted).
  The result is the text the model received, without redaction (it is output from our tools) — except for
  a call whose output the Stage 2 guard quarantined: then it is the quarantined text, never the raw payload,
  so the exchange that a later turn rebuilds from this record cannot reopen the injection path.
- A turn that failed at the provider after already calling a tool records the calls made; a turn without
  calls records `"calls": []`.

### Tool exchange of the previous turns in the history

`turns.tools_json` is the only place where a tool result survives the turn: the history rebuilt for the next
turn kept the customer and agent text, dropped `Role::Tool` and replayed the assistant message with no calls.
The model did not know that it had already called `transfer_to_department`, `list_slots` or `consultar_base`
and called them again — in the benchmark, two transfers in the same conversation with two different
references.

Every turn preparation now reads the turns of the same conversation once (`Turns::list`, the last 40 turns)
and, for each stored assistant message that carries a `turn_id`, inserts the exchange recorded in that turn
right before the assistant text
(`crates/poph-agent/src/turn/tool_history.rs`). The messaging path (`turn/mod.rs`) and the site chat path
(`turn/site_chat.rs`) build the same history:

- the exchange is the real exchange, not a summary: one `Message::Assistant { text: "", calls }` per round, in
  round order, followed by one `Message::TransitionOutcome { id, content }` per call of that round;
- the call id is `h<turn short id>_<order>`, deterministic and unique in the request; the result carries the
  same id as its call;
- the arguments are the recorded summary parsed as JSON; a value that is empty, `null` or not an object is
  sent as `{}`, which every provider accepts;
- the content is the recorded result; a refused call becomes `error: <reason>`; each content is cut at 1,024
  characters with `…[truncated]`;
- the reconstructed messages count against `max_context_tokens` with the same estimate the history uses
  (characters divided by four, plus four per message). When they do not fit, whole exchanges are dropped
  starting from the oldest turn — a call is never emitted without all of its results, and a result never
  without its call. They do not count against `max_context_messages`, which selects stored messages;
- turns with no recorded call add nothing, and the first turn of a conversation has nothing to rebuild.

The site chat turn also writes `tools_json` when the loop ends; before XFER-01 that path finished the turn row
without it, so a site conversation had nothing to replay.

## 7. Temperature and token limit per agent

HR-03 found the two fields recorded and ignored in POP Atende. Here they take effect: the turn puts
`temperature` and `max_output_tokens` in the `Request`, and the provider client prefers what came in the request over
the default in the `[llm]` block. This is the only addition made to `poph-core/src/llm/` (two optional fields
in `Request` and one line in `build_body`), and nothing changes for anyone who does not set them.

## 8. What the next task consumes

| Task | What to use |
|---|---|
| HR-14 (rolling summary) | `Prompt`/`block_volatile` already receives `summary`; `context::Window::folga()` says how much room is left; generate outside the critical path and save with `Conversations::define_summary` |
| HR-17 (RAG) | register `consultar_base` in `RecordTools`; the search runs in parallel before the 1st call, and the result goes into the volatile block (marked as untrusted content) |
| HR-18/19 (products, cart) | same, through `RecordTools`; the `ContextTool` already carries org, conversation, agent, and turn |
| HR-20 (API/SSE) | `Engine::run` + an `Observer` that publishes the events; `turns` already stores the "why"; `Engine::with_cancellation` serves the orderly shutdown |
| HR-28 (Jev) | done: `Engine::with_jev`, decisions in `turns.jev_json` and in `SummaryTurn`, in parallel with the search (see `jev.md`) |
| HR-29 (G1) | done: `Engine::with_handoff`, `EvaluatorGates::orientar`, `Conversations::transfer` (status + audit in one transaction), and the `EventTurn::Transfer` event (see `jev.md` §5-A) |
| HR-30 (gate G2) | removed: the turn starts on arrival and the grouping is the tail of messages without a reply |
| HR-55 (load) | 500 active conversations: `Actors` + `Engine` are already cheap `Clone` and partitioned by org |

## 9. Known limits

- **Minimal path first**: sections 1-8 describe a turn that answers only with the instructions and the
  history. RAG, Jev, products and files join the turn in the sections that follow.
- **Empty reply**: if the model returns no text (for example, only tool calls up to the limit), the turn closes
  `done` with empty text and **nothing** goes to the `outbox`. The Console will show the turn without a reply;
  there is no retry.
- **Time in UTC**, without local time zone: there is no date crate in the PRD §5.3 list. The Jev (HR-30) is the
  one that needs the time window in local time.
- **`cost_micros` is 0** (no price table in the configuration — limit inherited from HR-10).
- **Grouped message**: the `inbox` items of the messages that entered the same turn are completed together.
  The lookup is `list_pending(org, 500)` per turn; with a queue longer than that, the item left over is
  dispatched again and falls into "message already answered" (turn `skipped`).
- **`--conversation` from another agent** is refused; to switch agents, open a new conversation.
- **Memory starts zeroed.** Each `poph chat` run without `--conversation` opens a new conversation; to continue an
  earlier one, pass its id.
- **Transport is the server's job**: the turn only queues into the `outbox`. Evolution delivers text and
  files to WhatsApp, and the Console test chat shows the files the agent sent.
- **`chat` does not go through the `inbox`**: it records the message and triggers the turn directly
  (`Task::new`), because a human is waiting for the reply in the same session. The `inbox` idempotency belongs
  to the external channel.
- **Untrusted file text** is wrapped in the `<<UNTRUSTED_FILE>>` marks before it reaches the model; the
  customer's own typed text enters as user content.
- **aarch64**: only `cargo check` on the crates without C code (D-02/D-10); the ARM binary is HR-56.

## 10. Demonstration (19/11/2026, local gateway `127.0.0.1:8045`, `gemini-3.8-flash-tiered`)

Agent created by the CLI (`poph agent create`, `poph instructions create --file`), a 5-message conversation through
`poph chat`. The times come from `turns`:

| # | queue | assembly | 1st text | total | tokens (in/out) |
|---|---|---|---|---|---|
| 1 | 2002 ms | 0 ms | 3719 ms | 4181 ms | 414 / 43 |
| 2 | 2003 ms | 0 ms | 4492 ms | 4854 ms | 471 / 48 |
| 3 | 2001 ms | 0 ms | 3744 ms | 4189 ms | 529 / 53 |
| 4 | 2003 ms | 0 ms | 5081 ms | 5712 ms | 592 / 78 |
| 5 | 2001 ms | 0 ms | 3704 ms | 4237 ms | 677 / 41 |

10 messages recorded, 5 outgoing items `sent`, no pending entries. The `queue_ms` of ~2000 ms was the grouping window
of that measurement; the engine no longer waits, so `queue_ms` is only the time the message spent in the queue.

## 11. Turn in `poph serve`

The server answers WhatsApp messages. The path is the same as `poph chat`, with the input coming from the queue
instead of the terminal:

1. The Evolution webhook records the customer's message in the incoming queue (`inbox`) and in the conversation.
   The channel is resolved from the database by org and effective instance name (configured, declared or the
   derived `poph-<integration id without hyphens>`), with a declaration in `[[evolution.instances]]` as override;
   an API-created channel needs no declaration to receive.
2. The dispatch loop (`crates/poph-server/src/turn_input.rs`) reads the pending queue every
   `[turn] dispatch_interval_ms` (default 1000 ms; accepts 100 to 60000). It dispatches **only the input**: it
   sends nothing. The output is handled by the WhatsApp loop (`whatsapp_output.rs`).
3. The conversation actor runs the turn. One turn at a time per conversation is guaranteed by the actor itself.
4. The reply goes to the conversation as `out` and to the outgoing queue; the WhatsApp loop delivers it, resolving
   the channel from the database the same way, including channels created through the API after startup.

#### Message bursts: `inbound_quiet_ms`

With `[turn] inbound_quiet_ms` above 0 (default 0, accepts 0 to 10000), the dispatch loop postpones the queued
entries of a conversation while its newest queued inbound entry is younger than the window. The postponement is
written to the entry (`next_attempt_at` in `inbox`), so it survives a restart, and it never extends past
`inbound_quiet_ms` after the last inbound entry: a customer who keeps typing keeps the window open, but the reply
goes out at most that long after they stop. When the window closes, the entries are dispatched together; the
first turn answers the unanswered tail (the grouping in section 2) and the following entries of the burst end as
already answered, with no reply of their own. The default 0 keeps the dispatch exactly as before, and
conversations that are transferred or closed are never postponed. The window applies only to turns dispatched
from the incoming queue; the synchronous channels (test chat, site conversations, assistant) run their turns
directly and are unaffected.

Turn assembly (engine, model, base, products, Jev, transfer) is the same in both commands:
`crates/poph/src/assembly.rs`. `chat` keeps its own metrics, outside `/metrics`; `serve` publishes its metrics
on `/metrics`.

Without the provider key (the variable named by `llm.key_env`) the server still starts and keeps
receiving: messages wait in the incoming queue and are answered once the server is restarted with the key. With
the key, the base and the agent catalog of the configured instances are checked before attending.

### When it does not reply

The message stays recorded and the queue item is completed **without a reply**, with the reason on the turn
(state `skipped`). It is not marked as a failure. Cases:

- conversation transferred to a human, or closed and not reopened by the write that carries this message (below);
- agent inactive or archived;
- WhatsApp integration inactive or archived, or no longer exists.

A message written to a closed conversation on an eligible channel (`whatsapp`, `site`, `test`) reopens it in the
same transaction as the message (`docs/reference/data.md`, "A `closed` conversation reopens on a new message"): a customer message (`in`/`user`)
reopens it as `open` for the agent, so the turn runs normally; an agent reply (`out`/`assistant`/`agent`) also
reopens it as `open` when someone else closed the conversation during the turn. The exception is the closing tool:
when the same turn closed the conversation (`atendimento_encerrar`, recorded as a `system` close by the
conversation's agent at or after the turn's start), the final reply is still recorded and sent, but the conversation
stays `closed`. Tool, system and summary messages never reopen, and neither do `internal` or `assistant`
conversations.

### Without the model key

Without the variable named by `llm.key_env`, `poph serve` starts normally and keeps receiving messages, but does not run turns.
The warning is printed at startup. Messages stay in the queue (they are not lost) and are answered when the server
starts with the key. Changing the key or the interval requires restarting the server.

### Resuming at startup

- A pending message in the queue (it arrived while the server was stopped, or with turns turned off) is dispatched
  on the first pass of the loop.
- A reply that was being sent when the process crashed (`sending`) is resent by the WhatsApp loop. The risk of a
  duplicate when the crash happens between sending and confirmation follows what has already been accepted (D11).
- A message that was in a turn when the process crashed stays in the queue. When it is retried, the turn checks
  the history: if there is already a reply after it, it does not reply again.

### Model failure: retry later, with a limit

When the model fails in the middle of a turn (provider down or erroring after the client's own retries, connection
dropped, or the turn's maximum time exceeded), the message is **not** left without a reply silently. The ladder is:

1. The attempt fails. The turn stays `failed` with the reason, as before.
2. The queue items that this turn would have answered (the message and those in the same group) are **postponed**:
   they stay in the queue, do not go to the outgoing queue, and count one more attempt. The time of the next attempt
   is stored in the database (column `next_attempt_at` of `inbox`), so the postponement survives a restart.
3. Once that time has passed, the dispatch loop picks up the item again and runs a new turn.
4. If the attempt succeeds, the reply follows the normal path (conversation, `outbox`, WhatsApp).
5. If the limit runs out, the entry is **completed without a reply**, with the reason stored, and the turn stays as a
   final failure. It does not return to the queue.

Defaults, all under `[turn]` in `poph.toml`:

| Key | Default | Range | What it does |
|---|---|---|---|
| `model_failure_attempts` | 3 | 1 to 10 | Total attempts, counting the first. |
| `model_failure_delay_ms` | 30000 | 1000 to 600000 | Wait before the second attempt. Each following wait is four times the previous one, up to 10 min. |

With the defaults, the waits are 30 s (before the 2nd attempt) and 120 s (before the 3rd). With
`model_failure_attempts = 1`, the first failure is final. Changing it requires restarting the server.

Rules that apply to every retry:

- **Does not duplicate a reply.** Before calling the model again, the turn redoes the analysis of the group: if the
  agent has already replied after the message (for example, the previous turn saved the reply and crashed before
  closing the entry), it completes without calling the model.
- **Does not retry if something has already gone out.** If the failed turn had already queued output for the customer
  (today, a library file sent before the failure), the failure is final and the entry is completed with the reason.
  Retrying would send the file again. The customer receives the file and does not receive the text.
- **Postponed items do not go to the output.** Nothing goes to the `outbox` because of the postponement.

Classification (HR-26i and HR-26k):

- **Enters the ladder:** model failure (provider down after the retries, dropped connection, turn's maximum time
  exceeded) and no slot available (turn or provider). No call reaches the model when there is no slot, so the retry
  does not duplicate anything.
- **Does not retry, warns right away (HR-26k):** provider refusal (`Refused`: key refused (401), request refused (400),
  and other codes that are neither 429 nor 5xx). The entry is completed without a reply on the first attempt, the turn
  stays `failed`, and a `WARN` is logged with the sanitized reason.
- **Does not retry:** local configuration error, invalid request, and cancellation.

The no-slot case uses the same `model_failure_attempts` and `model_failure_delay_ms`. There is no separate knob: it is
the same capacity ladder, and a separate knob would only add another setting for the same effect.

Metrics on `/metrics`: `poph_turns_model_failure_deferred_total` (scheduled retries, includes no-slot),
`poph_turns_model_failure_definitive_total` (messages completed without a reply: after the limit or because of a provider
refusal), and `poph_turns_model_failure_refused_total` (refusals only; part of the final ones).
Logs: one `WARN` line per postponement (with the attempt, out of how many, and the wait), one per give-up
(`attempts exhausted; message completed without an answer`, "attempts exhausted; message completed without a reply"), and one per
provider refusal (`provider refused the request: ... check the key and the agent model`, "provider refused the request: ...
check the agent's key and model"). All with the sanitized reason.

### Record and metrics

- One `INFO` line per turn that ends, with org, conversation, turn, state, duration, and tokens. A turn without a reply
  goes out as `INFO` with the reason. A failed turn goes out as `WARN` with the reason.
- No log line carries the customer's or the reply's text, phone number, JID, key, or secret. The reason is cut at
  160 characters, and long numbers and identifiers with `@` are hidden.
- On `/metrics`: `poph_turns_started_total`, `poph_turns_finished_total`, `poph_turns_faulty_total`,
  `poph_turns_ignored_total`, the two model-failure counters (section above), and the duration measures.

### What it does not do (and limits)

- **Model failure with no reply at the end.** After the attempts run out, the message is completed **without a reply**
  (there is no instability message to the customer). The decision was to retry with a limit, not to warn the customer.
- **Per-minute quota of the org does not enter the turn.** The limiter has the accounting (`consumir_cota`), but the turn
  path does not call it today, so it does not limit or postpone anything. If it is turned on, it enters the same ladder.
- **No-slot is proven in the engine, not in the full server.** The server test with a fake Evolution does not hold an
  occupied slot; the no-slot ladder is proven in `poph-agent`.
- **Provider refusal that is transient in practice.** A 400 caused by a momentary provider failure counts as a refusal and
  is not retried. Today the classification does not distinguish the two.
- **TLS failure is not retried, but enters the ladder.** The provider marks TLS as non-retryable; the turn still treats it
  as a model failure (HR-26i decision, unchanged in this round).
- **Turn interrupted by the process** stays with state `running` in the history. The message is retried at
  startup, but the old record is not closed.
- **Interval and keys** are read at startup: changing them requires restarting the server.
- **Proven with a fake LLM** (`ProviderFake` in the test, a fake SSE server in the smoke test) and a fake Evolution.
  No test talks to the real model or to a WhatsApp number.

### How to prove it

```
cd apps/pop-harness
cargo test -p poph-server --test integration turn_whatsapp:: --locked
```

Seven cases: a message becomes a reply once (with a count of calls, and the key only in the header); a redelivery does not
open a second turn; a transferred conversation and an inactive integration do not reply; without the key the message stays
in the queue and is answered at startup; a reply that was being sent when the crash happened goes out at startup; metrics on
`/metrics`; logs without sensitive data (with a capture that proves the line exists).

Model failure (HR-26i), with a fake provider and a fake Evolution:

```
cargo test -p poph-agent --test turn --locked failure_model
cargo test -p poph-agent --test file_library --locked failure_model
cargo test -p poph-server --test integration turn_whatsapp::model_failure --locked
```

No slot and provider refusal (HR-26k), with a fake provider and a fake Evolution:

```
cargo test -p poph-agent --test turn --locked missing_slot
cargo test -p poph-agent --test turn --locked provider_refusal
cargo test -p poph-server --test integration turn_whatsapp::provider_refusal --locked
```

Proofs: no turn slot in every attempt (three failed turns, no call to the model, nothing in the output, no retry after the
limit); no slot on the first try and a reply on the second (one call, one reply, one output); provider slot missing with the
same ladder (no call goes out while the slot is occupied); provider refusal (401) with a single call, no postponement, with
a metric and a warning in the log without sensitive data.

Proofs: two failures and one reply (three calls to the model, one output, increasing wait before each attempt, nothing
dispatched before the time); three failures (three calls, entry completed, no output, no new attempt afterwards); a one-attempt
limit; maximum time enters the same ladder; a reply already saved does not call the model; a postponed item leaves the queue
together with the customer's new message; a file already sent is not repeated; through the server, metrics and logs without
sensitive data.

## 12. Console test chat: SSE, attachments, and cancellation

The Console's test chat tab (HR-46) talks to the same engine as production: the route
`POST /admin/v1/orgs/{org}/agents/{agent}/test-chat/{conversation}/messages` records the customer's message and runs a turn
directly on the `Engine`, with the same provider, Jev, base, products, and tools as `poph serve`. It is not a separate test engine.

- **Test conversation:** a normal conversation with `channel = "test"` and no integration, created by `POST …/test-chat`.
  Zeroed memory is a consequence of being new (`summary` is null); the full history (messages, attachments, turns) comes back
  through `GET …/test-chat/{conversation}`.
- **SSE:** the turn runs in a task, and each `Observer` event becomes a `text/event-stream` event with a sequential `id`:
  `message` (what was recorded, before the turn opens), `start` (start), `text` (deltas in order), `base`, `ferramenta`
  (tool), `transferencia` (transfer), and `end` (end) or `error` (error). The `End` of the engine is not passed through: the SSE
  `end` is built from the `SummaryTurn`, with turn, tokens, errors, and times. Contract in `docs/reference/api.md`.
- **One turn per conversation:** the reservation is in memory, per instance (`State::reserve_test_turn`). With a turn in
  flight, the other connection receives `409 turn_in_progress` (turn in progress) before any recording — the second tab's
  message does not enter the turn that is already running.
- **Disconnection:** the SSE flow carries a guard with the turn's cancellation and the reservation. When the client closes the
  connection, cancellation is triggered, the turn ends `failed` with the reason (`Cancelled`), and **nothing** goes to
  the `outbox`: a partial reply never reached the client. The reservation is released at that same instant, so the conversation
  accepts the next message.
- **Output:** the text has already gone out through SSE; when it finishes, the server confirms the console's `outbox` with
  `TransportConsole::silencioso` (silent console transport), so the item does not stay pending in the queue.
- **Attachments:** the body is `multipart/form-data` (`text` + `file`, repeatable), and each file goes through
  `poph_files::receive` from HR-23 (16 MB, type detected by content, extraction isolated in `poph-extractor`). The extracted text
  enters the prompt through the HR-35 path, between the untrusted-content marks, and the image goes as a multimodal part (§13).
  Body limit for the route: 24 MB.
- **Without the model key** there is no engine in the state: the route responds `503 turn_unavailable` (turn unavailable) before
  recording the message.

## 13. Customer media in the prompt

One function builds the effective content of every message (`crates/poph-agent/src/message_content.rs`), and the
response prompt, the Jev classifier, the risk pre-filter and protections, the knowledge search and the rolling summary
all read it. Nothing else reads only the stored `messages.text`.

- **What enters the effective content.** Typed text, audio transcription with its header (locale text), media notices
  and warnings, prepared images and extracted document text. Document text stays inside the untrusted-content notice and
  the `<<UNTRUSTED_FILE>>` … `<<END_UNTRUSTED_FILE>>` marks; `<<` inside document text or audio transcription is
  neutralised (`‹‹`). A malicious instruction inside a document remains data, and a transcription runs through the same
  input protections as typed text.
- **Audio headers.** The header follows the assistant locale (pt-BR, en, es) and distinguishes sent audio, forwarded
  audio and audio sent by the team from the phone (all wordings live in the locale catalogues under
  `crates/poph-agent/src/locales/`). A transcription header says it is automatic and may contain errors; audio above
  2 minutes, a failed transcription, no identified speech, an
  unsupported format, disabled transcription, pending transcription and unavailable transcription each carry their own
  notice saying the assistant does not know the content. The time format is `m:ss` rounded to the nearest second.
- **Warnings.** Each `extraction_reason` (`password`, `damaged`, `timeout`, `too_large`, `no_text`, `unsupported`,
  `dangerous`) has a localized warning; `extraction_truncated` adds a partial-read warning; `media_state = pending` and
  `failed` with `media_reason` (`expired`, `too_large`, `download_failed`, `storage_low`) tell the assistant the file is
  not available; video arrives as a short notice, and a sticker whose stored mime is not an image keeps its short
  notice; a GIF image (a real `image/gif`, or a WhatsApp GIF converted to its first frame on download) follows the
  image path and adds the localized notice that the image was originally a GIF and only its first frame is shown;
  a dangerous file says it can be dangerous and its content never enters. When the assistant cannot read a
  file, or reads only part of it, the prompt says so and tells it not to invent the content.
- **Images.** An image attachment is read from the blob and prepared before going to the model: at most 2048 px on the
  longest side, EXIF orientation applied, at most 50 MP decoded, PNG/JPEG/GIF/WebP accepted. A sticker stored with an
  image mime (WhatsApp stickers are WebP) follows this same image path — including the vision modes, the per-response
  cap and the damaged/unsupported notices when its bytes cannot be prepared — while keeping kind `sticker` in the
  store and in the Console. A GIF stored with mime `image/gif` also follows this path, decoding only the first frame,
  and carries the localized GIF context line (pt-BR, en and es); a WhatsApp GIF that arrived as `videoMessage` with
  `gifPlayback` is converted to that single-frame GIF on download, so it reaches the model through the same path and
  keeps the same context. The preparation uses
  `poph-files` (`vision_image`) and `poph-extractor prepare-image vision` when the extractor is available. The original
  blob is never modified. At most **8 images per response** enter the prompt, counted over the conversation from the
  newest to the oldest; older images leave a short notice. The total image cost is estimated at 1,500 tokens per image
  and counts against `max_context_tokens`.
- **Documents.** Extracted text is capped at **120,000 characters per response** from the newest to the oldest
  document; the boundary document is cut with a truncation warning and older ones leave an omission notice. Document
  text counts against `max_context_tokens` through the same token estimate as typed text.
- **Team media.** A message sent from the connected phone (`origin = device`) with media is a short notice without the
  file; team audio uses the team header and its transcription.
- **Vision.** `llm.vision` is `auto`, `on` or `off` (provider overrides may set their own value). `off` replaces the
  image with the localized notice that the customer sent an image but the model cannot see it. `on` always sends the
  prepared image. `auto` asks the provider model list for input modalities when the list reports them: no image
  modality replaces the image with the notice, unknown modalities send the image, and a refusal caused by the image
  retries once without the image and with the notice. The same path serves the Console test chat.
- **How to prove it.** `cargo test -p poph-agent --test message_content` covers the headers in pt-BR, en and es, every
  warning, the image and document caps, context budget, prepared and extractor images, the vision modes and single
  retry, untrusted markers, classifier/summary use of audio transcription and team media. `cargo test -p poph-agent
  --test image_attachment` and `--test image_logs` keep the prepared-image and log-leak checks.

## 14. Crash and recovery

What happens when the process dies (`kill -9`, power loss, OOM) in the middle of a service. The rule is: **the customer's message is
not lost, the turn does not get stuck as "in progress", the conversation goes back to service, and the reply does not go out twice.**

- **Guarantees that already came from the queue.** The `inbox` item is only completed when the turn ends (`Flow::concluir_entry`); a
  crash in the middle leaves the item pending and startup dispatches it again (at least once). If the reply was already saved after the
  customer's message, the turn redoes the analysis (`analisar`) and completes as `skipped` without calling the model — this is what
  prevents a duplicate reply (HR-12).
- **An interrupted turn does not stay `running`.** At startup, `turn_input::recover_interrupted_turns` closes as `failed` every turn
  that is still `running` and started **up to** the startup instant, with the error `interrupted: the process crashed in the middle of the service; the
  message was kept`
  (`Turns::fail_orphans`, additive read/write, no migration). A turn opened in this instance after startup is never touched. The sweep runs
  in `serve_in`, before any service.
- **Reply and outgoing queue in the same transaction.** The agent's reply and the `outbox` item are saved by `Messages::write_with_output` in a
  single write (the same goes for the transfer message, the G7 message, and the G8 message). Before, they were two writes: a death between them
  left the reply in the history and never sent to the customer.
- **Output stuck in `sending`.** A WhatsApp item in `sending` is resent by the outgoing loop (D11 — it may duplicate on the channel, which is the
  price of at-least-once delivery). A console conversation item (no integration) is confirmed at startup by `send_pending_do_console` with the
  silent transport: the text was already shown to the operator through the stream, and the item must not get stuck.
- **"One turn per conversation" lock (test chat).** The reservation is in memory, per instance, with a 30-minute validity
  (`State::VALIDITY_OF_RESERVATION`). A crash takes the memory with it, so the conversation accepts a message on the first request after startup;
  the validity exists for a reservation that escapes inside a live process (bug, cancellation that did not go through `Drop`).
- **Provider failure is a controlled state, not a hung turn.** Provider down, 5xx, timeout, or a cut stream: the turn ends `failed` with the
  reason recorded, with no invented reply and no partial text becoming a reply. On WhatsApp, the model failure enters the HR-26i retry ladder
  (with a limit) and, if output was already queued, does not retry, to avoid duplication.
- **Jev failure does not bring down the turn.** The batch that fails becomes a fallback recorded in `turns.jev_json.call.failure` and the turn
  continues (`cargo test -p poph-agent --test jev_turn`).
- **Known limit:** a message from the Console's test chat (`channel = "test"`) is **not** in the `inbox`. If it dies before the turn ends, it stays
  recorded and without an automatic reply after startup (the operator resends it). The channel path (WhatsApp) resumes and replies once.
- **How to prove it:**
  - `cargo test -p poph-server --test integration crash_resilience::` — orphan turn closed at startup, conversation goes back to service, provider unavailable,
    cut stream, expired reservation, and console output stuck in `sending`;
  - `cargo test -p poph-server --test integration turn_whatsapp::` — `interrupted_turn_after_crash_resumes_once_on_start` (one reply, one send) and
    `reply_stuck_in_sending_after_crash_goes_out_on_start`;
  - `cargo test -p poph-store --test storage` — `orphan_turns_closes_only_those_started_before_boot` and
    `response_and_output_item_enter_same_write`;
  - run with the real binary, `kill -9` at six points.

The shared server state keeps test-chat reservations by conversation. The stream releases its reservation on
completion, error, or disconnect. The 30-minute reservation TTL recovers a slot if that release is missed
inside a live process. Reservations are in memory and disappear when the process ends.

## 15. Flows in the turn

When the engine is on (`[flows] active = true`), a turn runs the flow step before the text model is called:

1. **Active execution on the Case.** The block of the current step (`poph_flows::render_block`) goes into the
   volatile part of the prompt. The Jev is not asked: a Case has at most one active execution.
2. **No active execution and flows granted to the agent.** The state sent to the Jev carries the list (name and
   trigger) and gate G9 chooses one. A confident choice is validated by the code (flow of the org, active, granted to
   the agent of the Case, published revision) and opens the execution in one write: the first step, the
   `flow_started` event and the entry effects. The prompt starts with the block of the entry step. See `jev.md` §5-I.
3. **Reserve.** If the Jev is down, the gate is off, the answer is unusable or the choice fails validation, nothing
   starts and the model receives the catalogue of flows with the `fluxo_iniciar` tool.
4. **`none` or low confidence.** Nothing starts, and the catalogue does not go into the prompt.

Tools offered to the model (filtered by the agent's enabled list, D-04):

| Tool | When it is offered | What it does |
|---|---|---|
| `fluxo_executar_acao(action, fields?, idempotency_key?)` | with an active execution | validates and records the action of the current step, actor `agent` |
| `fluxo_abandonar(reason)` | with an active execution | abandons the execution, actor `agent` |
| `fluxo_iniciar(flow_id)` | only in the reserve (step 3) | validates like G9 and opens the execution |
| `atendimento_encerrar` | always registered, whatever the engine setting | closes the conversation and its Case (FX-25) |

Rules that the code keeps: the actor is set by the code, never taken from the model's arguments; there is no
auto-transition (an action that is not valid on the current step is refused with the list of valid ones, and nothing
is recorded); the transition is written atomically by `Store::executions()` (`apply_transition`); effects are queued
and delivered after the text of the turn is final; the model's answer has no internal ids.

A database or read error inside this step never breaks the turn: the turn continues without a flow, and the reason
goes to the log.

**Sent document.** Crossing a `send_document` component sends nothing inside the turn: the engine resolves the
collected, fixed and blank mappings and queues the `send_document` effect in the same atomic transition, and the
delivery loop processes it only after the turn's text is final (§4 in
[`flows-and-cases.md`](flows-and-cases.md)). The flow prompt block tells the model that the system will send the
named document after its reply, so it must not promise another file, produce a link, or paste the content; it
never chooses the values and never sees the link code. The document therefore arrives after the reply that
triggered it: as a file message in the Console test chat (§12, with no outbox item), as a file through the
output queue on WhatsApp, or as a public-link message on channels without file output — adapter conversations
included. The end-to-end proof with a simulated model is `document_flow_e2e.rs` in the server integration
tests; the operator view is [Variable documents](../guides/variable-documents.md).

Tests: `poph-agent/tests/flow_turn.rs`, `poph-agent/tests/flow_tools.rs`, `poph-jev/tests/g9_flow.rs`; end to
end in `poph-server/tests/flows_e2e.rs`. Details in [`flows-and-cases.md`](flows-and-cases.md) §3.

## 16. Prompt language in the turn

The turn reads the agent locale from the hot agent (`HotAgent::locale`, resolved from the explicit
`tone.language` key of the structured instructions) and passes it to every system-generated text that
reaches the model:

- **Stable prefix.** `HotAgent::markdown` is the effective instructions text: the localized
  `compose_secure_instructions` for a row derived from the structured JSON with an explicit language,
  otherwise the stored markdown byte for byte. It stays byte-identical across turns of the same agent
  version.
- **Volatile block.** The `<turn_context>` labels, the price notice, the summary label, the knowledge
  block, the product and chosen-product blocks, the flow catalogue and the flow step block are rendered
  in the agent locale (`BlockVolatile { locale }`).
- **Tools.** Offered definitions come from `InternalTool::definition(locale)`, and tool results and
  tool error messages use the locale catalogue. Tool names, parameter names, schema keys, enums, the
  `error:` prefix and the machine codes recorded in `turns.tools_json` are identical across locales.
- **Corrections and defaults.** G6 guidance, guard guidance and the built-in default replies follow the
  locale; custom configured texts still win.
- **Summary request.** The summarizer receives the localized instruction, transcript labels and history
  headings; the stored summary format does not change.
- **Site chat.** `run_site` builds the same prompt, volatile block and tool loop from the same hot
  agent locale.
- **Live switch.** Saving new instructions bumps the instructions version; `ConfigHot::load_verify`
  invalidates the cached agent and the next turn of the same engine uses the new locale, with no
  restart.

The resolution table, compose-on-read rule, preserved identifiers, language-policy exception and
non-goals are in
[`agents-and-instructions.md`](agents-and-instructions.md#8-prompt-language). The offline end-to-end
proof is `crates/poph-agent/tests/prompt_locale_turn.rs` (capturing fake `LlmProvider`; `turn_*`
fixtures under `crates/poph-agent/tests/fixtures/locales/`).
