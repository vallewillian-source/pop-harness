use poph_flows::engine::{Campos, Context, abandon, entry_effects, execute_action, start};
use poph_flows::ir::{
    Action, Decision, Destination, Effect, End, Field, Flow, Ir, Rule, Step, Trigger,
};
use poph_flows::rules::{Data, RuleEvaluator};
use poph_types::{ActionActor, DomainError, ExecutionStatus, FieldKind, RecordEventKind};
use serde_json::{Value as Json, json};

fn field(id: &str, kind: FieldKind, required: bool) -> Field {
    Field {
        id: id.to_owned(),
        label: id.to_uppercase(),
        kind,
        required,
        options: Vec::new(),
        help: None,
    }
}

fn action_for(
    id: &str,
    actor: Option<ActionActor>,
    target: Destination,
    effects: Vec<Effect>,
) -> Action {
    Action {
        id: id.to_owned(),
        label: id.to_uppercase(),
        requires: Vec::new(),
        actor,
        goes_to: target,
        effects,
    }
}

fn step(id: &str, fields: Vec<Field>, actions: Vec<Action>, enter: Vec<Effect>) -> Step {
    Step {
        id: id.to_owned(),
        name: id.to_uppercase(),
        instruction: None,
        action_actors: vec![ActionActor::Agent],
        fields,
        actions,
        on_enter: enter,
    }
}

fn decision(id: &str, condition: Rule, then: Destination, r#else: Destination) -> Decision {
    Decision {
        id: id.to_owned(),
        condition,
        then,
        otherwise: r#else,
    }
}

fn decision_always(id: &str, then: Destination, r#else: Destination) -> Decision {
    decision(
        id,
        Rule::Empty {
            field: "coleta.nada".to_owned(),
        },
        then,
        r#else,
    )
}

fn goes_for(id: &str) -> Destination {
    Destination::Step { id: id.to_owned() }
}

fn goes_for_decision(id: &str) -> Destination {
    Destination::Decision { id: id.to_owned() }
}

fn end(id: &str, closes_service: bool) -> Destination {
    Destination::End {
        id: id.to_owned(),
        result: Some(format!("Resultado de {id}")),
        ends_service: closes_service,
    }
}

fn flow(steps: Vec<Step>, decisions: Vec<Decision>) -> Ir {
    let beginning = steps
        .first()
        .map(|step| step.id.clone())
        .unwrap_or_default();
    Ir {
        schema_version: poph_flows::ir::SCHEMA_VERSION,
        flow: Flow {
            id: "teste".to_owned(),
            name: "Teste".to_owned(),
            description: None,
        },
        trigger: Trigger {
            when: "o client pede".to_owned(),
            not_when: None,
            examples: Vec::new(),
        },
        start: beginning,
        steps,
        decisions,
        ends: vec![End {
            id: "concluido".to_owned(),
            result: Some("Finished".to_owned()),
            ends_service: false,
        }],
        defs: Vec::new(),
    }
}

fn fields(value: Json) -> Campos {
    value
        .as_object()
        .expect("o teste informa um objeto de fields")
        .clone()
}

fn without_fields() -> Campos {
    Campos::new()
}

fn kinds(result: &poph_flows::engine::Resultado) -> Vec<RecordEventKind> {
    result.events.iter().map(|evento| evento.kind).collect()
}

fn motivo(error: &DomainError) -> String {
    error.to_string()
}

fn flow_with_decision(then: Destination, r#else: Destination) -> Ir {
    flow(
        vec![
            step(
                "coleta",
                vec![field("marca", FieldKind::Text, false)],
                vec![action_for(
                    "ir",
                    None,
                    goes_for_decision("escolher"),
                    Vec::new(),
                )],
                Vec::new(),
            ),
            step("urgente", Vec::new(), Vec::new(), Vec::new()),
            step("normal", Vec::new(), Vec::new(), Vec::new()),
        ],
        vec![decision(
            "escolher",
            Rule::Equal {
                field: "coleta.marca".to_owned(),
                value: "urgente".to_owned(),
            },
            then,
            r#else,
        )],
    )
}

#[test]
fn decision_goes_to_true_branch() {
    let ir = flow_with_decision(goes_for("urgente"), goes_for("normal"));
    let estado = start(&ir).expect("beginning");
    let evaluator = RuleEvaluator::without_functions();

    let result = execute_action(
        &ir,
        &estado,
        "ir",
        &fields(json!({ "marca": "urgente" })),
        ActionActor::Agent,
        Some("chave-1"),
        &Context::new(&evaluator),
    )
    .expect("the action is valid");

    assert_eq!(result.new_state.no_atual, goes_for("urgente"));
    assert_eq!(
        kinds(&result),
        vec![
            RecordEventKind::FieldsFilled,
            RecordEventKind::ActionExecuted,
            RecordEventKind::StepCompleted,
            RecordEventKind::DecisionResolved,
            RecordEventKind::StepEntered,
        ],
        "the decision is resolved in the same passage and the target step is the one that enters"
    );
    assert_eq!(
        result.events[3].payload,
        json!({
            "decisao": "escolher",
            "resultado": true,
            "destino": goes_for("urgente"),
        }),
        "the event says the decision, the result and the branch"
    );
}

#[test]
fn decision_goes_to_false_branch() {
    let ir = flow_with_decision(goes_for("urgente"), goes_for("normal"));
    let estado = start(&ir).expect("beginning");
    let evaluator = RuleEvaluator::without_functions();

    let result = execute_action(
        &ir,
        &estado,
        "ir",
        &fields(json!({ "marca": "calmo" })),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("the action is valid");

    assert_eq!(result.new_state.no_atual, goes_for("normal"));
    assert_eq!(
        result.events[3].payload,
        json!({ "decisao": "escolher", "resultado": false, "destino": goes_for("normal") })
    );
}

#[test]
fn two_chained_decisions_arrive_at_step_in_one_pass() {
    let ir = flow(
        vec![
            step(
                "coleta",
                Vec::new(),
                vec![action_for(
                    "ir",
                    None,
                    goes_for_decision("primeira"),
                    Vec::new(),
                )],
                Vec::new(),
            ),
            step("chegada", Vec::new(), Vec::new(), Vec::new()),
        ],
        vec![
            decision_always(
                "primeira",
                goes_for_decision("segunda"),
                goes_for("chegada"),
            ),
            decision_always("segunda", goes_for("chegada"), goes_for("chegada")),
        ],
    );
    let estado = start(&ir).expect("beginning");
    let evaluator = RuleEvaluator::without_functions();

    let result = execute_action(
        &ir,
        &estado,
        "ir",
        &without_fields(),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("the action is valid");

    assert_eq!(result.new_state.no_atual, goes_for("chegada"));
    let resolvidas: Vec<&Json> = result
        .events
        .iter()
        .filter(|evento| evento.kind == RecordEventKind::DecisionResolved)
        .map(|evento| &evento.payload)
        .collect();
    assert_eq!(
        resolvidas.len(),
        2,
        "both decisions become events, in order: {resolvidas:?}"
    );
    assert_eq!(resolvidas[0]["decisao"], json!("primeira"));
    assert_eq!(resolvidas[1]["decisao"], json!("segunda"));
}

#[test]
fn decision_cycle_puts_execution_in_failure() {
    let ir = flow(
        vec![step(
            "coleta",
            Vec::new(),
            vec![action_for("ir", None, goes_for_decision("a"), Vec::new())],
            Vec::new(),
        )],
        vec![
            decision_always("a", goes_for_decision("b"), goes_for_decision("b")),
            decision_always("b", goes_for_decision("a"), goes_for_decision("a")),
        ],
    );
    let estado = start(&ir).expect("beginning");
    let evaluator = RuleEvaluator::without_functions();

    let result = execute_action(
        &ir,
        &estado,
        "ir",
        &without_fields(),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("the passage returns with the outcome, not as a call error");

    assert_eq!(
        result.new_state.status,
        ExecutionStatus::Failed,
        "a cycle of decisions puts the execution in failure"
    );
    let stored = result
        .new_state
        .motivo
        .clone()
        .expect("o motivo fica no estado");
    assert!(stored.contains("decision cycle"), "{stored}");
    assert!(
        stored.contains("a → b → a"),
        "o motivo mostra o caminho: {stored}"
    );
    assert_eq!(
        kinds(&result).last(),
        Some(&RecordEventKind::ExecutionFailed),
        "the last event is the failure"
    );
    assert_eq!(
        result.events.last().expect("evento").payload["motivo"],
        json!(stored),
        "the event carries the same reason"
    );
    assert!(result.effects.is_empty());
}

#[test]
fn ten_jumps_pass_and_eleven_crash_execution() {
    fn cadeia(total: usize) -> Ir {
        let mut decisions = Vec::new();
        for index in 0..total {
            let seguinte = if index + 1 == total {
                goes_for("chegada")
            } else {
                goes_for_decision(&format!("d{}", index + 1))
            };
            decisions.push(decision_always(
                &format!("d{index}"),
                seguinte.clone(),
                seguinte,
            ));
        }
        flow(
            vec![
                step(
                    "coleta",
                    Vec::new(),
                    vec![action_for("ir", None, goes_for_decision("d0"), Vec::new())],
                    Vec::new(),
                ),
                step("chegada", Vec::new(), Vec::new(), Vec::new()),
            ],
            decisions,
        )
    }

    let evaluator = RuleEvaluator::without_functions();

    let ir = cadeia(10);
    let estado = start(&ir).expect("beginning");
    let dez = execute_action(
        &ir,
        &estado,
        "ir",
        &without_fields(),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("dez saltos cabem no teto");
    assert_eq!(dez.new_state.status, ExecutionStatus::Active);
    assert_eq!(dez.new_state.no_atual, goes_for("chegada"));
    assert_eq!(
        dez.events
            .iter()
            .filter(|evento| evento.kind == RecordEventKind::DecisionResolved)
            .count(),
        10
    );

    let ir = cadeia(11);
    let estado = start(&ir).expect("beginning");
    let onze = execute_action(
        &ir,
        &estado,
        "ir",
        &without_fields(),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("the passage returns with the outcome");
    assert_eq!(onze.new_state.status, ExecutionStatus::Failed);
    let stored = onze.new_state.motivo.clone().expect("motivo");
    assert!(stored.contains("10 chained decisions"), "{stored}");
    assert!(onze.effects.is_empty(), "the failure enqueues no effect");
}

#[test]
fn jump_cap_comes_from_context() {
    let ir = flow(
        vec![
            step(
                "coleta",
                Vec::new(),
                vec![action_for("ir", None, goes_for_decision("d0"), Vec::new())],
                Vec::new(),
            ),
            step("chegada", Vec::new(), Vec::new(), Vec::new()),
        ],
        vec![
            decision_always("d0", goes_for_decision("d1"), goes_for_decision("d1")),
            decision_always("d1", goes_for_decision("d2"), goes_for_decision("d2")),
            decision_always("d2", goes_for_decision("d3"), goes_for_decision("d3")),
            decision_always("d3", goes_for("chegada"), goes_for("chegada")),
        ],
    );
    let estado = start(&ir).expect("beginning");
    let evaluator = RuleEvaluator::without_functions();

    let with_cap_three = execute_action(
        &ir,
        &estado,
        "ir",
        &without_fields(),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator).with_jump_limit(3),
    )
    .expect("the passage returns with the outcome");
    assert_eq!(with_cap_three.new_state.status, ExecutionStatus::Failed);

    let with_cap_four = execute_action(
        &ir,
        &estado,
        "ir",
        &without_fields(),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator).with_jump_limit(4),
    )
    .expect("the passage returns with the outcome");
    assert_eq!(with_cap_four.new_state.status, ExecutionStatus::Active);
    assert_eq!(with_cap_four.new_state.no_atual, goes_for("chegada"));
}

#[test]
fn decision_that_points_for_step_missing_and_ir_divergent() {
    let ir = flow_with_decision(goes_for("fantasma"), goes_for("normal"));
    let estado = start(&ir).expect("beginning");
    let evaluator = RuleEvaluator::without_functions();

    let error = execute_action(
        &ir,
        &estado,
        "ir",
        &fields(json!({ "marca": "urgente" })),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect_err("the branch destination does not exist in the structure");
    assert!(
        matches!(error, DomainError::IrDivergent { .. }),
        "{error:?}"
    );
    assert!(motivo(&error).contains("fantasma"), "{}", motivo(&error));
}

#[test]
fn rule_that_does_not_evaluate_puts_execution_in_failure() {
    let ir = flow(
        vec![
            step(
                "coleta",
                Vec::new(),
                vec![action_for(
                    "ir",
                    None,
                    goes_for_decision("escolher"),
                    Vec::new(),
                )],
                Vec::new(),
            ),
            step("normal", Vec::new(), Vec::new(), Vec::new()),
        ],
        vec![decision(
            "escolher",
            Rule::Function {
                name: "grave".to_owned(),
            },
            goes_for("normal"),
            goes_for("normal"),
        )],
    );
    let estado = start(&ir).expect("beginning");
    let evaluator = RuleEvaluator::without_functions();

    let result = execute_action(
        &ir,
        &estado,
        "ir",
        &without_fields(),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("the passage returns with the outcome");

    assert_eq!(result.new_state.status, ExecutionStatus::Failed);
    let stored = result.new_state.motivo.clone().expect("motivo");
    assert!(stored.contains("invalid rule"), "{stored}");
    assert_eq!(
        result.new_state.no_atual,
        goes_for_decision("escolher"),
        "the execution to the decision that could not be evaluated"
    );
    assert_eq!(
        kinds(&result).last(),
        Some(&RecordEventKind::ExecutionFailed)
    );
}

#[test]
fn end_without_closing_service_concludes_execution() {
    let ir = flow(
        vec![step(
            "coleta",
            Vec::new(),
            vec![action_for(
                "concluir",
                None,
                end("concluido", false),
                Vec::new(),
            )],
            Vec::new(),
        )],
        Vec::new(),
    );
    let estado = start(&ir).expect("beginning");
    let evaluator = RuleEvaluator::without_functions();

    let result = execute_action(
        &ir,
        &estado,
        "concluir",
        &without_fields(),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("the action is valid");

    assert_eq!(result.new_state.status, ExecutionStatus::Completed);
    assert_eq!(
        result.new_state.result,
        Some("Resultado de concluido".to_owned())
    );
    assert!(
        !result.ends_service,
        "without `ends_service`, the conversation continues with the agent"
    );
    assert_eq!(
        kinds(&result),
        vec![
            RecordEventKind::ActionExecuted,
            RecordEventKind::StepCompleted,
            RecordEventKind::ExecutionCompleted,
        ]
    );
    assert_eq!(
        result.events[2].payload,
        json!({
            "fim": "concluido",
            "resultado": "Resultado de concluido",
            "encerra_atendimento": false,
        })
    );
}

#[test]
fn end_with_ends_service_asks_for_closure() {
    let ir = flow(
        vec![step(
            "coleta",
            Vec::new(),
            vec![action_for(
                "concluir",
                None,
                end("concluido", true),
                Vec::new(),
            )],
            Vec::new(),
        )],
        Vec::new(),
    );
    let estado = start(&ir).expect("beginning");
    let evaluator = RuleEvaluator::without_functions();

    let result = execute_action(
        &ir,
        &estado,
        "concluir",
        &without_fields(),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("the action is valid");

    assert_eq!(result.new_state.status, ExecutionStatus::Completed);
    assert!(
        result.ends_service,
        "the end asks for closure; the caller is what closes it"
    );
    assert_eq!(
        result.events.last().expect("evento").payload["encerra_atendimento"],
        json!(true)
    );
}

#[test]
fn decision_leading_to_end_also_concludes() {
    let ir = flow_with_decision(end("concluido", true), goes_for("normal"));
    let estado = start(&ir).expect("beginning");
    let evaluator = RuleEvaluator::without_functions();

    let result = execute_action(
        &ir,
        &estado,
        "ir",
        &fields(json!({ "marca": "urgente" })),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("the action is valid");

    assert_eq!(result.new_state.status, ExecutionStatus::Completed);
    assert!(result.ends_service);
    assert_eq!(
        kinds(&result),
        vec![
            RecordEventKind::FieldsFilled,
            RecordEventKind::ActionExecuted,
            RecordEventKind::StepCompleted,
            RecordEventKind::DecisionResolved,
            RecordEventKind::ExecutionCompleted,
        ]
    );
}

fn flow_with_effects() -> Ir {
    flow(
        vec![
            step(
                "coleta",
                vec![field("endereco", FieldKind::Text, true)],
                vec![action_for(
                    "confirmar",
                    None,
                    goes_for("confirmacao"),
                    vec![
                        Effect::MessageToCustomer {
                            text: "Request to {coleta.endereco}, from contact {client.peer}"
                                .to_owned(),
                        },
                        Effect::NotifyWhatsApp {
                            to: "5521999990000".to_owned(),
                            message: "Case {case.id}: {coleta.endereco}".to_owned(),
                        },
                        Effect::Forward {
                            department: "Logistics".to_owned(),
                        },
                    ],
                )],
                Vec::new(),
            ),
            step(
                "confirmacao",
                Vec::new(),
                Vec::new(),
                vec![Effect::MessageToCustomer {
                    text: "Confirmando o pedido.".to_owned(),
                }],
            ),
        ],
        Vec::new(),
    )
}

#[test]
fn effects_come_in_ir_order_with_resolved_text() {
    let ir = flow_with_effects();
    let estado = start(&ir).expect("beginning");
    let evaluator = RuleEvaluator::without_functions();
    let context = Context::new(&evaluator)
        .with_case("case-1")
        .with_client("5521900000000");

    let result = execute_action(
        &ir,
        &estado,
        "confirmar",
        &fields(json!({ "endereco": "10 Flower Street" })),
        ActionActor::Agent,
        None,
        &context,
    )
    .expect("the action is valid");

    assert_eq!(
        result.effects.len(),
        4,
        "three from the action and one from the entry"
    );
    assert_eq!(
        result
            .effects
            .iter()
            .map(|effect| effect.key.as_str())
            .collect::<Vec<_>>(),
        vec![
            "acao:coleta.confirmar/0",
            "acao:coleta.confirmar/1",
            "acao:coleta.confirmar/2",
            "step:confirmacao/0",
        ],
        "the order is the declared one, and the key says the node and the position"
    );
    assert_eq!(
        result.effects[0].effect,
        Effect::MessageToCustomer {
            text: "Request to 10 Flower Street, from contact 5521900000000".to_owned()
        }
    );
    assert_eq!(
        result.effects[1].effect,
        Effect::NotifyWhatsApp {
            to: "5521999990000".to_owned(),
            message: "Case case-1: 10 Flower Street".to_owned()
        }
    );
    assert_eq!(
        result.effects[2].effect,
        Effect::Forward {
            department: "Logistics".to_owned()
        }
    );
    assert_eq!(result.effects[3].kind(), "message_to_customer");
    assert_eq!(
        result
            .events
            .iter()
            .filter(|evento| evento.kind == RecordEventKind::EffectCreated)
            .count(),
        4,
        "each effect enters the queue with its event"
    );
}

#[test]
fn effect_key_stable_for_same_input() {
    let ir = flow_with_effects();
    let estado = start(&ir).expect("beginning");
    let evaluator = RuleEvaluator::without_functions();
    let context = Context::new(&evaluator).with_case("case-1");
    let entry = fields(json!({ "endereco": "Rua A" }));

    let first_result = execute_action(
        &ir,
        &estado,
        "confirmar",
        &entry,
        ActionActor::Agent,
        None,
        &context,
    )
    .expect("primeira");
    let second_result = execute_action(
        &ir,
        &estado,
        "confirmar",
        &entry,
        ActionActor::Agent,
        None,
        &context,
    )
    .expect("segunda");

    assert_eq!(
        first_result.effects, second_result.effects,
        "mesma entrada, mesmas chaves"
    );
}

#[test]
fn effect_variable_that_does_not_exist_becomes_empty_text() {
    let ir = flow(
        vec![step(
            "coleta",
            Vec::new(),
            vec![action_for(
                "confirmar",
                None,
                end("concluido", false),
                vec![Effect::MessageToCustomer {
                    text: "Request to {coleta.endereco}.".to_owned(),
                }],
            )],
            Vec::new(),
        )],
        Vec::new(),
    );
    let estado = start(&ir).expect("beginning");
    let evaluator = RuleEvaluator::without_functions();

    let result = execute_action(
        &ir,
        &estado,
        "confirmar",
        &without_fields(),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("the action is valid");

    assert_eq!(
        result.effects[0].effect,
        Effect::MessageToCustomer {
            text: "Request to .".to_owned()
        },
        "a missing variable comes out empty (FLX59 warns on publication)"
    );
}

#[test]
fn customer_data_enters_as_value_in_effect_text() {
    let ir = flow(
        vec![step(
            "coleta",
            vec![field("endereco", FieldKind::Text, true)],
            vec![action_for(
                "confirmar",
                None,
                end("concluido", false),
                vec![Effect::MessageToCustomer {
                    text: "Request: {coleta.endereco}".to_owned(),
                }],
            )],
            Vec::new(),
        )],
        Vec::new(),
    );
    let estado = start(&ir).expect("beginning");
    let evaluator = RuleEvaluator::without_functions();

    let result = execute_action(
        &ir,
        &estado,
        "confirmar",
        &fields(json!({ "endereco": "  Street A  " })),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("the action is valid");

    assert_eq!(
        result.effects[0].effect,
        Effect::MessageToCustomer {
            text: "Request: Street A".to_owned()
        },
        "the canonical field text enters as value"
    );
}

#[test]
fn entry_effects_of_first_step_come_from_public_function() {
    let ir = flow(
        vec![step(
            "abertura",
            Vec::new(),
            Vec::new(),
            vec![Effect::NotifyWhatsApp {
                to: "5521999990000".to_owned(),
                message: "Service {case.id} started".to_owned(),
            }],
        )],
        Vec::new(),
    );
    let estado = start(&ir).expect("beginning");
    let evaluator = RuleEvaluator::without_functions();
    let context = Context::new(&evaluator).with_case("case-9");
    let data: Data = estado.data.clone();

    let effects = entry_effects(&ir, "abertura", &data, &context).expect("step existe");
    assert_eq!(effects.len(), 1);
    assert_eq!(effects[0].key, "step:abertura/0");
    assert_eq!(
        effects[0].effect,
        Effect::NotifyWhatsApp {
            to: "5521999990000".to_owned(),
            message: "Service case-9 started".to_owned()
        }
    );

    let error = entry_effects(&ir, "fantasma", &data, &context).expect_err("step does not exist");
    assert!(
        matches!(error, DomainError::IrDivergent { .. }),
        "{error:?}"
    );
}

#[test]
fn step_with_entry_effect_becomes_effect_on_advance() {
    let ir = flow_with_effects();
    let estado = start(&ir).expect("beginning");
    let evaluator = RuleEvaluator::without_functions();

    let result = execute_action(
        &ir,
        &estado,
        "confirmar",
        &fields(json!({ "endereco": "Rua B" })),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("the action is valid");

    assert_eq!(result.new_state.no_atual, goes_for("confirmacao"));
    assert_eq!(
        result.effects.last().expect("efeito").key,
        "step:confirmacao/0"
    );
    assert_eq!(
        result.events.last().expect("evento").kind,
        RecordEventKind::EffectCreated,
        "the new step effect is the last event of the passage"
    );
}

#[test]
fn abandonment_marks_execution_and_produces_no_effect() {
    let ir = flow_with_effects();
    let estado = start(&ir).expect("beginning");

    let result = abandon(
        &estado,
        "  o client pediu to parar  ",
        ActionActor::Agent,
        None,
    )
    .expect("the execution is active");

    assert_eq!(result.new_state.status, ExecutionStatus::Abandoned);
    assert_eq!(
        result.new_state.motivo,
        Some("o client pediu to parar".to_owned()),
        "the reason is recorded without the leading and trailing spaces"
    );
    assert!(result.effects.is_empty(), "abandonment triggers no effect");
    assert!(result.waiting.is_empty());
    assert!(!result.ends_service);
    assert_eq!(kinds(&result), vec![RecordEventKind::ExecutionAbandoned]);
    assert_eq!(
        result.events[0].payload,
        json!({ "motivo": "o client pediu to parar", "no": "coleta" })
    );
}

#[test]
fn abandonment_without_reason_refused_and_closed_execution_is_not_abandoned_again() {
    let ir = flow_with_effects();
    let estado = start(&ir).expect("beginning");

    let error = abandon(&estado, "   ", ActionActor::Agent, None).expect_err("motivo empty");
    assert!(matches!(error, DomainError::Validation { .. }), "{error:?}");

    let abandoned = abandon(&estado, "desistiu", ActionActor::Attendant, None)
        .expect("abandona")
        .new_state;
    let error = abandon(&abandoned, "de novo", ActionActor::Agent, None)
        .expect_err("it is already abandoned");
    assert!(matches!(error, DomainError::Conflict { .. }), "{error:?}");
}

#[test]
fn repeating_key_duplicates_neither_event_nor_effect() {
    let ir = flow_with_effects();
    let estado = start(&ir).expect("beginning");
    let evaluator = RuleEvaluator::without_functions();
    let context = Context::new(&evaluator).with_case("case-1");
    let entry = fields(json!({ "endereco": "Rua C" }));

    let first_result = execute_action(
        &ir,
        &estado,
        "confirmar",
        &entry,
        ActionActor::Agent,
        Some("chave-1"),
        &context,
    )
    .expect("primeira");

    let second_result = execute_action(
        &ir,
        &first_result.new_state,
        "confirmar",
        &entry,
        ActionActor::Agent,
        Some("chave-1"),
        &context,
    )
    .expect("repetida");

    assert!(second_result.repeated);
    assert!(
        second_result.events.is_empty(),
        "repeating does not record an event"
    );
    assert!(
        second_result.effects.is_empty(),
        "repeating enqueues no effect"
    );
    assert!(
        !second_result.ends_service,
        "repeating does not ask for closure"
    );
    assert_eq!(
        second_result.new_state, first_result.new_state,
        "the state does not change on repetition"
    );
    assert_eq!(first_result.new_state.keys.len(), 1);
}

#[test]
fn same_input_with_decision_and_effect_gives_same_result() {
    let ir = flow_with_effects();
    let estado = start(&ir).expect("beginning");
    let evaluator = RuleEvaluator::without_functions();
    let context = Context::new(&evaluator)
        .with_case("case-1")
        .with_client("5521900000000");
    let entry = fields(json!({ "endereco": "Rua D" }));

    let first_result = execute_action(
        &ir,
        &estado,
        "confirmar",
        &entry,
        ActionActor::Agent,
        Some("chave"),
        &context,
    )
    .expect("primeira");
    let second_result = execute_action(
        &ir,
        &estado,
        "confirmar",
        &entry,
        ActionActor::Agent,
        Some("chave"),
        &context,
    )
    .expect("segunda");

    assert_eq!(first_result, second_result);
    assert!(first_result.ends_service == second_result.ends_service);
}

fn flow_with_calendar_effects() -> Ir {
    flow(
        vec![
            step(
                "coleta",
                vec![
                    field("data", FieldKind::Text, true),
                    field("end", FieldKind::Text, false),
                    field("endereco", FieldKind::Text, false),
                    field("executor", FieldKind::Text, false),
                ],
                vec![action_for(
                    "confirmar",
                    None,
                    goes_for("end_visita"),
                    vec![Effect::SyncCalendar {
                        operation: "create".to_owned(),
                        start: Some("{coleta.data}".to_owned()),
                        end: Some("{coleta.end}".to_owned()),
                        title: Some("Visita {case.id}".to_owned()),
                        location: Some("{coleta.endereco}".to_owned()),
                        executor: Some("{coleta.executor}".to_owned()),
                    }],
                )],
                Vec::new(),
            ),
            step(
                "end_visita",
                Vec::new(),
                Vec::new(),
                vec![Effect::SyncCalendar {
                    operation: "update".to_owned(),
                    start: Some("{coleta.data}".to_owned()),
                    end: None,
                    title: None,
                    location: None,
                    executor: None,
                }],
            ),
        ],
        Vec::new(),
    )
}

#[test]
fn calendar_effect_is_interpolated_and_keyed_on_action_and_entry() {
    let ir = flow_with_calendar_effects();
    let estado = start(&ir).expect("beginning");
    let evaluator = RuleEvaluator::without_functions();
    let context = Context::new(&evaluator)
        .with_case("case-42")
        .with_client("5521900000000");

    let result = execute_action(
        &ir,
        &estado,
        "confirmar",
        &fields(json!({
            "data": "2027-01-10T18:00:00-03:00",
            "end": "2027-01-10T19:00:00-03:00",
            "endereco": "10 Flower Street",
            "executor": "0199a11d-2000-7000-8000-000000000001",
        })),
        ActionActor::Agent,
        None,
        &context,
    )
    .expect("the action is valid");

    assert_eq!(
        result
            .effects
            .iter()
            .map(|effect| (effect.key.as_str(), effect.kind()))
            .collect::<Vec<_>>(),
        vec![
            ("acao:coleta.confirmar/0", "sync_calendar"),
            ("step:end_visita/0", "sync_calendar"),
        ]
    );
    assert_eq!(
        result.effects[0].effect,
        Effect::SyncCalendar {
            operation: "create".to_owned(),
            start: Some("2027-01-10T18:00:00-03:00".to_owned()),
            end: Some("2027-01-10T19:00:00-03:00".to_owned()),
            title: Some("Visita case-42".to_owned()),
            location: Some("10 Flower Street".to_owned()),
            executor: Some("0199a11d-2000-7000-8000-000000000001".to_owned()),
        }
    );
    assert_eq!(
        result.effects[1].effect,
        Effect::SyncCalendar {
            operation: "update".to_owned(),
            start: Some("2027-01-10T18:00:00-03:00".to_owned()),
            end: None,
            title: None,
            location: None,
            executor: None,
        }
    );
    let json = serde_json::to_value(&result.effects[1].effect).expect("JSON do efeito");
    assert_eq!(json["kind"], json!("sync_calendar"));
    assert_eq!(
        json["end"],
        Json::Null,
        "a missing optional comes out as null"
    );
    assert_eq!(
        result
            .events
            .iter()
            .filter(|evento| evento.kind == RecordEventKind::EffectCreated)
            .count(),
        2,
        "each effect enters the queue with its event"
    );
}
