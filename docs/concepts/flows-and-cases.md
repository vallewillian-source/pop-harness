# Flows and Cases (POP Harness)

> Module reference: what exists, how it behaves and what has been tested. The language of the scripts (declarations, rules, diagnostics) is in [`flow-language.md`](../reference/flow-language.md); the differences in relation to the predecessor engine, in [`flow-parity.md`](../project/history/flow-parity.md). Every statement points at the test or the report that sustains it. The performance numbers are in the section [Measurements](#measurements).

**Status (23/11/2026):** implemented from FX-01 to FX-36, with local commits in the submodule, without push and without production. Pending: the measurement of G9 with the real Jev (FX-37), which depends on Willian's authorisation to spend the Jev key. Backend only: the Console interface did not change.

The administrative routes for flows and cases live in [`api/flows.rs`](../../crates/poph-server/src/api/flows.rs) and [`api/cases.rs`](../../crates/poph-server/src/api/cases.rs). The public route names and JSON fields are documented in [api.md](../reference/api.md).

## 1. Overview

Each service (a conversation) has a **Case**: the record of what happened in it. Inside the Case are the **flow
executions**, with the answers and the status of each step.

A **flow** is a service script written in a script file (Starlark, a language similar to Python, without `while`
and without access to a clock, network or file). The flow belongs to the organisation; each agent only uses the
flows that someone granted to it. When the customer asks for that script, the flow starts; the engine advances
the steps, stores the collected data, decides along the paths and produces the effects (message to the customer,
notice on the team's WhatsApp, forwarding to a department).

Rules that apply today (Willian's decisions of 21/11/2026, and the ones I took based on them):

- One Case per service, created at the start of each conversation. After the service closes, the customer's next
  message opens another Case.
- One active execution per Case at a time. Flows may follow one another in the same Case.
- Concluding a flow does not close the Case. Only a `end` that asks for the closing, or the explicit closing of
  the service, closes it.
- A new flow is used by no agent until it is granted (denied by default).
- Publishing creates a numbered, immutable revision. Each execution stays tied to the revision in which it
  started.
- Whoever decides to start a flow is the code, with the Jev's choice (G9), before the text model answers.
- An effect failure (e.g. WhatsApp down) does not undo the step: it appears as an event in the Case and is
  resent up to the limit.

To switch the engine off without losing anything, `[flows] active = false`: Cases keep being created and closed,
and the turn goes back to the previous behaviour.

## 2. Case lifecycle

**Creation.** Every new conversation gets the Case in the same write that creates it, both in the API and in the
message that arrives through the channel. The database guarantees one Case per conversation (unique index).
Migration `0012` created a Case for every conversation that already existed. Tests: `cases_invariant.rs`
(`creating_conversation_creates_case_in_same_write`,
`channel_reception_creates_one_case_per_conversation_and_not_per_message`) and `cases_migration.rs`
(`backfill_creates_exactly_one_case_per_conversation`).

**States.** Open or closed. The Case stays open while the conversation is open **or transferred** to a human
attendant. It closes when the conversation closes.

**Who closes, and how.** Closing the conversation closes the Case in the same transaction and abandons the active
execution, if there is one (reason `atendimento_encerrado`). The paths are:

- the agent calls `atendimento_encerrar` (tool of the turn);
- a flow reaches `end(ends_service=True)`;
- the attendant or the admin closes through the API (`POST .../cases/{case_id}/close`), which also applies when
  the conversation has already been deleted by retention;
- the closing of the conversation by the repository (`close_audited` and `change_status`).

Tests: `cases_invariant.rs` (`closing_conversation_closes_case_and_records_event`,
`changing_status_to_closed_also_closes_case`, `closing_with_active_execution_abandons_execution_in_same_write`,
`failure_midway_through_closing_leaves_no_closed_conversation_with_open_case`), `cases_actions.rs` (close with and
without a conversation) and `flows_e2e.rs` (closing by the agent). The list of paths is maintained by hand; there
is no test that enumerates it on its own.

**After closing.** A closed conversation does not reopen: reopening returns `409 conversation_closed` (PRD L13). A
transferred conversation reopens normally. The customer's next message, after the closing, opens a new conversation
and a new Case (`message_after_closing_opens_new_conversation_and_case`,
`reopening_closed_conversation_is_refused_and_transferred_keeps_reopening`, in `cases_invariant.rs`; and the closing
with the following Case in `flows_e2e.rs`, `agent_closing_and_next_message_open_new_case`).

**History.** Each Case has a timeline in `case_events`, numbered by `seq` and with idempotency by key. The types
are `case_opened`, `flow_started`, `step_entered`, `fields_filled`, `action_executed`, `decision_resolved`,
`step_completed`, `effect_created`, `effect_sent`, `effect_failed`, `execution_completed`, `execution_abandoned`,
`execution_failed`, `service_transferred` and `case_closed`. The API reads the Case with the executions, the
steps, the answered fields and the events (`cases_invariant.rs`, `events_leave_in_order_and_paginate_by_seq`). The
full history of each Case is checked in the end-to-end proof (`flows_e2e.rs`).

**History by flow.** `GET …/flows/{flow_id}/runs` pages the executions of one flow newest first, with optional
status and revision filters and a cursor bound to that flow; a row whose revision does not belong to the flow is
not returned. `GET …/flows/{flow_id}/runs/{run_id}` pins the immutable revision the run started with, validates
every graph id, effect key and effect kind against that revision, and returns bounded event and effect pages with
their own deterministic cursors (`limit`, `event_cursor`, `effect_cursor`). It returns no field values, freeform
result or reason, effect payload or recipient, external peer or unverified identifier (`actor_ref` is omitted),
and a run of another flow or organization answers `404` (`pop_flow_runs.rs`).

**Who closed it.** The column `closed_by` accepts `customer`, `agent`, `attendant`, `admin`, `flow`, `system`
and `migration`. Each path above writes its own value; there is no test covering each value separately.

**Retention.** The existing retention deletes no Cases, executions, steps, events, effects, flows or revisions. When
the conversation is deleted, the Case keeps the reference to the conversation null (`conversation_id` empty). Test:
`poph-retention/tests/database.rs` (`case_execution_step_event_and_effect_survive_the_sweep`). A retention policy of
its own for Cases does not exist (see Limits).

## 3. Execution

**Start: before the text model.** In each turn, with the engine on and the Case without an active execution:

1. If there is a flow granted to the agent, the turn state carries the list (name and criterion of each flow) and
   the **G9** gate of the Jev chooses one. See [jev.md §5-I](jev.md).
2. A choice above the thresholds (confidence 0.7 and margin 0.1 over the second option) → the **code** validates
   and opens the execution. The validation checks: flow of the organisation, active, granted to the agent of the
   Case, with a published revision, Case open and no other active execution.
3. `none`, low confidence or a narrow margin → nothing starts, and the catalogue does not go to the model.
4. Jev down, gate off or unusable answer → **reserve**: the model receives the list of flows and may call
   `fluxo_iniciar`, which goes through the same validation.

If an active execution already exists, the turn asks the Jev nothing: the block of the current step enters the
prompt. Tests: `poph-jev/tests/g9_flow.rs` (options, cuts at 400 characters, thresholds, fallback, flag),
`poph-agent/tests/flow_turn.rs` (start before the model, reserve, step block) and `poph-agent/tests/flow_tools.rs`.

**Pinned revision.** The execution keeps the revision it started with. Publishing revision 2 does not change the
execution that is on 1 (`flows_e2e.rs`, `old_revision_human_action_and_two_flows_in_same_case`;
`flows_migration.rs`, `published_revision_cannot_be_changed_nor_deleted`). `poph flow diff` shows how many services
are stuck in each revision.

**Steps and actions.** Each step asks for fields (with a type) and offers actions. Whoever acts is always the
actor of the action: `agent` (tool of the turn, without the model's choice) or `attendant` (through the API). An
action that does not exist in the current step is refused with the list of the valid ones, and nothing is written:
the engine does not execute intermediate actions on its own. A step that requires a field does not advance
without it, and the answer says what is missing (`engine.rs`:
`action_validates_records_fields_and_advances_for_step_target`,
`required_field_missing_returns_list_of_what_is_missing`).

**Decisions.** A decision chooses the branch by the rule (combinators or a `def` function). Chained decisions
cross up to 10 jumps in the same pass (`[flows] max_decision_jumps`); a cycle or an excess takes the execution to
failure (`engine_outcome.rs`: `ten_jumps_pass_and_eleven_crash_execution`,
`decision_cycle_puts_execution_in_failure`).

**End.** `end(...)` concludes the execution. With `ends_service=True`, it also closes the conversation and
the Case (see §2). A concluded, abandoned or failed execution accepts no more action
(`closed_execution_accepts_no_transition`, in `poph-store/tests/flow_executions.rs`).

**Abandonment.** The agent abandons with `fluxo_abandonar(reason)`; the attendant, with
`POST .../flow-runs/{run_id}/abandon`. An abandonment without a reason is refused.

**Rule error.** A rule that does not evaluate (missing field, steps or memory exhausted, deadline exceeded) takes
the execution to `failure`, with a code `FLXR…`, and the service continues. The limits of one evaluation:
`max_rule_ticks` (10,000 by default), `max_rule_heap` (1 MiB) and a 200 ms deadline (`rules.rs`, `limits.rs`).

**Execution data.** `data_json` has a cap of 64 KB (`max_data_bytes`). A script above 32 KB is refused before
compiling (`max_source_bytes`), and a script with more nodes than `max_nodes` is also refused (`limits.rs`:
`script_of_40_kib_refused_with_default`, `node_cap_from_configuration_refuses_what_exceeds_it`).

**Agent and attendant acting at the same time.** Only one wins; the other receives `412` (old version) and nothing
is written (`cases_actions.rs`: `attendant_agent_race_returns_412_and_writes_nothing`; `flow_executions.rs`:
`two_threads_agent_and_attendant_only_one_wins`).

**Human actions in the API.** The attendant opens a flow granted to the Case's agent, without going through the
Jev (`POST .../flow-runs`), acts (`.../actions`), abandons and closes the Case. All of them require `If-Match` and
`idempotency_key`; repeating the key returns the result of the first call, without duplicating the event
(`cases_actions.rs`).

**Revision cache.** Compiled revisions stay in memory, with a cap (`revision_cache_mb`, default 16 MB), and the
least used one that is not in use leaves first. Concurrent loading of the same revision compiles it once. A load
failure does not bring the process down: the execution goes to failure (`poph-flows/tests/cache.rs`).

## 4. Effects

Effects are what leaves the service towards outside the conversation. The engine only **produces** effects; the
delivery is done by a loop of the server. There are five types:

| Effect | What it does | Where it goes out |
|---|---|---|
| `message_to_customer(text)` | Fixed text to the customer | Output queue of the conversation. It waits for the conversation's turn to end, so as not to arrive before the agent's answer. |
| `notify_whatsapp(to, message)` | Notice to another number (team) | WhatsApp integration of the Case's agent. It does not use the conversation queue. |
| `forward(department)` | Transfers the conversation to the department by name | Transfer through the turn operation. The Case stays open and the agent stops answering. |
| `sync_calendar(operation, ...)` | Creates, updates or removes the Case's event in the calendar | Effect queue of the flow (`flow_effects`), delivered by HTTP to the calendar service configured for the organisation: the private **pop-calendar** service is the current target, and a deployment may still configure the legacy target. The engine only resolves the variables and enqueues; it does not call CalDAV. |
| `send_document` (component) | Fills a PDF from collected, fixed or blank values and sends it to the customer | The conversation: a file message when the channel accepts files (the Console test chat included, with no outbox item), otherwise a message with a public link (`/d/<code>`). The engine only records the effect; the filling runs in the isolated `poph-extractor`. |

**Sent document.** Crossing a `send_document` component writes the effect in the same transition, with the
component id, the frozen document and the resolved values, keyed by `component:<id>:<content digest>` — the same
content is not sent twice in one execution, and corrected data produces a new key. Publication freezes the PDF
hash and fields into the revision (`flow_revision_documents`), in the same transaction as the revision, also on
the CLI path; later field edits apply only on republish, and deleting a PDF in use by an active flow or execution
is refused. Delivery waits for the turn reply to finish, fills a copy with `poph-extractor document-fill` (the
original is never changed), and records blob, attachment, message and outbox item in one transaction keyed by
the effect, so a retry after a crash does not duplicate any of them. The file-or-link decision is taken before
sending, from the channel capability, size and type; adapter conversations always receive the link, whose
256-bit code is stored as a hash only. Text that does not fit even at the minimum size fails permanently with
the field name (`text_does_not_fit`) instead of being truncated, and the flow advances regardless: the failure
is the `effect_failed` event. Operator view: [Variable documents](../guides/variable-documents.md).

**Calendar.** `sync_calendar` stores `operation` (`create`, `update`, `remove`), `start`, `end`, `title`,
`location` and `executor` in the effect payload, with the optional ones as `null` when absent (schema version 1, an
additive change). The deduplication key remains `<node>/<index>`, so one declaration produces one effect per
execution. **Calendar delivery.** The current target is the private **pop-calendar** service, which
receives `POST /v1/effects` with `Authorization: Bearer <per-organization ingress secret>`; a deployment may
still configure the legacy target. The loop sends each `sync_calendar` effect by `POST` to the
address of the organisation's `[http_effects]` (see [configuration.md](../reference/configuration.md#flow-effect-http-delivery)),
with `Idempotency-Key` equal to the effect id and a JSON body of up to 16 KiB: `context` (organisation, Case,
execution, effect id, key `<node>/<index>` and flow), `operation` and, in `create` and `update`, `event` with
`start`, and the optional `end`, `title`, `location` and `executor_id` when filled. In `remove` there is no `event`.
The response status maps like this: `200`, `201` and `202` become `sent`; `408`, `425`, `429`, `5xx`, timeout and
connection drop go back to `pending` with the same wait and the same attempt limit; any other `4xx` (and any status
outside those) goes to `failed`. The stored reason is fixed and carries only the service's `error.code`, when it
comes in `error.code`; the raw body and the credential are neither stored nor logged. Without an address,
credential or with the credential missing in the environment, the effect stays `pending` and does not consume an
attempt. Whoever decides whether the calendar changes is the calendar service configured for the organisation,
and the Harness only delivers. When the target is `pop-calendar`, it reads the context of the Case through
`GET /v1/internal/calendars/context/{case_id}?effect_id=…` (owning agent, human assignee and effect sequence) and
`GET /v1/internal/calendars/agents` (agent catalog), both behind the service scope `poph:calendar-context` (see
[api.md](../reference/api.md#calendar-context-for-the-private-calendar-service-cal-01)).

**Writing and delivery.** The effects are written in the same transaction as the step transition. The delivery loop
runs once per second, and only with the engine on.

**States.** `pending` → `sending` → `sent` or `failed`. The attempt is written before the external call. A
transient failure (network, 429, 5xx, timeout) goes back to `pending` with an increasing wait. A definitive failure
(4xx, department that does not exist, conversation closed, Case without a conversation) goes to `failed`, with the
reason. After 8 attempts (`max_attempts`), too. Without a WhatsApp integration, the effect stays `pending` and
does not consume an attempt.

**Failure does not undo the transition.** The step transition keeps applying. The failure becomes the event
`effect_failed` in the Case, and the service continues (PRD L11).

**"At least once" delivery.** If the server goes down after the send and before writing `sent`, the effect may
come out again. That is accepted and documented. An effect already sent does not come out again when the execution
continues: the end-to-end proof runs an extra cycle of effects and output and checks that nothing is resent
(`flows_e2e.rs`, `example_single_notification_and_transfer_with_open_case`).

**Tests.** Delivery loop in `poph-server/tests/flows_effects.rs` (`customer_message_reaches_customer_once`,
`notify_whatsapp_goes_to_team_not_customer`,
`without_integration_effect_stays_pending_and_does_not_block_loop`,
`crash_between_enqueue_and_confirm_resends_and_accepts_duplicate`,
`permanent_failure_becomes_failed_with_event_and_metric`); transition, effects in the same write and a failure in
the middle without an orphan event in `poph-store/tests/flow_executions.rs`
(`transition_writes_state_step_event_and_effect_in_one_write`, `failure_midway_leaves_no_event_without_state`);
the three examples with effects in `flows_e2e.rs`.

**Delivery rules that the tests prove** (`flows_effects.rs`):

- Text above 4,000 characters is cut at the channel cap and ends in `…`, so the customer sees that there was a cut.
- The customer's phone and the team's do not appear in a log nor in the reason stored in the effect (`last_error`).
- Department that does not exist: the effect goes to `failed` and the reason says which department was missing.
  Conversation, execution and Case stay open.
- `message_to_customer` with the conversation already closed goes to `failed` (definitive failure), without a
  resend.
- A transient error (503) goes back to `pending` with one attempt counted and a wait marked. Before the wait
  expires, the loop does not try again.


### Server delivery and representations

The server and the turn use the same adapter in `poph-agent` to turn engine output into atomic store transitions.
The delivery worker reads the corresponding effect payloads: customer text has `text`, a WhatsApp notice has
`to` and `message`, and a transfer has `department`. A busy turn or unavailable Evolution credentials
delays the effect without consuming an attempt. The worker uses internal IDs in logs and leaves phone numbers out
of logs, metrics, and errors.

The API and CLI share the same service for publication and formatting. A publication checks the requested
flow version before compilation, and the store rejects a concurrent version change when committing the revision.
Case detail also shares one JSON representation. It is scoped to the organization, includes up to 500 executions
with their stages and answered fields, and lists the flows the case's agent may start. Timeline entries carry event
metadata and omit idempotency keys. Conversation message text is excluded.

The server registers flow metrics only when flows are enabled. Scrapes add the difference since the previous
revision-cache snapshot to the cumulative counters. The store updates execution counters where it writes the
changes, and the turn and delivery worker record gate and effect outcomes. The series carry no customer data
or per-case labels.


## 5. Operation

### 5.1 `[flows]` configuration

| Key | Default | Range | What it controls |
|---|---|---|---|
| `active` | `true` | — | Switches the engine on. Off: G9, prompt, tools and effects stop; Cases continue. |
| `max_flows_per_org` | 100 | 1 to 10,000 | Cap of published flows per organisation. |
| `max_source_bytes` | 32,768 | 1,024 to 1,048,576 | Maximum size of the script. |
| `max_nodes` | 60 | 1 to 60 | Steps, decisions and ends per flow. |
| `max_data_bytes` | 65,536 | 1,024 to 10,485,760 | Size of the `data_json` of an execution. |
| `max_rule_ticks` | 10,000 | 100 to 1,000,000 | Steps of a rule evaluation. |
| `max_rule_heap` | 1,048,576 | 65,536 to 67,108,864 | Memory of a rule evaluation. |
| `max_decision_jumps` | 10 | 1 to 100 | Chained decisions in one pass. |
| `revision_cache_mb` | 16 | 0 to 4,096 | RAM cap of the revision cache. `0` keeps none. |

A value outside the range is refused with the name of the key. The G9 gate comes on in the installation default
(`[jev].gates.g9`), and each agent may switch it off in the `jev_json`. See [configuration.md](../reference/configuration.md).

### 5.2 Commands

- `poph flow validate|publish|list|show|diff|format|release|withdraw`. After the first publication, `publish` requires `--if-match`. Use `release` and `withdraw` to change an agent's access to a flow. See [README.md](../guides/operations/README.md) (section 7).
- `poph case list|show`, with filters `--status`, `--agent`, `--channel` and `--since`. It reads the database
  directly and uses the same functions as the API, so its JSON is the same. Exit codes: `0` success; `1` business
  error (case not found or from another org, invalid filter); `2` wrong usage, decided by the parser. With `--json`,
  `report_version` is `1` and changes only if the shape changes.
- `poph doctor` reports whether the engine is running and shows the active limits.
- `poph --offline backup export|import`: backups include flows, revisions and permissions. With `--with-conversations`, they also include Cases and their history. Imports refuse to overwrite by default ([backup-format.md](../reference/backup-format.md)).

The flow CLI opens the database directly and shares compilation, validation, publishing, comparison and
formatting with the API. Commands that read or write org data require `--org`. Validation can run
without an org when no department resolution is needed. Formatting needs no org and writes the script
only with `--write`.

Publishing compiles the script first to get the slug from its `id`. An invalid script causes no flow
write. The publication operation records the draft, revision and publication audit together, once.
The CLI exits with `0` on success, `1` on command failure, and `2` on incorrect usage. JSON output
uses the API representations and includes `version_report: 1`.

### 5.3 API

There are 19 new routes: 12 for flows and per-agent permission, and 7 for Cases and executions. All of them are
under the organisation token, with `If-Match` on the writes. Paths, bodies and errors are in [api.md](../reference/api.md). The
generated client and `schema.d.ts` were regenerated in FX-32. The routes enter the cluster forwarding
(`cluster_forwarding.rs`, `flow_and_case_routes_are_forwarded_to_owner`).

### 5.4 Metrics

They only exist with `[flows] active = true`. State of each one, checked in the code:

- **Incremented today:** `poph_flows_cache_*`, `poph_flows_evictions_total` and `poph_flows_revisions_*` (cache);
  `poph_flows_g9_started_total`, `poph_flows_g9_none_total`, `poph_flows_g9_below_threshold_total` and
  `poph_flows_g9_fallback_total` (turn); `poph_flows_effects_pending_total`,
  `poph_flows_effects_sent_total` and `poph_flows_effects_failures_total` (effect loop);
  `poph_flows_executions_started_total`, `poph_flows_executions_completed_total`,
  `poph_flows_executions_abandoned_total`, `poph_flows_executions_failures_total` and
  `poph_flows_rule_errors_total` (the `poph-store`, the only place that writes `flow_executions` — FX-40).
- **How the execution counters count:** at the opening (turn, reserve and API), at the outcome of the transition
  (concluded, abandoned or failed), at the closing of the Case (`atendimento_encerrado`), at the deletion of the
  flow with `force` (`fluxo_excluido`) and, in the case of a rule error, when the rule does not evaluate.
  Repeating the idempotency key does not add again. The CLI and `poph migrate` write to the database without
  publishing a catalogue, so they do not count — the number belongs to the instance that runs with `poph serve`.

### 5.5 Retention, backup and cluster

- **Retention:** it deletes no Cases, executions, steps, events, effects, flows or revisions ([retention.md](retention.md)).
- **Backup:** round trip with flows, revisions and permissions; with conversations, also the Cases and the history. A
  backup in the previous format (without the Cases block) imports and recreates one Case per conversation
  ([backup-format.md](../reference/backup-format.md)).
- **Cluster:** the flow and Case routes go to the instance that owns the organisation ([cluster.md](cluster.md)).

### 5.6 When a flow does not start

The step by step to discover the reason is in [README.md](../guides/operations/README.md), in the flows section.

## 6. Limits and what has not been tested

- **G9 with the real Jev: measured in the laboratory, not in production.** The FX-37 measurement (with Willian's
  authorisation and the Jev key) gave 48/50 of correct behaviour in both runs; the set is 50 lines written to be
  measured, not real traffic. Numbers and recommendation in [jev.md](jev.md) §5-I.
- **No real LLM, WhatsApp, Matrix or Synapse.** The end-to-end proof (`flows_e2e.rs`) uses fake LLM, Jev and
  Evolution, without network and without a credential.
- **Full CI not run.** `scripts/ci.sh` (Console, `cargo deny`, `cargo audit` and aarch64 check) was not executed in
  the deliveries. The tests of the affected crates, `clippy` and `fmt` were run. The ARM64 check depends on
  authorisation (VM3).
- **Execution counters only in the instance that serves.** They are counted in the `poph-store`, from the catalogue
  that `poph serve` publishes on startup (FX-40); the CLI and `poph migrate` do not publish and do not count. After
  restarting the process, the counters start at zero with the rest of `/metrics`.
- **A "once" notification is guaranteed in layers.** A server crash between the send and the write of `sent` may
  repeat the effect (accepted, see §4).
- **Measurements on a loaded machine.** The station had other builds running; the comparisons were interleaved. The
  RAM was measured with a flow of 8 steps; the target of 40 nodes is a linear extrapolation, not a measurement.
  There is no measurement on ARM64 nor under production load.
- **Large allocation in Starlark.** `"x" * 10**9` is cut by the deadline, not by the memory limit: the allocation
  gets close to 2 GB before the cut ([flow-language.md](../reference/flow-language.md), §3.4).
- **No retention policy of its own for Cases.** Willian's decision of 23/11/2026: Cases are not deleted, there is no
  retention of their own (D-31 in [decisions.md](../project/decisions.md)).
- **PRD §15 decisions confirmed by Willian on 23/11/2026** (D-31 in [decisions.md](../project/decisions.md)): the G8 does not
  close the service, Cases are not deleted and the `notify_whatsapp` effect without an integration stays
  `pending` (it does not go to `failed` after the attempt limit). They remain in force without his decision:
  there is no "for all agents" grant (only the per-agent permission) and the cap of 20 flows per agent is
  implemented.
- **No interface.** The Console UI does not change (decision W8). The visual flow editor is left for later.
- **Migration numbering.** Migration `0014` does not exist in the repository; the sequence goes from `0013` to
  `0015`. It is not of the module and was not filled in.

## 7. Where each thing is proven

| Subject | Tests or reports |
|---|---|
| Case in every creation and closing path | `poph-store/tests/cases_invariant.rs`, `cases_migration.rs` |
| Schema (tables, triggers, one active execution) | `poph-store/tests/flows_migration.rs`, `flows_repo.rs` |
| Language (compiler, validator, rules, limits) | `poph-flows/tests/compiler.rs`, `validator.rs`, `rules.rs`, `limits.rs` |
| Engine (start, actions, decisions, end, effects) | `poph-flows/tests/engine.rs`, `engine_outcome.rs`, `poph-store/tests/flow_executions.rs` |
| Gate G9 and turn | `poph-jev/tests/g9_flow.rs`, `poph-agent/tests/flow_turn.rs`, `flow_tools.rs` |
| Parity with the predecessor engine | `poph-flows/tests/parity.rs` and [flow-parity.md](../project/history/flow-parity.md) |
| API, permission, Cases and human actions | `poph-server/tests/agent_flows.rs`, `cases_read.rs`, `cases_actions.rs`, `org_isolation.rs` |
| CLI | `poph/tests/cli_flow.rs` |
| Backup | backup tests in `poph-store` (19), `poph-server/tests/backup_http.rs` (9) and `poph/tests/cli_backup.rs` (6) |
| Retention and cluster | `poph-retention/tests/database.rs`, `poph/tests/cli_retention.rs`, `poph-server/tests/cluster_forwarding.rs` |
| End-to-end proof | `poph-server/tests/flows_e2e.rs` (7 tests) |
| Sent document (variable PDF) | `poph-server/tests/integration/document_flow_e2e.rs`, `document_delivery.rs`, `document_link_delivery.rs`, `public_document_links.rs` |
| Execution counters | `poph-server/tests/flows_counters.rs` (7 tests) and the counters case in `flows_e2e.rs` |
| Performance | section [Measurements](#measurements) below |


## 8. Crate layout

`poph-flows` is pure: no I/O, no database, no network. It depends on `poph-types` and the script
library (Starlark) only, and imports no other workspace crate.

Dependencies, with the reason each one is there:

- `starlark` 0.14.3 is the script language (FX-01).
- `blake3` comes from the workspace with its `pure` feature. That keeps this crate in the
  station's aarch64 `cargo check`.
- `sha2` 0.11 builds the cache key (FX-19). It is the same SHA-256 as `source_sha256` in
  `flow_revisions`. That version is already built by `poph-files`, `poph-rag` and `poph-store`,
  so no new package enters the build.
- `serde` comes from the workspace. The IR is stored in `flow_revisions.definition_json` and
  compared byte by byte, and serde gives it a stable form.

| Module | Responsibility |
|---|---|
| `compilador` | script → IR, with shape diagnostics. |
| `validator` | semantic diagnostics over the IR and department resolution. |
| `rules` | combinators and advanced functions (`def`), with tick, heap and deadline caps. |
| `engine` | one run of an execution: start, record fields, run an action, advance, resolve decisions, reach the end, abandon and produce effects. |
| `prompt` | the step block of the prompt and its rendering. |
| `diff` | difference between revisions in plain language. |
| `formatter` | canonical form of the script (script ⇄ structure). |
| `cache` | cache of compiled revisions (LRU with an MB cap, single-flight and fail-closed). |
| `ir`, `language`, `diagnostics` | the compiled structure, the dialect and the closed diagnostic list. |

The IR schema rules (every field always present, declaration order, additive changes only) are in
[flow-language.md](../reference/flow-language.md) §8; the closed diagnostic list, the two directions
(line/column over the text, node path over the IR) and the rule that only an error blocks a
publication are in §10.

**Load path.** A script is loaded as parse → evaluation with limits → freeze. The engine uses it to
have the module with the `def`s loaded; the compiler uses the same path as the last barrier, so with
a script of valid shape the load can only fail on a limit (§3.4).

**Declaration functions do nothing.** The functions registered in the Starlark module return `None`:
the compiler builds the IR from the syntax tree (that is what gives line and column for each
diagnostic) and the engine only needs the frozen module to evaluate the `def`s.

**Why `blake3` is a dependency.** It comes with Starlark and has no direct use in this crate: the
cache key uses `sha2`, the same `sha256` as `flow_revisions.source_sha256`. `use blake3 as _;` only
marks the dependency as used, because the Rust `unused_dependencies` lint breaks clippy with
`-D warnings`.

### 8.1 Cache of compiled revisions (`cache`)

- A published revision is immutable, so the cache key is the flow id, the revision number and the
  sha256 of the script text. The hash is what closes the key: the publisher stores it in
  `flow_revisions.source_sha256`, and the cache computes the same value from the text
  (`sha256_of_source`). `RevisionKey::with_hash` takes the value already stored in the database.
- Loads are single-flight: concurrent calls for the same key load once and the others wait for that
  result. A waiter stops waiting after 30 s (`MAX_BATCH_WAIT`) and loads by itself, so a loader
  that vanished (panic) cannot block the key.
- A failed load (`ir_divergent`, `invalid_flow`) is returned as a typed error and is not cached.
  The cache keeps working; the execution ends in failure (FLXR06) and the rest of the module is
  unaffected.
- The cap is in bytes. `RevisionCache::new` takes megabytes, the unit of
  `flows.revision_cache_mb`; the default is 16 MB. Each entry weighs twice the length of the
  canonical JSON of the IR plus 256 bytes. The RAM measurement (`ram_per_revision_measured`) found
  5,857 to 6,389 bytes per revision for 3,666 bytes of JSON, a factor of 1.60 to 1.74; the factor 2
  errs on the safe side, so the cache sits a little below the cap in real RAM.
- Eviction removes the least recently used entry that no caller holds (the `Arc` count is 1).
  If there is still no room, the new revision is not cached (counted in `not_cached`) and the call
  still returns the IR. A full cache never fails an execution; it only stops speeding it up.
  A revision larger than the cap is not cached. A cap of 0 caches nothing and is not an error.
- Eviction scans the entries (O(n)); this is intended, since the cap holds dozens of revisions.
  One cache per process; `Clone` shares the state. The mutex tolerates poisoning.
- The cache reads no configuration, touches no database and no clock (the order of use is a
  counter), and keeps no entry forever.
- `get` counts as use but not as hit or miss. `load` is the entry point that counts hits, misses,
  loads and waits.

### 8.2 Prompt block (`prompt`)

- It is the volatile part of the agent prompt: what the agent sees about the flow in progress in
  this turn. The stable prefix is not built here. The same function feeds the Cases screen
  (`stage_block`, the `preview` of PRD §6.6-5): it shows what the agent would see on entering a
  step, with no values filled. A step the IR does not have is "not found" (HTTP 404).
- The text is plain English, one piece of information per line, always ending with a newline. Order: the
  flow in progress; the current step with its instruction; who is still missing (only when the
  step is `partial`); the step fields (type, required, value already filled); the actions (what
  each requires, who runs it and where it leads, in words); and the step map last.
- The essential sections come before the map on purpose: when the cap cuts, the map is cut first.
- The only text that comes from the client is the field values. Each value is quoted as JSON text,
  with quotes, line breaks and backslashes escaped, so a value that tries to open a new section
  stays one line marked as data. The header warns the agent of this.
- Deterministic: the same input gives the same bytes. Fields come in IR order and object keys
  (for example an attachment `{name, type, size}`) come sorted, so the output does not depend on
  whether `serde_json` was built with `preserve_order`.
- Cap: at most `BLOCK_CAP` characters. When it is passed, whole lines of the map are cut and
  `…` ends the block on its own line. If the essential part alone is over the cap (an instruction
  written by hand that is too long), the text is cut by characters at the cap and ends with `…`, so
  the agent still sees the start of the step. The cut depends only on the text.
- Booleans show as the canonical `sim` / `nao`.

### 8.3 Rule evaluator (`rules`)

- A rule is evaluated over a snapshot of the execution data, `{"step": {"field": value}}`, sorted
  (`BTreeMap`), so evaluation is deterministic. The data enters as a value and never as code.
- Combinators (`equal`, `different`, `greater`, `less`, `contains`, `empty`, `all_of`, `any_of`, `not_`) run in
  native Rust, outside Starlark. `function("name")` runs the `def` in the Starlark module loaded once
  per pass (`RuleEvaluator::new`) and must return `True` or `False`. A rule without `function` uses
  `RuleEvaluator::without_functions`, which loads no module.
- Missing field (not filled or `null`), by combinator:

  | Combinator | Missing field | Why |
  |---|---|---|
  | `equal` | false | there is no value to compare |
  | `different` | true | what does not exist differs from the literal |
  | `greater` / `less` | false | there is no number |
  | `contains` | false | there is no text |
  | `empty` | **true** | not filled counts as empty |
  | `all_of` / `any_of` / `not_` | combine the results above | — |
  | `function` | the `def` gets the data as it is and decides | — |

- Canonical text (`canonical_text`): `equal` compares canonical text without the outer spaces.
  Booleans accept `sim`/`nao` and `true`/`false`/`1`/`0`. A field without a single text (a list)
  is false, so `different` is true. An attachment object's text is its name. Numbers are written
  without trailing zeros (`123`, `12.5`).
- `greater` / `less` compare numbers. Text that is a number compares by its number (`"12"` is greater
  than `"9"`). Text that is not a number, a list, an object or a boolean gives false (the publish
  warning FLX60). A literal that is not a number is `invalid_rule`: the rule could never be true.
- `contains` ignores case and accents. On a list, it is true when any item contains the text.
- `preenchido` (null, text of only spaces and an empty list do not count as filled) is the same
  rule as `empty`. The engine uses it for an action's `requires` and a field's `required`, so the
  two cannot diverge.
- Time and size limits, all in the source as constants: 10,000 ticks (§3.4), 1 MiB of heap, call
  depth 128, nesting depth 32 (an IR written by hand that is deeper gives a typed error, not a
  crash), deadline 200 ms plus a 25 ms tolerance. The Starlark deadline is not preemptive: a huge
  constant computed inside a `def` (`"x" * 1000000000`) is done when the script compiles, and
  Starlark notices the deadline only seconds later (about 4 s for 10⁸, 35 s for 10⁹). So the `def`
  runs in its own thread, the caller waits at most the deadline plus the tolerance, and a rule that
  passes the limit answers `rule_limit` at once. The abandoned thread ends by itself.
- Loading the script follows the same rule: its own thread and a 1 s deadline
  (`LOAD_DEADLINE`) plus the margin. Without it, a published revision like that would stall the
  attendance turn.
- Starlark has no error type for ticks, heap or deadline, so a load or call error counts as a
  limit when its message says so (covered by a test). Any other error is `invalid_rule`.
- Two kinds of error, and both say who is at fault. `invalid_rule` is a defect of the flow's
  author: `function` without a `def`, a `def` that returned text, a `def` that failed (missing key,
  division by zero), a literal that is not a number, a field written outside `step.field`.
  `rule_limit` means the rule passed a tick, heap, call-depth or deadline limit. Neither stops the
  process or the turn: the engine (FX-13) marks the execution as `failure` (FLXR01–FLXR03) and the
  Case stays open.
- A malformed `step.field` (no dot, empty step or field) is `invalid_rule`, not a missing field.
  The compiler (FLX12) already refuses this shape, but the IR can come from outside.
- `snapshot_from_json`: unreadable text or JSON that is not an object is a rule error (FLXR05 in the
  engine). Nothing is evaluated on half the data.

### 8.4 Script compilation (`compilador/form`)

- The script is read as a syntax tree and is never executed: there is no interpreter call and no allocation guided by script data. The only Starlark evaluation is loading the module (`language::load_module`), which runs after the shape is valid and the limits are set.
- Two passes, on purpose. **Collection** turns each declaration into a raw structure that keeps the position of each piece, and checks the local shape (unknown argument, wrong type, invalid id, combinator arity). **Closure** runs with every declaration known: it resolves destinations (`start`, `goes_to`, `then`, `otherwise`), checks each rule against its step and field, detects decision cycles and emits the reach and use warnings. A decision may point to a step declared later, and a `def` may be used before it is defined; only the closure pass can know that.
- The IR is produced only when there is no error. Warnings do not block it.
- `FLX62` (step with an actor and no action for that actor) is reported only when every action in the step is restricted to an actor. An action without `actor` is run by any actor, so the warning would be false.
- The body of a `def` loses its trailing blank lines. The text of a `def` runs up to the next declaration and would otherwise carry the spacing after it. The IR must not depend on the file's formatting, so the canonical formatter can print the `def` again without that spacing.

### 8.5 Script compiler (`compilador`)

- `compile` is the entry point: it takes the `.star` text and returns the `Compiled` result
  (`schema_version = 1`, `ir`) plus the shape diagnostics with line and column. `load` is the other
  side: it takes the IR stored in a revision and the text, recompiles and checks that both are the
  same — when they are not, it fails closed with `ir_divergent` instead of guessing which of the
  two versions is right (FLXR06).
- The path is: source size → parse in the dialect (§3) → tree read, which builds the IR and the
  shape diagnostics (`form`) → module load in Starlark with limits, only to prove that the script
  loads and that the limits are really enforced. The compiler is **pure**: no database, no network,
  no clock, no file. Two compilations of the same text produce the same IR, byte by byte. The tree
  read executes nothing from the script; the module load, which runs after it, evaluates the
  top-level declarations and is where the load limits apply.
- The limits of one compilation are fixed in this version (`flow-language.md` §3.4) and exist
  as a parameter so a test can tighten them and prove they are enforced. `Limits::from_config` is
  the only point that turns the process `[flows]` configuration into compiler limits; fields
  without a key in `[flows]` (module load ticks and heap, callstack, deadline) stay at the default.
  Rule evaluation limits come from `RuleLimits::from_config`.
- Default source cap: 32 KB (`flow-language.md` §3.4 and decision D1), the default of
  `flows.max_source_bytes`; it is checked before the parse, so an oversized script is refused
  without being read.
- The IR exists only when there is **no error**: a warning does not block publishing, an error
  does. Diagnostics come in the order in which they were found (errors and warnings together).
  The node cap of the configuration (`flows.max_nodes`) is checked after the shape cap already
  enforced by the tree read; the process cap may be lower.
- `LoadFailure::code` returns the stable code used in log and API: `invalid_flow` when the text
  does not compile, `ir_divergent` when it compiles to something else.
- Parse errors: only the first line of the parser message goes into the API message, because the
  rest is the source snippet. Lines and columns are 1-based. Constructions outside the dialect
  (`load`, `lambda`, f-string, `for`, `if`, `while`, `class`, `try`) get their own code and a
  message naming the construction; any other parse error is a syntax diagnostic.
- Load errors: a message about ticks, heap, callstack, cancellation, stack overflow or recursion
  counts as a load limit (`FLX04`); a name that does not exist has its own code; anything else is
  a syntax diagnostic. The load limit only triggers on a script whose shape is already valid, so
  the only possible error there is a limit.

### 8.6 Revision diff (`diff`)

- The diff compares nodes by id, not by source order. Its deterministic output lists the flow header,
  stages in the new revision order with removals after them, decisions, ends and `def` blocks.
- A new or removed stage, decision, end or `def` is one change; its children are not repeated as
  individual changes. Effects of a new or removed stage or action are reported separately only when
  the node is reachable through an action or decision.
- `none` means text-only change, `new_services` affects only new attendances,
  `new_data_requested` means that a new value becomes necessary, `route_changed` changes the execution path,
  and `effect_triggered` adds or removes a customer message, team notice or transfer.
- For new or removed nodes, impact depends on reachability. Existing nodes use the impact of their
  own change. The module is pure; counts of attendances attached to a revision are added by the API.

### 8.7 Semantic validator (`validator`)

- `validate` checks an already compiled IR. Diagnostics use a node path because an external IR has no
  source line or column. The compiler performs the position-based checks over source text.
- The validator checks references, ids, options, actors, rules, variables, reachability, cycles and
  node limits in a deterministic order. It is pure: no database, network, clock or file access.
- `resolve_departments` preserves the first-reference order, trims department names and compares
  case-insensitively while keeping accents significant. Unknown or ambiguous names produce `FLX65`
  and a resolution with `department_id = None`; publication stores the resolution and the runtime
  effect fails closed at execution time.

### 8.8 Flow engine (`engine`)

- The engine is **pure**: it takes the compiled IR and the execution state that came from the
  database and returns the new state with the events the atomic write will store. There is no
  database, clock, network or `async`; the time and the `version` belong to the caller. The same
  input gives the same output, as many times as it runs.
- It describes, it does not persist: transaction, `version`, isolation between the case and the
  flow, event write, closing the conversation and closing the case are not its job. Reaching a
  `end(ends_service=True)` only **asks** for the close (`Result::ends_service`);
  the caller closes in the same transaction. Delivering an effect is also not its job: it returns
  `ProducedEffect` with the idempotency key, and the queue does the rest.
- `execute_action` checks in this order: execution active → idempotency key already applied →
  execution halted on a decision (resolved first) → current node is a step → the action exists in
  the step (otherwise the error carries the list of valid ones) → the actor acts in this step →
  the action is not restricted to another actor → every informed field exists with the right
  type/option → every field of `requires` is filled → store the fields, decide the advance, produce
  the effects and follow the destination. Any refusal leaves the state untouched; the exception is
  a **defective** flow (decision cycle, jump cap, rule that does not evaluate), which returns `Ok`
  with the execution marked `failure`, because the caller must persist that outcome.
- The automatic advance is derived from the **actions**, never from the step's actor list: an
  action restricted to an actor that leads forward (step or decision) requires that actor; an
  unrestricted action requires nobody; an action that goes to `end(...)` requires nobody and is
  decisive (it reaches the outcome even with another actor pending); an actor that only appears in
  the step list does not block the step; the client is never an action actor. While someone is
  missing, the step stays `partial` and `waiting` names who.
- Each accepted mutation with an idempotency key stores a `Receipt` in the state. Repeating the
  key returns `repeated = true` with the same outcome and **no** new event; in the database the
  guarantee is the unique index on the idempotency key.
- Effects come out in the declared order, with the text resolved and the key `node + index`
  (`step:<id>/0`, `action:<step>.<action>/0`), without the execution id. Two visits to the **same**
  step (a flow that loops back) reuse the key, so its `on_enter` is not enqueued twice: one
  message per effect, and a loop with `message_to_customer` in `on_enter` reaches the customer
  once.
- Interpolation applies to text only: `{step.field}`, `{case.id}` and `{client.peer}`. The `sync_calendar` arguments `start`, `end`, `title`, `location` and `executor` interpolate; the operation is a literal `create`, `update` or `remove`. A variable
  that does not exist becomes empty text (the publish warning FLX59 says so), and an unmatched `{`
  stays as it is. The `to` of `notify_whatsapp` and the department of `forward` are
  identifiers and are not interpolated.
- Field values are validated strictly against the declared type (JSON number, JSON boolean, one of
  the declared option ids) and text is stored without the outer spaces. `null` means "not filled":
  accepted in an optional field, refused in a required one. `requires` is checked **after** storing
  this call's fields and together with what the step already had, so the agent may inform the data
  in one call and ask for the action that requires it in the next.
- Field errors come out in alphabetical order **on purpose**, not in map order: in the workspace
  build `serde_json` is compiled with `preserve_order` (because of the server's `utoipa`), while
  standalone it sorts by key. The message the agent reads cannot depend on which build ran.
- Failure causes are classified. Cycle of decisions, jump cap and a rule that does not evaluate all
  leave the execution `failure` with the reason in the state; only the failed rule sets
  `rule_error`, which feeds the `poph_flows_rule_errors_total` metric (FX-40), because the database
  mirror cannot tell the cause from the reason text.
- Known limits: the ISO date check validates shape and ranges (month 1–12, day 1–31, hour/minute/
  second), not the calendar (`2026-02-30` passes); `data[step]` that is not an object is treated as
  a step without fields (the engine neither fixes nor accuses data that is not its own); who may
  abandon an execution (agent or attendant) is the caller's rule, and the engine only records who
  did it.

### 8.9 Canonical formatter (`formatter`)

- Entry points: `format(source)` and `format_with(source, limits)` compile the text (FX-10) and
  reprint the structure; `print(&ir)` goes the other way (IR → script). All three are **pure**: no
  database, clock, network or file. A script that does not compile returns `FormatFailure` with its
  diagnostics and **never partial text** ("it formatted as far as it could" does not exist); a
  warning does not block formatting. The same IR gives the same text byte for byte.
- One declaration per block, separated by one blank line and with one trailing newline, in the order
  **`flow`, `def`, `step`, `decision`**. Every `def` goes before its users — the `function("name")`
  of a decision and the calls between `def`s only resolve upward — so a `def` written at the end of
  the source moves up, and this is the one rule that supersedes the older "def at the end" line in
  [flow-language.md](../reference/flow-language.md) §9. Stage and decision order follows the IR.
- Inside a top-level declaration, one argument per line with a 4-space indent. A nested call fits on
  one line when it fits in `WIDTH` (112 columns) and opens otherwise. Three deliberate exceptions:
  `fields`, `actions` and `on_enter` of a stage are **always** open (they are the stage structure,
  one item per line, and that is what makes a review diff readable; `effects` of an action does not
  follow it and fits on the line when short); the composed combinators `all_of`, `any_of` and `not_` are
  always open (a composed rule reads as a list); and text is never split, because breaking a literal
  would change the value.
- Optional arguments at their default are not written: without `actors` the stage is `["agent"]`,
  without `required` the field is optional, without `options` the field is not `option`, and an
  empty list is not written. The three examples under `tests/flows/examples/` fit in `WIDTH` and
  come back identical once their `def`s are not out of place.
- Comments: one **attached** to a declaration — the block of `#` lines whose last line is
  immediately above the declaration — is preserved and reprinted left-aligned above it. A **loose**
  comment (inside a declaration, at the end of a line, at the end of the file, or separated from the
  declaration by a blank line) is discarded, so the canonical text is a fixed point after the first
  pass. A comment inside a `def` comes for free: the IR stores the `def` text literally.
- Known limit: the `end(...)` order in the IR follows the first appearance. Grouping `step` before
  `decision` reorders two `ends` when a decision declares a `end(...)` before a stage declares
  another. The flow content is the same (same `start`, stages, decisions and ends); only the `ends`
  list order changes, and it is the single case where `load` (FX-10) would report divergence after
  formatting. Avoiding it needs an IR that keeps the position of each declaration, which is a
  contract change.


## Measurements

**Machine:** Fedora 44, x86_64, AMD Ryzen 5 5600GT (6 cores, 12 threads), 32 GB of RAM.
**Date:** 23/11/2026, between 19:15 and 19:25 (UTC-03:00).
**Shared station:** other builds were running at the same time (`load average` between 5 and 7 at the
moments of the measurements). That is why every before/after comparison was made **interleaved**, under the same
load condition: today's absolute numbers are lower than the ones in the table of `data.md`
(station idle when they were taken), but the comparison between the two versions is not affected.

Every measurement uses `release` binaries, a `PATH` with `~/.cargo/bin` and `CARGO_INCREMENTAL=0`, in
`apps/pop-harness`.

### 1. Process RAM with revisions loaded in the cache

Command (the cache cap comes from `POPH_RAM_CAP_MB` and each value runs in its own process, because the
allocator does not return to the system what a phase released):

```text
POPH_RAM_CAP_MB=4  cargo test --release -p poph-flows --test ram -- --ignored --nocapture
POPH_RAM_CAP_MB=16 cargo test --release -p poph-flows --test ram -- --ignored --nocapture
```

Revisions of 8 steps with instructions of 200 characters: weight estimated by the cache
(`entry_weight` = JSON × 2 + 256 B) **7,592 B** per revision.

| Loaded revisions | 4 MB cap (cache fills up and evicts) | Default cap of 16 MB (the 1,000 fit) |
|---|---|---|
| 0 | 9,092 KB | 8,924 KB |
| 100 | 9,856 KB (+764 KB · **7,823 B per revision**) | 9,688 KB (+764 KB · **7,823 B per revision**) |
| 1,000 | 13,060 KB (+3,968 KB · 4,063 B per revision) | 15,956 KB (+7,032 KB · **7,201 B per revision**) |

What the cache says it kept in each case:

| Cap | Entries | Evictions | Not cached | Bytes kept |
|---|---|---|---|---|
| 4 MB | 551 | 449 | 0 | 4,187,604 B |
| 16 MB | 1,000 | 0 | 0 | 7,599,572 B |

Reading: the RSS follows the revisions that **fit** in the cap and stops growing when the cap is
reached (4 MB kept → ~4 MB of extra RSS, with 449 revisions already evicted). With the default cap,
1,000 revisions cost ~7 MB of RSS and ~9 MB are still left within the 16 MB of
`flows.revision_cache_mb`.

**Against the [proposed] target:** FX-01 proposed **≤ 300 KB per loaded flow**. The measured revision
costs **7.2 to 7.8 KB** real — ~2.6% of the target. Limit: the measured flow has 8 steps and the target speaks of
40 nodes; extrapolating linearly in number of nodes (which was **not** measured), 40 nodes would be at
~36–39 KB, still far below the target.

### 2. Message write throughput before and after the Case in the conversation

Command:

```text
cargo test --release -p poph-store --test throughput -- --ignored --nocapture
```

"Before" is an isolated copy of the tree (its own worktree in `/tmp`, its own build target) with **a
single** difference: the creation of the Case removed from `Conversations::create`. It is the write path of
before FX-07, assembled by hand because that state is not in the history of this repository. The
runs were interleaved (before, after, before, after…), three on each side.

| Scenario | Before (without Case) | After (with Case) | Difference |
|---|---|---|---|
| one thread, no batch | 19,232 · 22,460 · 23,349 msg/s | 23,243 · 22,355 · 19,986 msg/s | +0.8% (averages), overlapping ranges |
| 32 concurrent, batch of 512 | 61,923 · 65,447 · 66,832 msg/s (average 64,834) | 62,991 · 64,639 · 57,075 msg/s (average 61,568) | **−5.0%** |
| 256 concurrent, batch of 512 | 71,577 · 70,779 · 67,051 msg/s (average 69,802) | 67,707 · 61,271 · 65,527 msg/s (average 64,835) | **−7.1%** |
| constant arrival of 2,000 msg/s | p50 54–76 µs, p95 87–111 µs | p50 59–69 µs, p95 96–115 µs | p95 +4 to +9 µs |

**Regression above 10%: none.** The largest difference is −7.1% with 256 writers, within the
dispersion of the three runs and with overlapping ranges (the slowest run of one side is worse than the
fastest of the other). Both versions stay **above** the D-07 target (≥ 50 thousand msg/s) and **below**
the p95 of 5 ms at the arrival of 2,000 msg/s.

What the Case really costs is in the **conversation creation**, which is the rare path (once per
service, not per message). Isolated measurement, 200 samples per run, three runs on each side,
in the same pair of trees:

| `Conversations::create` | Runs (p50 / p95) | Throughput |
|---|---|---|
| Before, without Case | 84 / 156 µs · 81 / 125 µs · 79 / 126 µs | 10,160 to 11,465 conversations/s |
| After, with Case | 281 / 402 µs · 292 / 432 µs · 281 / 410 µs | 3,262 to 3,382 conversations/s |

That is: **+~200 µs per conversation** (p50 ~80 → ~285 µs, about 3.5×), paid once per
service. A message neither reads nor writes a Case, and that is what the table above shows.

### 3. Latency of the atomic transition (`apply_transition`)

Command:

```text
cargo test --release -p poph-store --test transicao_latencia -- --ignored --nocapture
```

Two runs; each with its own database and the samples in series (one thread). The transition is a single
write in the `poph-store` writer.

| Scenario | p50 | p95 | p99 | Throughput in series |
|---|---|---|---|---|
| in the step (state + 2 events + 1 effect) | 211 · 219 µs | 248 · 344 µs | 346 · 428 µs | 4,244 to 4,614/s |
| advancing from a step (state + 3 events + row of the new step) | 297 · 301 µs | 454 · 491 µs | 486 · 537 µs | 2,933 to 3,027/s |
| `end` that closes the service (closes conversation **and** Case) | 406 · 427 µs | 503 · 684 µs | 567 · 800 µs | 2,312 to 2,543/s |

Reading: the most expensive transition (the one that closes the service and closes conversation and Case in the
same write) stays at **~0.4 ms p50 and ~0.7 ms p95** — within the p95 of 5 ms that D-07 fixes for writing, and far
below the cost of a call to the text model. There is no specific target for the transition in the
PRD; these are the first numbers.

### 4. Cost of G9 in the batch, with 20 flows

Command:

```text
cargo test --release -p poph-jev --test g9_medicao -- --ignored --nocapture
```

State of a turn with an available base and an agent answer, so that the batch has more than one
question (G3 and G8 also ask). Trigger text of each flow at the maximum the question accepts
(400 characters), which is the worst case. The measured time is that of the Harness **before** the call — assembling
the state, assembling the questions and serialising the request (`FakeJev`, without network). Two runs.

| Batch | Questions | p50 | p95 | Serialised request | State | Questions |
|---|---|---|---|---|---|---|
| without a granted flow (G9 not applicable) | 2 | 30 · 32 µs | 56 · 76 µs | 2,521 B | 444 B | 2,077 B |
| 20 flows, G9 on | 3 | 181 · 183 µs | 250 · 266 µs | **42,057 B** | **19,399 B** | **22,658 B** |
| 20 flows, G9 switched off by the flag | 2 | 88 µs | 113 · 115 µs | 21,476 B | 19,399 B | 2,077 B |

Reading:

- the G9 on top (20 flows with long texts) adds **one question**, **~22.7 KB of criteria** and
  **~19.4 KB of state** to the request — the request goes from ~2.5 KB to ~42 KB, and the cost of assembly and
  serialisation goes from ~30 µs to ~180 µs;
- the state carries the 20 flows **even with the gate flag off** (21.5 KB of request): switching the
  G9 off saves the question, not the state;
- the size of the request is what becomes an input token in the Jev; how much that costs in money and latency
  is the measurement with the real Jev (FX-37), which depends on authorisation.

### Comparison with the targets and with D-07

| Target | Number | Result |
|---|---|---|
| FX-01 [proposed]: RAM per loaded flow ≤ 300 KB | 300 KB | **met**: 7.2–7.8 KB per revision of 8 steps |
| D-07 [official since 23/11/2026]: message write ≥ 50 thousand msg/s | 50,000 | **met**: 57,075–66,832 msg/s with 32 and 256 writers |
| D-07 [official since 23/11/2026]: write p95 ≤ 5 ms with 2,000 msg/s | 5 ms | **met**: 96–115 µs |
| `flows.revision_cache_mb` = 16 MB (PRD §9) | 16 MB | **respected**: 1,000 revisions fit in 7.6 MB kept; above the cap, it stops growing |
| PRD §11: no network call inside the transaction | — | **confirmed**: 0.4–0.7 ms p95 in the transition that closes the service |
| CI and the rest of D-07 (12 KB per idle agent, 150 MB with 10 thousand agents, ARM64) | — | **not measured here** — still pending, as before this task |

The two D-07 targets (≥ 50 thousand msg/s and p95 ≤ 5 ms) became **official on 23/11/2026**, by a
maintainer decision taken after this measurement: the decision makes official what was already measured, and
no number in this section changed with it (D-31 in [decisions.md](../project/decisions.md)). The FX-01 target
(≤ 300 KB per loaded flow) **remains proposed**, and the rest of D-07 (12 KB per idle agent,
150 MB with 10 thousand agents, ARM64) remains **not measured**. HR-55 (load test at scale)
remains suspended and **was not** reopened.

### What was not measured

- **G9 with the real Jev** (FX-37): provider response time, correctness of the choice and cost in tokens.
  FX-36 measures only what the Harness spends before calling.
- **Full turn**: end-to-end time of a customer message until the answer with a flow
  step, and the cost of the step block in the prompt (FX-18/FX-23 already measure the block in characters).
- **Effect delivery** (FX-21): queue throughput and time of `message_to_customer` on the real WhatsApp.
- **ARM64 and load at scale**: they require VM3 and HR-55, with authorisation.
- **Flow of 40 nodes**: the RAM measurement used a flow of 8 steps; the comparison with the FX-01 target
  for 40 nodes is a linear extrapolation, not a measurement.
