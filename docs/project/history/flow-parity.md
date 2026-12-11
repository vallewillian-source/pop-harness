> **History, frozen.** This page is the traceability record of the parity between the Harness flows engine
> and its predecessor engine. It is not maintained as a current reference; the living documents are
> [`flows-and-cases.md`](../../concepts/flows-and-cases.md) and [`flow-language.md`](../../reference/flow-language.md).

# Parity with the predecessor engine

The Harness engine replaces the POP Atende one (`apps/backend/core/cases/state_engine.py`). This document
settles the account: **every row of the PRD §8 table** ("What changes in relation to POP Atende") with the
test that proves it or, when it cannot be proven in the pure crate, the reason.

The suite that gathers the cases that **remain** is `crates/poph-flows/tests/parity.rs`. Each case in it
quotes in its comment where it came from in Python — the POP Atende test
(`apps/backend/tests/test_cases/`) or the function (`state_engine.py`, `conditionals.py`,
`validators.py`).

Behaviour that the PRD **removed** is not reproduced: the Python tests that only existed to prove what was
removed (`completion` `any`/`all`, automatic transition by breadth-first search, `client`/`provider` actors,
`next_step: "closed"` closing the Case) were left out, and where it makes sense the suite itself proves that
the removal holds — those cases are named as such.

## The PRD §8 table, row by row

| # | PRD §8 row (before → now) | Test that proves it |
|---|---|---|
| 1 | Flow of the **agent** (`linked_template_id`) / org template with association → **flow of the org**, permission per agent | `crates/poph-server/tests/agent_flows.rs::agent_flows_list_replace_version_cap_isolation_and_audit` (FX-28: list of the agent's flows, `If-Match`, cap of 20, isolation between orgs and audit) |
| 2 | A Case is only born with the flow → **a Case is always born with the conversation** | **Not testable in `poph-flows`**: the engine is pure and does not create a Case. That is FX-20 (`poph-store`: Case opened with the conversation, flow as a sub-item). Justification recorded here until that task. |
| 3 | `next_step: "closed"` closes the Case; state `closing_pending` → `end(...)` concludes **only the execution**; closing the service is an explicit decision | `paridade::closed_do_pop_atende_virou_end_that_conclui_a_execution`, `paridade::end_only_asks_for_closure_when_it_declares_that`, `paridade::not_exists_state_closing_pending`, `paridade::execution_closed_not_accepts_action` |
| 4 | Several active Cases per conversation (up to 3 in the prompt) → **one active execution per Case** | **Not testable in `poph-flows`**: the engine knows neither Case nor concurrency; the guarantee is the partial unique index of `flow_executions` (FX-20, PRD L6). The type documents the rule (`poph_types::StatusExecution`). |
| 5 | `completion` `auto`/`any`/`all` → **only the `auto` behaviour** | `paridade::auto_stays_partial_when_missing_o_other_actor_restrito` and `paridade::auto_advances_when_second_actor_restricted_acts` (the `auto` behaviour); `paridade::auto_a_action_that_takes_to_end_e_decisiva_with_other_actor_pending`. The criterion **is not declared** in the IR (the step has no criterion field), so there is no way to choose `any`/`all`: `test_any_completion_advances_immediately` and `test_any_completion_keeps_first_action_wins` **were not ported** (they prove what was removed). |
| 6 | Actors `client`, `attendant`, `agent`, `system`, `provider`, `operator` → `agent`, `attendant` (and internal `system`) | `paridade::so_existem_two_actors_of_action`, `paridade::actor_outside_of_actors_of_step_e_refused`, `paridade::action_restrita_to_attendant_refused_for_o_agent`. `test_all_completion_closes_when_last_actor_confirms` (actor `client`), `test_provider_negotiation.py` and `test_provider_interactions.py` **were not ported**: the actor does not exist. |
| 7 | Automatic transition: the engine executes intermediate actions by breadth-first search → **removed**: error listing the valid actions | `paridade::action_missing_returns_as_valid_e_not_changes_nothing` (returns the valid ones and executes nothing) and `paridade::auto_a_action_that_takes_to_end_e_decisiva_with_other_actor_pending` (no action of another actor runs on its own). Python has no test dedicated to the breadth-first search: the origin is `state_engine.execute_action`. |
| 8 | Conditional: `pop_expr` expression in text, or simple rule → **declarative combinators** (`equal`, `greater`, `contains`, `empty`, `all_of`, `any_of`, `not_`) **or** `def` | `parity::conditional_with_operators_pop_atende_chooses_branch` (each operator of `TestEvaluatePopExpr`, including `>=` assembled as `not_(less(...))`), `parity::two_conditionals_chained_choose_step_final`, `parity::conditional_with_def_chooses_branch`. Error difference: `test_unknown_variable_raises` raised `Unknown conditional variable`; here a missing field has fixed semantics per combinator (§6.1 of the language) and the real defect becomes an **execution in `failure`** — `parity::conditional_to_missing_step_fails_closed`, plus the `FLX21`/`FLX22` warnings of `tests/compiler.rs`. |
| 9 | Notification and forwarding were "satellite" nodes linked by edges → **effects** inside the action or the branch | `paridade::notification_e_encaminhamento_saem_as_effect_of_action` and `paridade::message_of_entry_of_step_sai_to_start_a_execution` (the step's `messages`). The structure of the Python "node `forward`" (`test_department_forward.py`) **was not ported**: it is template validation, and forwarding became an effect (`Effect::Forward`). |
| 10 | A variable that does not exist in the message becomes empty, **without a warning** → becomes empty **and** warns on publish | `parity::missing_variable_in_text_renders_empty` (the text comes out with the segment empty) + `FLX59` in `tests/compiler.rs` (the warning on publication, inside `cases()`, required by `each_code_list_closed_has_case`). |
| 11 | Flow selection by the Jev, LLM fallback → **the same (G9)**, but the **code starts** the execution before the model | **Not testable in `poph-flows`**: the G9 gate is FX-22 and lives in the turn. The engine only receives `start(ir)`, which has no Jev and no model. |
| 12 | Initial step marked by `is_entry` → **`start = "id"`** in `flow(...)` | `paridade::start_is_declared_in_flow_not_marked_on_step` (the entry is the declared `start`, not the first step in the list) |
| 13 | Executor/assignment, calendar, PDF, providers → **out** | **Out of scope** (PRD §4). The list of Python cases that were left without an equivalent is in the section "Without equivalent" below. |

## Other differences observed (outside the §8 table)

Differences that appeared while porting the cases, all intentional:

| Difference | Test |
|---|---|
| POP Atende discovered the closing step **by name** (`find_completion_step_key`: "Encerrado", "Fechamento", "FIM"); here the closing is declared in `end(ends_service = True)` | `paridade::o_closure_e_declared_e_not_deduzido_by_name_of_step` |
| Conditional that points to a step that does not exist: Python stood still at the node; here the engine **fails closed** (`ir_divergent`) | `parity::conditional_to_missing_step_fails_closed` |
| `max_length` of text and `min`/`max` of number do not exist in the language: the type is checked, the limits are not | `paridade::field_of_text_refusal_number`, `paridade::field_of_number_refusal_text` |
| `data` checks the **shape and ranges** of ISO 8601, not the calendar: `2026-02-30` passes. Python's `datetime.fromisoformat` would refuse it | **No test of its own** (it is a known limit of the engine, documented in `docs/concepts/flows-and-cases.md` §8.8). Whoever consumes the date validates the calendar. |
| The global state of the Case (`open`, `awaiting_executor`, `closing_pending`, `closed`) became `RecordStatus` (`open`/`closed`) + `ExecutionStatus` (`active`, `completed`, `abandoned`, `failure`). `awaiting_executor` does not exist: executor assignment is out | `paridade::not_exists_state_closing_pending` (the closed list of execution situations). `test_awaiting_executor_state`, `test_open_state_with_executor` and `test_derive_global_state` **were not ported**: they talk about executor assignment, which left the scope. |
| `pending_client_interaction` (the step that waits for the customer's answer) does not exist: the customer is not an actor | No equivalent (see below) |

## Ported behaviour: where each case is

| Behaviour that remains | Cases in `parity.rs` |
|---|---|
| `auto` advance | `auto_advances_when_only_required_actor_is_who_acted`, `auto_stays_partial_when_missing_o_other_actor_restrito`, `auto_advances_when_second_actor_restricted_acts`, `auto_os_two_actors_chegam_to_same_target_in_qualquer_order`, `auto_actor_without_action_own_not_lock_a_step`, `auto_a_action_that_takes_to_end_e_decisiva_with_other_actor_pending` |
| Action restricted by actor | `action_restrita_to_attendant_refused_for_o_agent`, `actor_outside_of_actors_of_step_e_refused`, `action_missing_returns_as_valid_e_not_changes_nothing`, `execution_closed_not_accepts_action` |
| Chain of conditionals | `condicional_with_os_operadores_do_pop_atende_escolhe_o_ramo`, `two_conditionals_chained_choose_step_final`, `condicional_with_def_escolhe_o_ramo`, `condicional_that_goes_for_step_missing_failure_closed` |
| Required fields | `field_required_missing_returns_a_list` |
| Field types | `field_of_text_refusal_number`, `field_of_number_refusal_text`, `field_of_option_refusal_value_outside_of_list`, `field_of_data_accepts_iso_e_refusal_text_free` |
| `closed` → `end` | `closed_do_pop_atende_virou_end_that_conclui_a_execution`, `end_only_asks_for_closure_when_it_declares_that`, `o_closure_e_declared_e_not_deduzido_by_name_of_step` |
| Actors | `so_existem_two_actors_of_action` |
| Effects | `notification_e_encaminhamento_saem_as_effect_of_action`, `message_of_entry_of_step_sai_to_start_a_execution` |
| Variable that does not exist | `variable_missing_no_text_sai_empty` |
| Start of the flow | `start_is_declared_in_flow_not_marked_on_step` |

## Without equivalent: what was left out and why

Cases of the POP Atende suite that have **no** equivalent in the Harness, because the subject is outside the
scope of the module (PRD §4). They are not a failure: they are a smaller scope, and they come back through a
specification of their own.

| Subject | Python cases/functions | Why there is no equivalent |
|---|---|---|
| Executor and assignment | `test_executor_selection.py`, `test_executor_sync.py`, `test_awaiting_executor_state`, `test_open_state_with_executor` | Assigning an executor to the Case is out (PRD §4); the Harness has no executor per Case. |
| Calendar | `test_calendar.py`, `test_calendar_sync_config.py`, `test_scheduled_transitions.py`, `test_calendar_action_uses_current_step_definition`, `_extract_event_date*` | CalDAV integration is out; `calendar_action` does not exist in the language. |
| PDF and documents | `documents`/`messages` of the template, `test_seed_*` that build a document | Document generation is out (the documents module is another one). |
| Providers | `test_provider_interactions.py`, `test_provider_negotiation.py`, `test_all_completion_closes_when_last_actor_confirms` | The `provider` and `client` actors do not exist in the Harness (PRD §8, actors row; decision D5). |
| Waiting for the customer | `pending_client_interaction_json`, `test_all_completion_closes_when_last_actor_confirms` | The customer talks through the channel, and does not execute a step action. |
| Template CRUD and API | `test_api.py`, `test_template_crud.py`, `test_case_service.py`, `test_tools.py` | The Harness flow API is another one (`/admin/v1/orgs/{org}/flows`, FX-27/FX-32) and editing is done by script (FX-16). |
| Event recording and queue | `test_events.py`, `test_outbox.py`, `test_matrix_projection.py` | The engine returns the events; recording, queueing and delivering belong to `poph-store` (FX-20/FX-21). |
