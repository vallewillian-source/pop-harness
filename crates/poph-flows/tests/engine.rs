use poph_flows::engine::{
    Fields, Context, State, execute_action, missing_fields, required_actors, start,
};
use poph_flows::ir::{Action, Destination, End, Field, Flow, Ir, Step, Trigger};
use poph_flows::rules::RuleEvaluator;
use poph_types::{ActionActor, DomainError, ExecutionStatus, FieldKind, RecordEventKind};
use serde_json::{Value as Json, json};
use std::sync::OnceLock;

fn context() -> Context<'static> {
    static EVALUATOR: OnceLock<RuleEvaluator> = OnceLock::new();
    Context::new(EVALUATOR.get_or_init(RuleEvaluator::without_functions))
}

fn field(id: &str, kind: FieldKind, required: bool, options: &[&str]) -> Field {
    Field {
        id: id.to_owned(),
        label: id.to_uppercase(),
        kind,
        required,
        options: options.iter().map(|option| (*option).to_owned()).collect(),
        help: None,
    }
}

fn action(id: &str, actor: Option<ActionActor>, requires: &[&str], goes_for: &str) -> Action {
    Action {
        id: id.to_owned(),
        label: id.to_uppercase(),
        requires: requires.iter().map(|name| (*name).to_owned()).collect(),
        actor,
        goes_to: Destination::Step {
            id: goes_for.to_owned(),
        },
        effects: Vec::new(),
    }
}

fn action_for_end(id: &str, actor: Option<ActionActor>) -> Action {
    Action {
        id: id.to_owned(),
        label: id.to_uppercase(),
        requires: Vec::new(),
        actor,
        goes_to: Destination::End {
            id: "concluido".to_owned(),
            result: Some("Concluído".to_owned()),
            ends_service: false,
        },
        effects: Vec::new(),
    }
}

fn step(id: &str, actors: &[ActionActor], fields: Vec<Field>, actions: Vec<Action>) -> Step {
    Step {
        id: id.to_owned(),
        name: id.to_uppercase(),
        instruction: None,
        action_actors: actors.to_vec(),
        fields,
        actions,
        on_enter: Vec::new(),
    }
}

fn flow(steps: Vec<Step>) -> Ir {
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
        decisions: Vec::new(),
        ends: vec![End {
            id: "concluido".to_owned(),
            result: Some("Concluído".to_owned()),
            ends_service: false,
        }],
        defs: Vec::new(),
    }
}

fn fields(value: Json) -> Fields {
    value
        .as_object()
        .expect("o teste informa um objeto de fields")
        .clone()
}

fn without_fields() -> Fields {
    Fields::new()
}

fn flow_simple() -> Ir {
    flow(vec![
        step(
            "collect",
            &[ActionActor::Agent],
            vec![field("address", FieldKind::Text, true, &[])],
            vec![
                action("confirm", None, &["address"], "confirmation"),
                action("withdraw", None, &[], "confirmation"),
            ],
        ),
        step(
            "confirmation",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("ok", None)],
        ),
    ])
}

fn flow_with_two_actors() -> Ir {
    flow(vec![
        step(
            "triagem",
            &[ActionActor::Agent, ActionActor::Attendant],
            vec![field("summary", FieldKind::Text, false, &[])],
            vec![
                action("registrar", Some(ActionActor::Agent), &[], "depois"),
                action("assumir", Some(ActionActor::Attendant), &[], "depois"),
            ],
        ),
        step(
            "depois",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("ok", None)],
        ),
    ])
}

fn reason(error: &DomainError) -> String {
    match error {
        DomainError::InvalidAction { reason: reason, .. } => reason.clone(),
        other => panic!("esperava action_invalida e veio {other:?}"),
    }
}

fn errors_fields(error: &DomainError) -> Vec<String> {
    match error {
        DomainError::InvalidStepFields { errors, .. } => errors.clone(),
        other => panic!("esperava invalid_fields e veio {other:?}"),
    }
}

fn kinds(result: &poph_flows::engine::TransitionOutcome) -> Vec<RecordEventKind> {
    result.events.iter().map(|event| event.kind).collect()
}

#[test]
fn start_begins_at_start_step_with_empty_state() {
    let ir = flow_simple();
    let state = start(&ir).expect("a step de início existe");

    assert_eq!(state.flow_id, "teste");
    assert_eq!(state.status, ExecutionStatus::Active);
    assert_eq!(
        state.current_node,
        Destination::Step {
            id: "collect".to_owned()
        }
    );
    assert!(state.data.is_empty(), "a execução nova não tem dado");
    assert!(state.actors_who_acted.is_empty());
    assert!(state.keys.is_empty());
    assert_eq!(state.result, None);
}

#[test]
fn start_refuses_ir_pointing_to_missing_step() {
    let mut ir = flow_simple();
    ir.start = "nao_existe".to_owned();

    let error = start(&ir).expect_err("a step de início não existe");
    assert!(
        matches!(error, DomainError::IrDivergent { .. }),
        "esperava ir_divergent e veio {error:?}"
    );
    assert_eq!(error.api_code(), "ir_divergent");
}

#[test]
fn action_validates_records_fields_and_advances_for_step_target() {
    let ir = flow_simple();
    let state = start(&ir).expect("início");

    let result = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "address": "10 Flowers Street" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("a ação é válida");

    assert_eq!(
        result.new_state.current_node,
        Destination::Step {
            id: "confirmation".to_owned()
        }
    );
    assert_eq!(
        result.new_state.data.get("collect"),
        Some(&json!({ "address": "10 Flowers Street" })),
        "os fields ficam em data[step][field]"
    );
    assert!(
        result.new_state.actors_who_acted.is_empty(),
        "a step nova começa sem actor que agiu"
    );
    assert!(result.waiting.is_empty());
    assert!(!result.repeated);
    assert!(result.effects.is_empty(), "effects são da FX-14");
    assert_eq!(
        kinds(&result),
        vec![
            RecordEventKind::FieldsFilled,
            RecordEventKind::ActionExecuted,
            RecordEventKind::StepCompleted,
            RecordEventKind::StepEntered,
        ]
    );
    assert_eq!(
        result.events[3].payload,
        json!({ "etapa": "confirmation" }),
        "o evento de entrada diz a step nova"
    );
}

#[test]
fn data_from_previous_steps_remains_in_execution() {
    let ir = flow_simple();
    let mut state = start(&ir).expect("início");
    state = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "address": "A Street" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("primeira ação")
    .new_state;

    let result = execute_action(
        &ir,
        &state,
        "ok",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("segunda ação");

    assert_eq!(
        result.new_state.data.get("collect"),
        Some(&json!({ "address": "A Street" })),
        "o dado da step anterior não é perdido"
    );
    assert_eq!(
        result.new_state.current_node,
        Destination::End {
            id: "concluido".to_owned(),
            result: Some("Concluído".to_owned()),
            ends_service: false,
        },
        "ação que vai to end deixa o estado no nó do end (a FX-14 conclui)"
    );
}

#[test]
fn field_text_stored_without_edge_spaces() {
    let ir = flow_simple();
    let state = start(&ir).expect("início");

    let result = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "address": "  B Street  " })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("a ação é válida");

    assert_eq!(
        result.new_state.data.get("collect"),
        Some(&json!({ "address": "B Street" }))
    );
}

#[test]
fn required_field_missing_returns_list_of_what_is_missing() {
    let ir = flow_simple();
    let state = start(&ir).expect("início");

    let error = execute_action(
        &ir,
        &state,
        "confirm",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("`address` é exigido");

    let errors = errors_fields(&error);
    assert_eq!(error.api_code(), "invalid_fields");
    assert!(
        errors
            .iter()
            .any(|error| error.contains("`confirm`") && error.contains("`address`")),
        "a message diz a ação e o field: {errors:?}"
    );
}

#[test]
fn requires_field_step_does_not_declare_warns_that() {
    let ir = flow(vec![
        step(
            "collect",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action("confirm", None, &["cep"], "depois")],
        ),
        step(
            "depois",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("ok", None)],
        ),
    ]);
    let state = start(&ir).expect("início");

    let error = execute_action(
        &ir,
        &state,
        "confirm",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("`cep` não existe na step");

    let errors = errors_fields(&error);
    assert!(
        errors[0].contains("`cep`") && errors[0].contains("does not have"),
        "a message diz que a step não declara o field: {errors:?}"
    );
}

#[test]
fn field_informed_before_counts_for_requires_of_next_action() {
    let ir = flow(vec![
        step(
            "collect",
            &[ActionActor::Agent],
            vec![field("address", FieldKind::Text, true, &[])],
            vec![
                action("anotar", None, &[], "collect"),
                action("confirm", None, &["address"], "confirmation"),
            ],
        ),
        step(
            "confirmation",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("ok", None)],
        ),
    ]);
    let mut state = start(&ir).expect("início");

    state = execute_action(
        &ir,
        &state,
        "anotar",
        &fields(json!({ "address": "C Street" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("anotar o field")
    .new_state;

    let result = execute_action(
        &ir,
        &state,
        "confirm",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("o field já estava gravado");
    assert_eq!(
        result.new_state.current_node,
        Destination::Step {
            id: "confirmation".to_owned()
        }
    );
}

#[test]
fn field_with_wrong_kind_refused_with_what_came() {
    let ir = flow(vec![
        step(
            "collect",
            &[ActionActor::Agent],
            vec![field("idade", FieldKind::Number, false, &[])],
            vec![action("ok", None, &[], "depois")],
        ),
        step(
            "depois",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("end", None)],
        ),
    ]);
    let state = start(&ir).expect("início");

    let error = execute_action(
        &ir,
        &state,
        "ok",
        &fields(json!({ "idade": "quarenta" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("número recebeu text");

    let errors = errors_fields(&error);
    assert_eq!(errors.len(), 1);
    assert!(
        errors[0].contains("idade") && errors[0].contains("number") && errors[0].contains("text"),
        "the message names the field, what was expected and what came: {errors:?}"
    );
}

#[test]
fn each_field_kind_refuses_value_not_its_own() {
    let ir = flow(vec![
        step(
            "cadastro",
            &[ActionActor::Agent],
            vec![
                field("text", FieldKind::Text, false, &[]),
                field("data", FieldKind::Data, false, &[]),
                field("boolean", FieldKind::Boolean, false, &[]),
                field("attachment", FieldKind::Attachment, false, &[]),
            ],
            vec![action("ok", None, &[], "depois")],
        ),
        step(
            "depois",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("end", None)],
        ),
    ]);
    let state = start(&ir).expect("início");

    let error = execute_action(
        &ir,
        &state,
        "ok",
        &fields(json!({
            "text": 10,
            "data": "22/11/2026",
            "boolean": "sim",
            "attachment": { "kind": "application/pdf" },
        })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("todos os valores estão no kind errado");

    let errors = errors_fields(&error);
    assert_eq!(errors.len(), 4, "{errors:?}");
    assert!(errors[0].starts_with("attachment:"), "{errors:?}");
    assert!(errors[1].starts_with("boolean:"), "{errors:?}");
    assert!(errors[2].starts_with("data:"), "{errors:?}");
    assert!(errors[3].starts_with("text:"), "{errors:?}");
}

#[test]
fn valid_values_of_each_kind_are_stored() {
    let ir = flow(vec![
        step(
            "cadastro",
            &[ActionActor::Agent],
            vec![
                field("text", FieldKind::Text, false, &[]),
                field("number", FieldKind::Number, false, &[]),
                field("data", FieldKind::Data, false, &[]),
                field("boolean", FieldKind::Boolean, false, &[]),
                field("attachment", FieldKind::Attachment, false, &[]),
            ],
            vec![action("ok", None, &[], "depois")],
        ),
        step(
            "depois",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("end", None)],
        ),
    ]);
    let state = start(&ir).expect("início");
    let attachment = json!({ "name": "laudo.pdf", "kind": "application/pdf", "tamanho": 1024 });

    let result = execute_action(
        &ir,
        &state,
        "ok",
        &fields(json!({
            "text": "ok",
            "number": 42,
            "data": "2026-11-22",
            "boolean": true,
            "attachment": attachment,
        })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("todos os valores são do kind certo");

    assert_eq!(
        result.new_state.data.get("cadastro"),
        Some(&json!({
            "text": "ok",
            "number": 42,
            "data": "2026-11-22",
            "boolean": true,
            "attachment": attachment,
        }))
    );
}

#[test]
fn option_outside_list_refused_with_options() {
    let ir = flow(vec![
        step(
            "collect",
            &[ActionActor::Agent],
            vec![field(
                "period",
                FieldKind::Option,
                false,
                &["morning", "afternoon"],
            )],
            vec![action("ok", None, &[], "depois")],
        ),
        step(
            "depois",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("end", None)],
        ),
    ]);
    let state = start(&ir).expect("início");

    let error = execute_action(
        &ir,
        &state,
        "ok",
        &fields(json!({ "period": "evening" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("`noite` não está na lista");

    let errors = errors_fields(&error);
    assert!(
        errors[0].contains("`morning`") && errors[0].contains("`afternoon`"),
        "a message lista as opções: {errors:?}"
    );
}

#[test]
fn field_other_step_and_refused_with_fields_step() {
    let ir = flow_simple();
    let state = start(&ir).expect("início");

    let error = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "cep": "20000-000", "address": "D Street" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("`cep` não é field de `collect`");

    let errors = errors_fields(&error);
    assert_eq!(errors.len(), 1);
    assert!(
        errors[0].contains("`cep`") && errors[0].contains("`address`"),
        "a message cita o field recusado e os válidos: {errors:?}"
    );
}

#[test]
fn field_with_prefix_step_and_refused_with_hint() {
    let ir = flow_simple();
    let state = start(&ir).expect("início");

    let error = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "collect.address": "E Street" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("o value vem por id de field, sem prefixo");

    let errors = errors_fields(&error);
    assert!(
        errors[0].contains("without the step prefix"),
        "a message ensina a forma certa: {errors:?}"
    );
}

#[test]
fn field_required_not_accepts_value_empty() {
    let ir = flow_simple();
    let state = start(&ir).expect("início");

    let error = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "address": "   " })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("field obrigatório veio empty");

    assert!(errors_fields(&error)[0].contains("required"));
}

#[test]
fn field_optional_accepts_null_and_field_counts_as_empty() {
    let ir = flow(vec![
        step(
            "collect",
            &[ActionActor::Agent],
            vec![field("bairro", FieldKind::Text, false, &[])],
            vec![
                action("limpar", None, &[], "collect"),
                action("confirm", None, &["bairro"], "depois"),
            ],
        ),
        step(
            "depois",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("end", None)],
        ),
    ]);
    let state = start(&ir).expect("início");

    let with_null = execute_action(
        &ir,
        &state,
        "limpar",
        &fields(json!({ "bairro": Json::Null })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("field opcional aceita nulo");
    assert_eq!(
        with_null.new_state.data.get("collect"),
        Some(&json!({ "bairro": Json::Null }))
    );

    let error = execute_action(
        &ir,
        &with_null.new_state,
        "confirm",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("nulo não preenche");
    assert!(errors_fields(&error)[0].contains("`bairro`"));
}

#[test]
fn actor_outside_actors_step_and_refused() {
    let ir = flow_simple();
    let state = start(&ir).expect("início");

    let error = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "address": "F Street" })),
        ActionActor::Attendant,
        None,
        &context(),
    )
    .expect_err("a step só permite o agente");

    let text = reason(&error);
    assert!(
        text.contains("`attendant`") && text.contains("`agent`"),
        "a message diz quem tentou e quem pode: {text}"
    );
}

#[test]
fn action_restricted_attendant_refused_for_agent() {
    let ir = flow_with_two_actors();
    let state = start(&ir).expect("início");

    let error = execute_action(
        &ir,
        &state,
        "assumir",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("`assumir` é do atendente");

    let text = reason(&error);
    assert!(
        text.contains("`assumir`") && text.contains("`attendant`"),
        "a message diz a ação e o dono: {text}"
    );
}

#[test]
fn step_with_two_actors_stays_partial_and_says_who_missing() {
    let ir = flow_with_two_actors();
    let state = start(&ir).expect("início");

    let result = execute_action(
        &ir,
        &state,
        "registrar",
        &fields(json!({ "summary": "client quer troca" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("a ação é válida");

    assert_eq!(
        result.new_state.current_node,
        Destination::Step {
            id: "triagem".to_owned()
        },
        "a step não avança enquanto o atendente não agir"
    );
    assert_eq!(result.waiting, vec![ActionActor::Attendant]);
    assert_eq!(result.new_state.actors_who_acted, vec![ActionActor::Agent]);
    assert_eq!(
        kinds(&result),
        vec![
            RecordEventKind::FieldsFilled,
            RecordEventKind::ActionExecuted,
        ],
        "step parcial não tem evento de conclusão nem de entrada"
    );
    assert_eq!(
        result.events[1].payload["parcial"],
        json!(true),
        "o evento da ação registra que a step ficou parcial"
    );
}

#[test]
fn step_advances_when_second_actor_acts() {
    let ir = flow_with_two_actors();
    let mut state = start(&ir).expect("início");
    state = execute_action(
        &ir,
        &state,
        "registrar",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("primeiro actor")
    .new_state;

    let result = execute_action(
        &ir,
        &state,
        "assumir",
        &without_fields(),
        ActionActor::Attendant,
        None,
        &context(),
    )
    .expect("segundo actor");

    assert_eq!(
        result.new_state.current_node,
        Destination::Step {
            id: "depois".to_owned()
        }
    );
    assert!(result.waiting.is_empty());
    assert!(
        result.new_state.actors_who_acted.is_empty(),
        "a step nova não herda quem agiu na anterior"
    );
    assert_eq!(
        kinds(&result),
        vec![
            RecordEventKind::ActionExecuted,
            RecordEventKind::StepCompleted,
            RecordEventKind::StepEntered,
        ],
        "o segundo actor conclui a step e entra na próxima"
    );
}

#[test]
fn both_actors_arrive_same_target_in_any_order() {
    let ir = flow_with_two_actors();

    let mut agent_first = start(&ir).expect("início");
    agent_first = execute_action(
        &ir,
        &agent_first,
        "registrar",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("agente primeiro")
    .new_state;
    let end_agent_first = execute_action(
        &ir,
        &agent_first,
        "assumir",
        &without_fields(),
        ActionActor::Attendant,
        None,
        &context(),
    )
    .expect("atendente depois");

    let mut attendant_first = start(&ir).expect("início");
    attendant_first = execute_action(
        &ir,
        &attendant_first,
        "assumir",
        &without_fields(),
        ActionActor::Attendant,
        None,
        &context(),
    )
    .expect("atendente primeiro")
    .new_state;
    let end_attendant_first = execute_action(
        &ir,
        &attendant_first,
        "registrar",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("agente depois");

    assert_eq!(
        end_agent_first.new_state.current_node, end_attendant_first.new_state.current_node,
        "as duas ordens terminam na mesma step"
    );
    assert_eq!(
        end_agent_first.new_state.current_node,
        Destination::Step {
            id: "depois".to_owned()
        }
    );
}

#[test]
fn unrestricted_action_advances_alone() {
    let ir = flow(vec![
        step(
            "triagem",
            &[ActionActor::Agent, ActionActor::Attendant],
            Vec::new(),
            vec![
                action("resolver", None, &[], "outro"),
                action_for_end("forward", Some(ActionActor::Attendant)),
            ],
        ),
        step(
            "outro",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("ok", None)],
        ),
    ]);
    let state = start(&ir).expect("início");

    let result = execute_action(
        &ir,
        &state,
        "resolver",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("a ação irrestrita é válida");

    assert_eq!(
        result.new_state.current_node,
        Destination::Step {
            id: "outro".to_owned()
        }
    );
    assert!(result.waiting.is_empty());
}

#[test]
fn unrestricted_action_still_waits_restricted_action_other_actor() {
    let ir = flow(vec![
        step(
            "triagem",
            &[ActionActor::Agent, ActionActor::Attendant],
            Vec::new(),
            vec![
                action("forward", Some(ActionActor::Attendant), &[], "depois"),
                action("resolver", None, &[], "outro"),
            ],
        ),
        step(
            "depois",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("ok", None)],
        ),
        step(
            "outro",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("ok", None)],
        ),
    ]);
    let mut state = start(&ir).expect("início");

    let partial = execute_action(
        &ir,
        &state,
        "resolver",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("a ação irrestrita é válida");
    assert_eq!(
        partial.new_state.current_node,
        Destination::Step {
            id: "triagem".to_owned()
        },
        "o atendente ainda não agiu"
    );
    assert_eq!(partial.waiting, vec![ActionActor::Attendant]);

    state = partial.new_state;
    let advanced = execute_action(
        &ir,
        &state,
        "forward",
        &without_fields(),
        ActionActor::Attendant,
        None,
        &context(),
    )
    .expect("o atendente age");
    assert_eq!(
        advanced.new_state.current_node,
        Destination::Step {
            id: "depois".to_owned()
        },
        "a rota é a da última ação executada"
    );
}

#[test]
fn action_that_goes_for_end_and_decisive_same_with_other_actor_pending() {
    let ir = flow(vec![
        step(
            "triagem",
            &[ActionActor::Agent, ActionActor::Attendant],
            Vec::new(),
            vec![
                action("assumir", Some(ActionActor::Attendant), &[], "depois"),
                action_for_end("encerrar", None),
            ],
        ),
        step(
            "depois",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("ok", None)],
        ),
    ]);
    let state = start(&ir).expect("início");

    let result = execute_action(
        &ir,
        &state,
        "encerrar",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("a ação é válida");

    assert!(
        matches!(result.new_state.current_node, Destination::End { .. }),
        "a ação de saída leva ao end: {:?}",
        result.new_state.current_node
    );
    assert!(
        result.waiting.is_empty(),
        "não há ninguém a esperar depois do end"
    );
    assert_eq!(
        kinds(&result),
        vec![
            RecordEventKind::ActionExecuted,
            RecordEventKind::StepCompleted,
            RecordEventKind::ExecutionCompleted,
        ],
        "sem `step_entrou`: o destino é o end, que conclui a execução"
    );
    assert_eq!(
        result.new_state.status,
        ExecutionStatus::Completed,
        "o end conclui a execução na mesma passagem"
    );
    assert!(!result.ends_service, "este end não encerra o atendimento");
}

#[test]
fn step_with_restricted_action_single_actor_does_not_wait_other() {
    let ir = flow(vec![
        step(
            "collect",
            &[ActionActor::Agent, ActionActor::Attendant],
            Vec::new(),
            vec![
                action("confirm", None, &[], "depois"),
                action_for_end("withdraw", Some(ActionActor::Attendant)),
            ],
        ),
        step(
            "depois",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("ok", None)],
        ),
    ]);
    let state = start(&ir).expect("início");

    let result = execute_action(
        &ir,
        &state,
        "confirm",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("a ação é válida");

    assert_eq!(
        result.new_state.current_node,
        Destination::Step {
            id: "depois".to_owned()
        }
    );
    assert!(result.waiting.is_empty());
}

#[test]
fn required_actors_come_from_actions_in_text_order() {
    let step = step(
        "mista",
        &[ActionActor::Agent, ActionActor::Attendant],
        Vec::new(),
        vec![
            action("assumir", Some(ActionActor::Attendant), &[], "depois"),
            action_for_end("withdraw", Some(ActionActor::Attendant)),
            action("livre", None, &[], "depois"),
            action("registrar", Some(ActionActor::Agent), &[], "depois"),
            action("registrar_de_novo", Some(ActionActor::Agent), &[], "depois"),
        ],
    );

    assert_eq!(
        required_actors(&step),
        vec![ActionActor::Agent, ActionActor::Attendant],
        "sem repetição, sem o actor da ação de end, na ordem alfabética do text"
    );
}

#[test]
fn missing_fields_lists_only_required_in_script_order() {
    let step = step(
        "collect",
        &[ActionActor::Agent],
        vec![
            field("address", FieldKind::Text, true, &[]),
            field("bairro", FieldKind::Text, false, &[]),
            field("period", FieldKind::Option, true, &["morning", "afternoon"]),
        ],
        Vec::new(),
    );
    let mut data = poph_flows::Data::new();
    data.insert(
        "collect".to_owned(),
        json!({ "address": "G Street", "bairro": "Centro" }),
    );

    assert_eq!(missing_fields(&step, &data), vec!["period".to_owned()]);

    data.insert(
        "collect".to_owned(),
        json!({ "address": "G Street", "period": "afternoon" }),
    );
    assert!(missing_fields(&step, &data).is_empty());
}

#[test]
fn repeating_key_generates_no_second_event() {
    let ir = flow_simple();
    let state = start(&ir).expect("início");
    let entry = fields(json!({ "address": "H Street" }));

    let first_pass = execute_action(
        &ir,
        &state,
        "confirm",
        &entry,
        ActionActor::Agent,
        Some("chave-1"),
        &context(),
    )
    .expect("primeira passagem");
    assert!(!first_pass.repeated);
    assert!(!first_pass.events.is_empty());

    let second_pass = execute_action(
        &ir,
        &first_pass.new_state,
        "confirm",
        &entry,
        ActionActor::Agent,
        Some("chave-1"),
        &context(),
    )
    .expect("a repetição não é erro");

    assert!(second_pass.repeated);
    assert!(second_pass.events.is_empty(), "repetir não grava evento");
    assert!(second_pass.effects.is_empty());
    assert_eq!(
        second_pass.new_state, first_pass.new_state,
        "o estado não muda na repetição"
    );

    let third = execute_action(
        &ir,
        &second_pass.new_state,
        "ok",
        &without_fields(),
        ActionActor::Agent,
        Some("chave-2"),
        &context(),
    )
    .expect("chave nova aplica");
    assert!(!third.repeated);
    assert!(!third.events.is_empty());
}

#[test]
fn repeated_key_returns_who_was_missing_when_step_became_partial() {
    let ir = flow_with_two_actors();
    let state = start(&ir).expect("início");
    let first_pass = execute_action(
        &ir,
        &state,
        "registrar",
        &without_fields(),
        ActionActor::Agent,
        Some("chave-triagem"),
        &context(),
    )
    .expect("primeira passagem");
    assert_eq!(first_pass.waiting, vec![ActionActor::Attendant]);

    let repeated = execute_action(
        &ir,
        &first_pass.new_state,
        "registrar",
        &without_fields(),
        ActionActor::Agent,
        Some("chave-triagem"),
        &context(),
    )
    .expect("repetição");

    assert!(repeated.repeated);
    assert_eq!(
        repeated.waiting,
        vec![ActionActor::Attendant],
        "a repetição devolve o mesmo desfecho"
    );
    assert!(repeated.events.is_empty());
}

#[test]
fn missing_action_returns_valid_ones_and_changes_nothing() {
    let ir = flow_simple();
    let state = start(&ir).expect("início");

    let error = execute_action(
        &ir,
        &state,
        "concluir",
        &fields(json!({ "address": "I Street" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("`concluir` não existe");

    let text = reason(&error);
    assert!(
        text.contains("`confirm`") && text.contains("`withdraw`"),
        "a message lista as ações válidas: {text}"
    );
    assert_eq!(error.http_status(), 409);
    assert!(state.data.is_empty());
    assert_eq!(
        state.current_node,
        Destination::Step {
            id: "collect".to_owned()
        }
    );
}

#[test]
fn step_without_action_warns_it_has_no_exit() {
    let ir = flow(vec![
        step("collect", &[ActionActor::Agent], Vec::new(), Vec::new()),
        step(
            "depois",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("ok", None)],
        ),
    ]);
    let state = start(&ir).expect("início");

    let error = execute_action(
        &ir,
        &state,
        "qualquer",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("a step não tem ação");
    assert!(reason(&error).contains("none (the step has no exit)"));
}

#[test]
fn already_closed_execution_refuses_action() {
    let ir = flow_simple();
    let mut state = start(&ir).expect("início");
    state.status = ExecutionStatus::Completed;

    let error = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "address": "J Street" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("execução concluída não aceita ação");
    assert!(reason(&error).contains("completed"));
}

#[test]
fn execution_stopped_at_decision_settles_before_running_action() {
    let mut ir = flow_simple();
    ir.decisions = vec![poph_flows::ir::Decision {
        id: "escolher_rota".to_owned(),
        condition: poph_flows::ir::Rule::Empty {
            field: "collect.address".to_owned(),
        },
        then: Destination::Step {
            id: "collect".to_owned(),
        },
        otherwise: Destination::Step {
            id: "confirmation".to_owned(),
        },
    }];
    let mut state = start(&ir).expect("início");
    state.current_node = Destination::Decision {
        id: "escolher_rota".to_owned(),
    };

    let result = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "address": "10 Flowers Street" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("a decisão é resolvida e a ação vale na step de destino");

    assert_eq!(
        kinds(&result),
        vec![
            RecordEventKind::DecisionResolved,
            RecordEventKind::StepEntered,
            RecordEventKind::FieldsFilled,
            RecordEventKind::ActionExecuted,
            RecordEventKind::StepCompleted,
            RecordEventKind::StepEntered,
        ],
        "a decisão é resolvida antes da ação"
    );
    assert_eq!(
        result.new_state.current_node,
        Destination::Step {
            id: "confirmation".to_owned()
        }
    );
}

#[test]
fn action_for_step_missing_and_ir_divergent() {
    let ir = flow(vec![step(
        "collect",
        &[ActionActor::Agent],
        Vec::new(),
        vec![action("ok", None, &[], "step_que_nao_existe")],
    )]);
    let state = start(&ir).expect("início");

    let error = execute_action(
        &ir,
        &state,
        "ok",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("o destino não existe na estrutura");
    assert!(
        matches!(error, DomainError::IrDivergent { .. }),
        "{error:?}"
    );
}

#[test]
fn same_entry_produces_same_result() {
    let ir = flow_with_two_actors();
    let state = start(&ir).expect("início");
    let entry = fields(json!({ "summary": "troca de produto" }));

    let first_result = execute_action(
        &ir,
        &state,
        "registrar",
        &entry,
        ActionActor::Agent,
        Some("chave"),
        &context(),
    )
    .expect("primeira");
    let second_result = execute_action(
        &ir,
        &state,
        "registrar",
        &entry,
        ActionActor::Agent,
        Some("chave"),
        &context(),
    )
    .expect("segunda");

    assert_eq!(first_result, second_result);
}

#[test]
fn golden_ir_schedule_visit_runs_from_start_to_end_of_step() {
    let path = format!(
        "{}/../../tests/flows/ir/schedule_visit.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    let ir = Ir::from_json(&text).expect("a IR dourada é JSON válido");

    let state = start(&ir).expect("início");
    assert_eq!(
        state.current_node,
        Destination::Step {
            id: "collect".to_owned()
        }
    );

    let collectdo = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "address": "10 Flowers Street", "period": "morning" })),
        ActionActor::Agent,
        Some("action-1"),
        &context(),
    )
    .expect("a ação confirmar é válida");
    assert_eq!(
        collectdo.new_state.current_node,
        Destination::Step {
            id: "confirmation".to_owned()
        }
    );

    let confirmed = execute_action(
        &ir,
        &collectdo.new_state,
        "ok",
        &without_fields(),
        ActionActor::Agent,
        Some("action-2"),
        &context(),
    )
    .expect("a ação ok é válida");
    assert!(
        matches!(confirmed.new_state.current_node, Destination::End { .. }),
        "{:?}",
        confirmed.new_state.current_node
    );
}

#[test]
fn customer_data_stored_as_value_never_interpreted() {
    let ir = flow_simple();
    let state = start(&ir).expect("início");
    let client = "__import__('os').system('ls')";

    let result = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "address": client })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("o text do client é só um text");

    assert_eq!(
        result.new_state.data["collect"]["address"],
        json!(client),
        "o value sai como entrou, sem virar código"
    );
}

#[test]
fn state_survives_json_round_trip() {
    let ir = flow_simple();
    let result = execute_action(
        &ir,
        &start(&ir).expect("início"),
        "confirm",
        &fields(json!({ "address": "K Street" })),
        ActionActor::Agent,
        Some("chave"),
        &context(),
    )
    .expect("ação válida");

    let json = serde_json::to_string(&result.new_state).expect("serializa");
    let returned: State = serde_json::from_str(&json).expect("lê");
    assert_eq!(returned, result.new_state);
}
