# Parity with POP Atende (FX-15)

> **English copy.** Text the product prints (UI labels, CLI output, log lines, error messages and prompts) is
> shown here in English translation; identifiers, commands, routes, configuration keys, metrics and test names
> are kept literally as published. The classes of retained Portuguese are listed in `AUDIT_REPORT.md`.

The Harness engine replaces the POP Atende one (`apps/backend/core/fichas/state_engine.py`). This document
settles the account: **every row of the PRD §8 table** ("What changes in relation to POP Atende") with the
test that proves it or, when it cannot be proven in the pure crate, the reason.

The suite that gathers the cases that **remain** is `crates/poph-flows/tests/parity.rs`. Each case in it
quotes in its comment where it came from in Python — the POP Atende test
(`apps/backend/tests/test_fichas/`) or the function (`state_engine.py`, `conditionals.py`,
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
| 3 | `next_step: "closed"` closes the Case; state `closing_pending` → `fim(...)` concludes **only the execution**; closing the service is an explicit decision | `paridade::closed_do_pop_atende_virou_fim_que_conclui_a_execucao`, `paridade::fim_so_pede_o_fechamento_do_atendimento_quando_declara_isso`, `paridade::nao_existe_estado_closing_pending`, `paridade::execucao_encerrada_nao_aceita_acao` |
| 4 | Several active Cases per conversation (up to 3 in the prompt) → **one active execution per Case** | **Not testable in `poph-flows`**: the engine knows neither Case nor concurrency; the guarantee is the partial unique index of `fluxo_execucoes` (FX-20, PRD L6). The type documents the rule (`poph_types::StatusExecucao`). |
| 5 | `completion` `auto`/`any`/`all` → **only the `auto` behaviour** | `paridade::auto_fica_parcial_quando_falta_o_outro_ator_restrito` and `paridade::auto_avanca_quando_o_segundo_ator_restrito_age` (the `auto` behaviour); `paridade::auto_a_acao_que_leva_ao_fim_e_decisiva_com_outro_ator_pendente`. The criterion **is not declared** in the IR (the step has no criterion field), so there is no way to choose `any`/`all`: `test_any_completion_advances_immediately` and `test_any_completion_keeps_first_action_wins` **were not ported** (they prove what was removed). |
| 6 | Actors `client`, `attendant`, `agent`, `system`, `provider`, `operator` → `agente`, `atendente` (and internal `sistema`) | `paridade::so_existem_dois_atores_de_acao`, `paridade::ator_fora_dos_atores_da_etapa_e_recusado`, `paridade::acao_restrita_ao_atendente_recusada_para_o_agente`. `test_all_completion_closes_when_last_actor_confirms` (actor `client`), `test_provider_negotiation.py` and `test_provider_interactions.py` **were not ported**: the actor does not exist. |
| 7 | Automatic transition: the engine executes intermediate actions by breadth-first search → **removed**: error listing the valid actions | `paridade::acao_inexistente_devolve_as_validas_e_nao_muda_nada` (returns the valid ones and executes nothing) and `paridade::auto_a_acao_que_leva_ao_fim_e_decisiva_com_outro_ator_pendente` (no action of another actor runs on its own). Python has no test dedicated to the breadth-first search: the origin is `state_engine.execute_action`. |
| 8 | Conditional: `pop_expr` expression in text, or simple rule → **declarative combinators** (`igual`, `maior`, `contem`, `vazio`, `e`, `ou`, `nao`) **or** `def` | `parity::conditional_with_operators_pop_atende_chooses_branch` (each operator of `TestEvaluatePopExpr`, including `>=` assembled as `nao(menor(...))`), `parity::two_conditionals_chained_choose_step_final`, `parity::conditional_with_def_chooses_branch`. Error difference: `test_unknown_variable_raises` raised `Unknown conditional variable`; here a missing field has fixed semantics per combinator (§6.1 of the language) and the real defect becomes an **execution in `falha`** — `parity::conditional_to_missing_step_fails_closed`, plus the `FLX21`/`FLX22` warnings of `tests/compiler.rs`. |
| 9 | Notification and forwarding were "satellite" nodes linked by edges → **effects** inside the action or the branch | `paridade::notificacao_e_encaminhamento_saem_como_efeito_da_acao` and `paridade::mensagem_de_entrada_da_etapa_sai_ao_iniciar_a_execucao` (the step's `messages`). The structure of the Python "node `forward`" (`test_department_forward.py`) **was not ported**: it is template validation, and forwarding became an effect (`Efeito::Encaminhar`). |
| 10 | A variable that does not exist in the message becomes empty, **without a warning** → becomes empty **and** warns on publish | `parity::missing_variable_in_text_renders_empty` (the text comes out with the segment empty) + `FLX59` in `tests/compiler.rs` (the warning on publication, inside `cases()`, required by `each_code_list_closed_has_case`). |
| 11 | Flow selection by the Jev, LLM fallback → **the same (G9)**, but the **code starts** the execution before the model | **Not testable in `poph-flows`**: the G9 gate is FX-22 and lives in the turn. The engine only receives `iniciar(ir)`, which has no Jev and no model. |
| 12 | Initial step marked by `is_entry` → **`inicio = "id"`** in `fluxo(...)` | `paridade::inicio_e_declarado_no_fluxo_e_nao_marcado_na_etapa` (the entry is the declared `inicio`, not the first step in the list) |
| 13 | Executor/assignment, calendar, PDF, providers → **out** | **Out of scope** (PRD §4). The list of Python cases that were left without an equivalent is in the section "Without equivalent" below. |

## Other differences observed (outside the §8 table)

Differences that appeared while porting the cases, all intentional:

| Difference | Test |
|---|---|
| POP Atende discovered the closing step **by name** (`find_completion_step_key`: "Encerrado", "Fechamento", "FIM"); here the closing is declared in `fim(encerra_atendimento = True)` | `paridade::o_encerramento_e_declarado_e_nao_deduzido_pelo_nome_da_etapa` |
| Conditional that points to a step that does not exist: Python stood still at the node; here the engine **fails closed** (`ir_divergente`) | `parity::conditional_to_missing_step_fails_closed` |
| `max_length` of text and `min`/`max` of number do not exist in the language: the type is checked, the limits are not | `paridade::campo_de_texto_recusa_numero`, `paridade::campo_de_numero_recusa_texto` |
| `data` checks the **shape and ranges** of ISO 8601, not the calendar: `2026-02-30` passes. Python's `datetime.fromisoformat` would refuse it | **No test of its own** (it is a known limit of the engine, documented in `docs/FLOWS.md` §8.8). Whoever consumes the date validates the calendar. |
| The global state of the Case (`open`, `awaiting_executor`, `closing_pending`, `closed`) became `RecordStatus` (`open`/`closed`) + `ExecutionStatus` (`ativa`, `concluida`, `abandonada`, `falha`). `awaiting_executor` does not exist: executor assignment is out | `paridade::nao_existe_estado_closing_pending` (the closed list of execution situations). `test_awaiting_executor_state`, `test_open_state_with_executor` and `test_derive_global_state` **were not ported**: they talk about executor assignment, which left the scope. |
| `pending_client_interaction` (the step that waits for the customer's answer) does not exist: the customer is not an actor | No equivalent (see below) |

## Ported behaviour: where each case is

| Behaviour that remains | Cases in `parity.rs` |
|---|---|
| `auto` advance | `auto_avanca_quando_o_unico_ator_exigido_e_quem_agiu`, `auto_fica_parcial_quando_falta_o_outro_ator_restrito`, `auto_avanca_quando_o_segundo_ator_restrito_age`, `auto_os_dois_atores_chegam_ao_mesmo_destino_em_qualquer_ordem`, `auto_ator_sem_acao_propria_nao_trava_a_etapa`, `auto_a_acao_que_leva_ao_fim_e_decisiva_com_outro_ator_pendente` |
| Action restricted by actor | `acao_restrita_ao_atendente_recusada_para_o_agente`, `ator_fora_dos_atores_da_etapa_e_recusado`, `acao_inexistente_devolve_as_validas_e_nao_muda_nada`, `execucao_encerrada_nao_aceita_acao` |
| Chain of conditionals | `condicional_com_os_operadores_do_pop_atende_escolhe_o_ramo`, `duas_condicionais_encadeadas_escolhem_a_etapa_final`, `condicional_com_def_escolhe_o_ramo`, `condicional_que_vai_para_etapa_inexistente_falha_fechado` |
| Required fields | `campo_obrigatorio_faltando_devolve_a_lista` |
| Field types | `campo_de_texto_recusa_numero`, `campo_de_numero_recusa_texto`, `campo_de_opcao_recusa_valor_fora_da_lista`, `campo_de_data_aceita_iso_e_recusa_texto_livre` |
| `closed` → `fim` | `closed_do_pop_atende_virou_fim_que_conclui_a_execucao`, `fim_so_pede_o_fechamento_do_atendimento_quando_declara_isso`, `o_encerramento_e_declarado_e_nao_deduzido_pelo_nome_da_etapa` |
| Actors | `so_existem_dois_atores_de_acao` |
| Effects | `notificacao_e_encaminhamento_saem_como_efeito_da_acao`, `mensagem_de_entrada_da_etapa_sai_ao_iniciar_a_execucao` |
| Variable that does not exist | `variavel_inexistente_no_texto_sai_vazia` |
| Start of the flow | `inicio_e_declarado_no_fluxo_e_nao_marcado_na_etapa` |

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
| Template CRUD and API | `test_api.py`, `test_template_crud.py`, `test_ficha_service.py`, `test_tools.py` | The Harness flow API is another one (`/admin/v1/orgs/{org}/fluxos`, FX-27/FX-32) and editing is done by script (FX-16). |
| Event recording and queue | `test_events.py`, `test_outbox.py`, `test_matrix_projection.py` | The engine returns the events; recording, queueing and delivering belong to `poph-store` (FX-20/FX-21). |
