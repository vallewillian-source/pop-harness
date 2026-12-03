use poph_flows::engine::{
    Campos, Context, Estado, execute_action, missing_fields, required_actors, start,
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
            result: Some("Finished".to_owned()),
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

fn flow_simple() -> Ir {
    flow(vec![
        step(
            "coleta",
            &[ActionActor::Agent],
            vec![field("endereco", FieldKind::Text, true, &[])],
            vec![
                action("confirmar", None, &["endereco"], "confirmacao"),
                action("desistir", None, &[], "confirmacao"),
            ],
        ),
        step(
            "confirmacao",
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
            vec![field("resumo", FieldKind::Text, false, &[])],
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

fn motivo(error: &DomainError) -> String {
    match error {
        DomainError::InvalidAction { reason: motivo, .. } => motivo.clone(),
        other => panic!("esperava action_invalida e veio {other:?}"),
    }
}

fn errors_fields(error: &DomainError) -> Vec<String> {
    match error {
        DomainError::InvalidStepFields { errors, .. } => errors.clone(),
        other => panic!("esperava invalid_fields e veio {other:?}"),
    }
}

fn kinds(result: &poph_flows::engine::Resultado) -> Vec<RecordEventKind> {
    result.events.iter().map(|evento| evento.kind).collect()
}

#[test]
fn start_begins_at_start_step_with_empty_state() {
    let ir = flow_simple();
    let estado = start(&ir).expect("the start step exists");

    assert_eq!(estado.flow_id, "teste");
    assert_eq!(estado.status, ExecutionStatus::Active);
    assert_eq!(
        estado.no_atual,
        Destination::Step {
            id: "coleta".to_owned()
        }
    );
    assert!(estado.data.is_empty(), "the new execution has no data");
    assert!(estado.actors_who_acted.is_empty());
    assert!(estado.keys.is_empty());
    assert_eq!(estado.result, None);
}

#[test]
fn start_refuses_ir_pointing_to_missing_step() {
    let mut ir = flow_simple();
    ir.start = "nao_existe".to_owned();

    let error = start(&ir).expect_err("the start step does not exist");
    assert!(
        matches!(error, DomainError::IrDivergent { .. }),
        "esperava ir_divergent e veio {error:?}"
    );
    assert_eq!(error.api_code(), "ir_divergent");
}

#[test]
fn action_validates_records_fields_and_advances_for_step_target() {
    let ir = flow_simple();
    let estado = start(&ir).expect("beginning");

    let result = execute_action(
        &ir,
        &estado,
        "confirmar",
        &fields(json!({ "endereco": "10 Flower Street" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("the action is valid");

    assert_eq!(
        result.new_state.no_atual,
        Destination::Step {
            id: "confirmacao".to_owned()
        }
    );
    assert_eq!(
        result.new_state.data.get("coleta"),
        Some(&json!({ "endereco": "10 Flower Street" })),
        "os fields ficam em dados[step][field]"
    );
    assert!(
        result.new_state.actors_who_acted.is_empty(),
        "the new step starts without an actor who acted"
    );
    assert!(result.waiting.is_empty());
    assert!(!result.repeated);
    assert!(result.effects.is_empty(), "effects belong to FX-14");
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
        json!({ "etapa": "confirmacao" }),
        "o evento de entrada diz a step nova"
    );
}

#[test]
fn data_from_previous_steps_remains_in_execution() {
    let ir = flow_simple();
    let mut estado = start(&ir).expect("beginning");
    estado = execute_action(
        &ir,
        &estado,
        "confirmar",
        &fields(json!({ "endereco": "Rua A" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("first action")
    .new_state;

    let result = execute_action(
        &ir,
        &estado,
        "ok",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("second action");

    assert_eq!(
        result.new_state.data.get("coleta"),
        Some(&json!({ "endereco": "Rua A" })),
        "the previous step data is not lost"
    );
    assert_eq!(
        result.new_state.no_atual,
        Destination::End {
            id: "concluido".to_owned(),
            result: Some("Finished".to_owned()),
            ends_service: false,
        },
        "an action going to end leaves the state at the end node (FX-14 finishes it)"
    );
}

#[test]
fn field_text_stored_without_edge_spaces() {
    let ir = flow_simple();
    let estado = start(&ir).expect("beginning");

    let result = execute_action(
        &ir,
        &estado,
        "confirmar",
        &fields(json!({ "endereco": "  Rua B  " })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("the action is valid");

    assert_eq!(
        result.new_state.data.get("coleta"),
        Some(&json!({ "endereco": "Rua B" }))
    );
}

#[test]
fn required_field_missing_returns_list_of_what_is_missing() {
    let ir = flow_simple();
    let estado = start(&ir).expect("beginning");

    let error = execute_action(
        &ir,
        &estado,
        "confirmar",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("`endereco` is required");

    let errors = errors_fields(&error);
    assert_eq!(error.api_code(), "invalid_fields");
    assert!(
        errors
            .iter()
            .any(|error| error.contains("`confirmar`") && error.contains("`endereco`")),
        "the message says the action and the field: {errors:?}"
    );
}

#[test]
fn requires_field_step_does_not_declare_warns_that() {
    let ir = flow(vec![
        step(
            "coleta",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action("confirmar", None, &["cep"], "depois")],
        ),
        step(
            "depois",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("ok", None)],
        ),
    ]);
    let estado = start(&ir).expect("beginning");

    let error = execute_action(
        &ir,
        &estado,
        "confirmar",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("`cep` does not exist in the step");

    let errors = errors_fields(&error);
    assert!(
        errors[0].contains("`cep`") && errors[0].contains("does not have"),
        "the message says the step does not declare the field: {errors:?}"
    );
}

#[test]
fn field_informed_before_counts_for_requires_of_next_action() {
    let ir = flow(vec![
        step(
            "coleta",
            &[ActionActor::Agent],
            vec![field("endereco", FieldKind::Text, true, &[])],
            vec![
                action("anotar", None, &[], "coleta"),
                action("confirmar", None, &["endereco"], "confirmacao"),
            ],
        ),
        step(
            "confirmacao",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("ok", None)],
        ),
    ]);
    let mut estado = start(&ir).expect("beginning");

    estado = execute_action(
        &ir,
        &estado,
        "anotar",
        &fields(json!({ "endereco": "Rua C" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("anotar o field")
    .new_state;

    let result = execute_action(
        &ir,
        &estado,
        "confirmar",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("the field was already recorded");
    assert_eq!(
        result.new_state.no_atual,
        Destination::Step {
            id: "confirmacao".to_owned()
        }
    );
}

#[test]
fn field_with_wrong_kind_refused_with_what_came() {
    let ir = flow(vec![
        step(
            "coleta",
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
    let estado = start(&ir).expect("beginning");

    let error = execute_action(
        &ir,
        &estado,
        "ok",
        &fields(json!({ "idade": "quarenta" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("a number received text");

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
                field("booleano", FieldKind::Boolean, false, &[]),
                field("anexo", FieldKind::Attachment, false, &[]),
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
    let estado = start(&ir).expect("beginning");

    let error = execute_action(
        &ir,
        &estado,
        "ok",
        &fields(json!({
            "text": 10,
            "data": "22/11/2026",
            "booleano": "sim",
            "anexo": { "kind": "application/pdf" },
        })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("all values are in the wrong kind");

    let errors = errors_fields(&error);
    assert_eq!(errors.len(), 4, "{errors:?}");
    assert!(errors[0].starts_with("anexo:"), "{errors:?}");
    assert!(errors[1].starts_with("booleano:"), "{errors:?}");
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
                field("numero", FieldKind::Number, false, &[]),
                field("data", FieldKind::Data, false, &[]),
                field("booleano", FieldKind::Boolean, false, &[]),
                field("anexo", FieldKind::Attachment, false, &[]),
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
    let estado = start(&ir).expect("beginning");
    let attachment = json!({ "name": "laudo.pdf", "kind": "application/pdf", "tamanho": 1024 });

    let result = execute_action(
        &ir,
        &estado,
        "ok",
        &fields(json!({
            "text": "ok",
            "numero": 42,
            "data": "2026-11-22",
            "booleano": true,
            "anexo": attachment,
        })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("all values are in the right kind");

    assert_eq!(
        result.new_state.data.get("cadastro"),
        Some(&json!({
            "text": "ok",
            "numero": 42,
            "data": "2026-11-22",
            "booleano": true,
            "anexo": attachment,
        }))
    );
}

#[test]
fn option_outside_list_refused_with_options() {
    let ir = flow(vec![
        step(
            "coleta",
            &[ActionActor::Agent],
            vec![field(
                "periodo",
                FieldKind::Option,
                false,
                &["morning", "tarde"],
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
    let estado = start(&ir).expect("beginning");

    let error = execute_action(
        &ir,
        &estado,
        "ok",
        &fields(json!({ "periodo": "noite" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("`noite` is not in the list");

    let errors = errors_fields(&error);
    assert!(
        errors[0].contains("`morning`") && errors[0].contains("`tarde`"),
        "the message lists the options: {errors:?}"
    );
}

#[test]
fn field_other_step_and_refused_with_fields_step() {
    let ir = flow_simple();
    let estado = start(&ir).expect("beginning");

    let error = execute_action(
        &ir,
        &estado,
        "confirmar",
        &fields(json!({ "cep": "20000-000", "endereco": "Rua D" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("`cep` is not a field of `coleta`");

    let errors = errors_fields(&error);
    assert_eq!(errors.len(), 1);
    assert!(
        errors[0].contains("`cep`") && errors[0].contains("`endereco`"),
        "the message names the refused field and the valid ones: {errors:?}"
    );
}

#[test]
fn field_with_prefix_step_and_refused_with_hint() {
    let ir = flow_simple();
    let estado = start(&ir).expect("beginning");

    let error = execute_action(
        &ir,
        &estado,
        "confirmar",
        &fields(json!({ "coleta.endereco": "Rua E" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("the value comes by field id, without a prefix");

    let errors = errors_fields(&error);
    assert!(
        errors[0].contains("without the step prefix"),
        "a message ensina a forma certa: {errors:?}"
    );
}

#[test]
fn field_required_not_accepts_value_empty() {
    let ir = flow_simple();
    let estado = start(&ir).expect("beginning");

    let error = execute_action(
        &ir,
        &estado,
        "confirmar",
        &fields(json!({ "endereco": "   " })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("a required field came empty");

    assert!(errors_fields(&error)[0].contains("required"));
}

#[test]
fn field_optional_accepts_null_and_field_counts_as_empty() {
    let ir = flow(vec![
        step(
            "coleta",
            &[ActionActor::Agent],
            vec![field("bairro", FieldKind::Text, false, &[])],
            vec![
                action("limpar", None, &[], "coleta"),
                action("confirmar", None, &["bairro"], "depois"),
            ],
        ),
        step(
            "depois",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("end", None)],
        ),
    ]);
    let estado = start(&ir).expect("beginning");

    let with_null = execute_action(
        &ir,
        &estado,
        "limpar",
        &fields(json!({ "bairro": Json::Null })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("field opcional aceita nulo");
    assert_eq!(
        with_null.new_state.data.get("coleta"),
        Some(&json!({ "bairro": Json::Null }))
    );

    let error = execute_action(
        &ir,
        &with_null.new_state,
        "confirmar",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("null does not fill");
    assert!(errors_fields(&error)[0].contains("`bairro`"));
}

#[test]
fn actor_outside_actors_step_and_refused() {
    let ir = flow_simple();
    let estado = start(&ir).expect("beginning");

    let error = execute_action(
        &ir,
        &estado,
        "confirmar",
        &fields(json!({ "endereco": "Rua F" })),
        ActionActor::Attendant,
        None,
        &context(),
    )
    .expect_err("the step only allows the agent");

    let text = motivo(&error);
    assert!(
        text.contains("`atendente`") && text.contains("`agente`"),
        "the message says who tried and who can: {text}"
    );
}

#[test]
fn action_restricted_attendant_refused_for_agent() {
    let ir = flow_with_two_actors();
    let estado = start(&ir).expect("beginning");

    let error = execute_action(
        &ir,
        &estado,
        "assumir",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("`assumir` belongs to the attendant");

    let text = motivo(&error);
    assert!(
        text.contains("`assumir`") && text.contains("`atendente`"),
        "the message says the action and the owner: {text}"
    );
}

#[test]
fn step_with_two_actors_stays_partial_and_says_who_missing() {
    let ir = flow_with_two_actors();
    let estado = start(&ir).expect("beginning");

    let result = execute_action(
        &ir,
        &estado,
        "registrar",
        &fields(json!({ "resumo": "client quer troca" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("the action is valid");

    assert_eq!(
        result.new_state.no_atual,
        Destination::Step {
            id: "triagem".to_owned()
        },
        "the step does not advance while the attendant does not act"
    );
    assert_eq!(result.waiting, vec![ActionActor::Attendant]);
    assert_eq!(result.new_state.actors_who_acted, vec![ActionActor::Agent]);
    assert_eq!(
        kinds(&result),
        vec![
            RecordEventKind::FieldsFilled,
            RecordEventKind::ActionExecuted,
        ],
        "a partial step has no completion or entry event"
    );
    assert_eq!(
        result.events[1].payload["parcial"],
        json!(true),
        "the action event records that the step became partial"
    );
}

#[test]
fn step_advances_when_second_actor_acts() {
    let ir = flow_with_two_actors();
    let mut estado = start(&ir).expect("beginning");
    estado = execute_action(
        &ir,
        &estado,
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
        &estado,
        "assumir",
        &without_fields(),
        ActionActor::Attendant,
        None,
        &context(),
    )
    .expect("segundo actor");

    assert_eq!(
        result.new_state.no_atual,
        Destination::Step {
            id: "depois".to_owned()
        }
    );
    assert!(result.waiting.is_empty());
    assert!(
        result.new_state.actors_who_acted.is_empty(),
        "the new step does not inherit who acted in the previous one"
    );
    assert_eq!(
        kinds(&result),
        vec![
            RecordEventKind::ActionExecuted,
            RecordEventKind::StepCompleted,
            RecordEventKind::StepEntered,
        ],
        "the second actor finishes the step and enters the next one"
    );
}

#[test]
fn both_actors_arrive_same_target_in_any_order() {
    let ir = flow_with_two_actors();

    let mut agent_first = start(&ir).expect("beginning");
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

    let mut attendant_first = start(&ir).expect("beginning");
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
        end_agent_first.new_state.no_atual, end_attendant_first.new_state.no_atual,
        "as duas ordens terminam na mesma step"
    );
    assert_eq!(
        end_agent_first.new_state.no_atual,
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
                action("resolver", None, &[], "other"),
                action_for_end("forward", Some(ActionActor::Attendant)),
            ],
        ),
        step(
            "other",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("ok", None)],
        ),
    ]);
    let estado = start(&ir).expect("beginning");

    let result = execute_action(
        &ir,
        &estado,
        "resolver",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("the unrestricted action is valid");

    assert_eq!(
        result.new_state.no_atual,
        Destination::Step {
            id: "other".to_owned()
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
                action("resolver", None, &[], "other"),
            ],
        ),
        step(
            "depois",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("ok", None)],
        ),
        step(
            "other",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("ok", None)],
        ),
    ]);
    let mut estado = start(&ir).expect("beginning");

    let partial = execute_action(
        &ir,
        &estado,
        "resolver",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("the unrestricted action is valid");
    assert_eq!(
        partial.new_state.no_atual,
        Destination::Step {
            id: "triagem".to_owned()
        },
        "the attendant has not acted yet"
    );
    assert_eq!(partial.waiting, vec![ActionActor::Attendant]);

    estado = partial.new_state;
    let advanced = execute_action(
        &ir,
        &estado,
        "forward",
        &without_fields(),
        ActionActor::Attendant,
        None,
        &context(),
    )
    .expect("o atendente age");
    assert_eq!(
        advanced.new_state.no_atual,
        Destination::Step {
            id: "depois".to_owned()
        },
        "the route is that of the last executed action"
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
    let estado = start(&ir).expect("beginning");

    let result = execute_action(
        &ir,
        &estado,
        "encerrar",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("the action is valid");

    assert!(
        matches!(result.new_state.no_atual, Destination::End { .. }),
        "the exit action leads to end: {:?}",
        result.new_state.no_atual
    );
    assert!(
        result.waiting.is_empty(),
        "there is no one to wait for after end"
    );
    assert_eq!(
        kinds(&result),
        vec![
            RecordEventKind::ActionExecuted,
            RecordEventKind::StepCompleted,
            RecordEventKind::ExecutionCompleted,
        ],
        "without `step_entrou`: the destination is end, which finishes the execution"
    );
    assert_eq!(
        result.new_state.status,
        ExecutionStatus::Completed,
        "the end finishes the execution in the same passage"
    );
    assert!(!result.ends_service, "this end does not close the service");
}

#[test]
fn step_with_restricted_action_single_actor_does_not_wait_other() {
    let ir = flow(vec![
        step(
            "coleta",
            &[ActionActor::Agent, ActionActor::Attendant],
            Vec::new(),
            vec![
                action("confirmar", None, &[], "depois"),
                action_for_end("desistir", Some(ActionActor::Attendant)),
            ],
        ),
        step(
            "depois",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("ok", None)],
        ),
    ]);
    let estado = start(&ir).expect("beginning");

    let result = execute_action(
        &ir,
        &estado,
        "confirmar",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("the action is valid");

    assert_eq!(
        result.new_state.no_atual,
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
            action_for_end("desistir", Some(ActionActor::Attendant)),
            action("livre", None, &[], "depois"),
            action("registrar", Some(ActionActor::Agent), &[], "depois"),
            action("registrar_de_novo", Some(ActionActor::Agent), &[], "depois"),
        ],
    );

    assert_eq!(
        required_actors(&step),
        vec![ActionActor::Agent, ActionActor::Attendant],
        "without repetition, without the end action actor, in the alphabetical order of the text"
    );
}

#[test]
fn missing_fields_lists_only_required_in_script_order() {
    let step = step(
        "coleta",
        &[ActionActor::Agent],
        vec![
            field("endereco", FieldKind::Text, true, &[]),
            field("bairro", FieldKind::Text, false, &[]),
            field("periodo", FieldKind::Option, true, &["morning", "tarde"]),
        ],
        Vec::new(),
    );
    let mut data = poph_flows::Data::new();
    data.insert(
        "coleta".to_owned(),
        json!({ "endereco": "Rua G", "bairro": "Centro" }),
    );

    assert_eq!(missing_fields(&step, &data), vec!["periodo".to_owned()]);

    data.insert(
        "coleta".to_owned(),
        json!({ "endereco": "Rua G", "periodo": "tarde" }),
    );
    assert!(missing_fields(&step, &data).is_empty());
}

#[test]
fn repeating_key_generates_no_second_event() {
    let ir = flow_simple();
    let estado = start(&ir).expect("beginning");
    let entry = fields(json!({ "endereco": "Rua H" }));

    let first_pass = execute_action(
        &ir,
        &estado,
        "confirmar",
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
        "confirmar",
        &entry,
        ActionActor::Agent,
        Some("chave-1"),
        &context(),
    )
    .expect("repetition is not an error");

    assert!(second_pass.repeated);
    assert!(
        second_pass.events.is_empty(),
        "repeating does not record an event"
    );
    assert!(second_pass.effects.is_empty());
    assert_eq!(
        second_pass.new_state, first_pass.new_state,
        "the state does not change on repetition"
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
    let estado = start(&ir).expect("beginning");
    let first_pass = execute_action(
        &ir,
        &estado,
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
    .expect("repetition");

    assert!(repeated.repeated);
    assert_eq!(
        repeated.waiting,
        vec![ActionActor::Attendant],
        "repetition returns the same outcome"
    );
    assert!(repeated.events.is_empty());
}

#[test]
fn missing_action_returns_valid_ones_and_changes_nothing() {
    let ir = flow_simple();
    let estado = start(&ir).expect("beginning");

    let error = execute_action(
        &ir,
        &estado,
        "concluir",
        &fields(json!({ "endereco": "Rua I" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("`concluir` does not exist");

    let text = motivo(&error);
    assert!(
        text.contains("`confirmar`") && text.contains("`desistir`"),
        "the message lists the valid actions: {text}"
    );
    assert_eq!(error.http_status(), 409);
    assert!(estado.data.is_empty());
    assert_eq!(
        estado.no_atual,
        Destination::Step {
            id: "coleta".to_owned()
        }
    );
}

#[test]
fn step_without_action_warns_it_has_no_exit() {
    let ir = flow(vec![
        step("coleta", &[ActionActor::Agent], Vec::new(), Vec::new()),
        step(
            "depois",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("ok", None)],
        ),
    ]);
    let estado = start(&ir).expect("beginning");

    let error = execute_action(
        &ir,
        &estado,
        "qualquer",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("the step has no action");
    assert!(motivo(&error).contains("none (the step has no exit)"));
}

#[test]
fn already_closed_execution_refuses_action() {
    let ir = flow_simple();
    let mut estado = start(&ir).expect("beginning");
    estado.status = ExecutionStatus::Completed;

    let error = execute_action(
        &ir,
        &estado,
        "confirmar",
        &fields(json!({ "endereco": "Rua J" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("a finished execution does not accept an action");
    assert!(motivo(&error).contains("concluida"));
}

#[test]
fn execution_stopped_at_decision_settles_before_running_action() {
    let mut ir = flow_simple();
    ir.decisions = vec![poph_flows::ir::Decision {
        id: "escolher_rota".to_owned(),
        condition: poph_flows::ir::Rule::Empty {
            field: "coleta.endereco".to_owned(),
        },
        then: Destination::Step {
            id: "coleta".to_owned(),
        },
        otherwise: Destination::Step {
            id: "confirmacao".to_owned(),
        },
    }];
    let mut estado = start(&ir).expect("beginning");
    estado.no_atual = Destination::Decision {
        id: "escolher_rota".to_owned(),
    };

    let result = execute_action(
        &ir,
        &estado,
        "confirmar",
        &fields(json!({ "endereco": "10 Flower Street" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("the decision is resolved and the action counts in the target step");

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
        "the decision is resolved before the action"
    );
    assert_eq!(
        result.new_state.no_atual,
        Destination::Step {
            id: "confirmacao".to_owned()
        }
    );
}

#[test]
fn action_for_step_missing_and_ir_divergent() {
    let ir = flow(vec![step(
        "coleta",
        &[ActionActor::Agent],
        Vec::new(),
        vec![action("ok", None, &[], "step_that_does_not_exist")],
    )]);
    let estado = start(&ir).expect("beginning");

    let error = execute_action(
        &ir,
        &estado,
        "ok",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("the destination does not exist in the structure");
    assert!(
        matches!(error, DomainError::IrDivergent { .. }),
        "{error:?}"
    );
}

#[test]
fn same_entry_produces_same_result() {
    let ir = flow_with_two_actors();
    let estado = start(&ir).expect("beginning");
    let entry = fields(json!({ "resumo": "troca de produto" }));

    let first_result = execute_action(
        &ir,
        &estado,
        "registrar",
        &entry,
        ActionActor::Agent,
        Some("chave"),
        &context(),
    )
    .expect("primeira");
    let second_result = execute_action(
        &ir,
        &estado,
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
    let ir = Ir::from_json(&text).expect("the golden IR is valid JSON");

    let estado = start(&ir).expect("beginning");
    assert_eq!(
        estado.no_atual,
        Destination::Step {
            id: "coleta".to_owned()
        }
    );

    let coletado = execute_action(
        &ir,
        &estado,
        "confirmar",
        &fields(json!({ "endereco": "10 Flower Street", "periodo": "manhã" })),
        ActionActor::Agent,
        Some("action-1"),
        &context(),
    )
    .expect("the confirm action is valid");
    assert_eq!(
        coletado.new_state.no_atual,
        Destination::Step {
            id: "confirmacao".to_owned()
        }
    );

    let confirmed = execute_action(
        &ir,
        &coletado.new_state,
        "ok",
        &without_fields(),
        ActionActor::Agent,
        Some("action-2"),
        &context(),
    )
    .expect("the ok action is valid");
    assert!(
        matches!(confirmed.new_state.no_atual, Destination::End { .. }),
        "{:?}",
        confirmed.new_state.no_atual
    );
}

#[test]
fn customer_data_stored_as_value_never_interpreted() {
    let ir = flow_simple();
    let estado = start(&ir).expect("beginning");
    let client = "__import__('os').system('ls')";

    let result = execute_action(
        &ir,
        &estado,
        "confirmar",
        &fields(json!({ "endereco": client })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("the client text is only a text");

    assert_eq!(
        result.new_state.data["coleta"]["endereco"],
        json!(client),
        "the value leaves as it entered, without becoming code"
    );
}

#[test]
fn state_survives_json_round_trip() {
    let ir = flow_simple();
    let result = execute_action(
        &ir,
        &start(&ir).expect("beginning"),
        "confirmar",
        &fields(json!({ "endereco": "Rua K" })),
        ActionActor::Agent,
        Some("chave"),
        &context(),
    )
    .expect("valid action");

    let json = serde_json::to_string(&result.new_state).expect("serializa");
    let returned: Estado = serde_json::from_str(&json).expect("reads");
    assert_eq!(returned, result.new_state);
}
