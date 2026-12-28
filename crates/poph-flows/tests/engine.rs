use poph_flows::engine::{
    Context, Fields, State, execute_action, missing_fields, required_actors, start,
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
            id: "completed".to_owned(),
            result: Some("Completed".to_owned()),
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
            id: "test".to_owned(),
            name: "Test".to_owned(),
            description: None,
        },
        trigger: Trigger {
            when: "the customer asks".to_owned(),
            not_when: None,
            examples: Vec::new(),
        },
        start: beginning,
        steps,
        decisions: Vec::new(),
        components: Vec::new(),
        ends: vec![End {
            id: "completed".to_owned(),
            result: Some("Completed".to_owned()),
            ends_service: false,
        }],
        defs: Vec::new(),
    }
}

fn fields(value: Json) -> Fields {
    value
        .as_object()
        .expect("the test supplies a fields object")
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
            "triage",
            &[ActionActor::Agent, ActionActor::Attendant],
            vec![field("summary", FieldKind::Text, false, &[])],
            vec![
                action("record", Some(ActionActor::Agent), &[], "after"),
                action("take_over", Some(ActionActor::Attendant), &[], "after"),
            ],
        ),
        step(
            "after",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("ok", None)],
        ),
    ])
}

fn reason(error: &DomainError) -> String {
    match error {
        DomainError::InvalidAction { reason, .. } => reason.clone(),
        other => panic!("expected invalid_action and got {other:?}"),
    }
}

fn errors_fields(error: &DomainError) -> Vec<String> {
    match error {
        DomainError::InvalidStepFields { errors, .. } => errors.clone(),
        other => panic!("expected invalid_fields and got {other:?}"),
    }
}

fn kinds(result: &poph_flows::engine::TransitionOutcome) -> Vec<RecordEventKind> {
    result.events.iter().map(|event| event.kind).collect()
}

#[test]
fn start_begins_at_start_step_with_empty_state() {
    let ir = flow_simple();
    let state = start(&ir).expect("the start step exists");

    assert_eq!(state.flow_id, "test");
    assert_eq!(state.status, ExecutionStatus::Active);
    assert_eq!(
        state.current_node,
        Destination::Step {
            id: "collect".to_owned()
        }
    );
    assert!(state.data.is_empty(), "the new execution has no data");
    assert!(state.actors_who_acted.is_empty());
    assert!(state.keys.is_empty());
    assert_eq!(state.result, None);
}

#[test]
fn start_refuses_ir_pointing_to_missing_step() {
    let mut ir = flow_simple();
    ir.start = "does_not_exist".to_owned();

    let error = start(&ir).expect_err("the start step does not exist");
    assert!(
        matches!(error, DomainError::IrDivergent { .. }),
        "expected ir_divergent and got {error:?}"
    );
    assert_eq!(error.api_code(), "ir_divergent");
}

#[test]
fn action_validates_records_fields_and_advances_for_step_target() {
    let ir = flow_simple();
    let state = start(&ir).expect("start");

    let result = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "address": "10 Flowers Street" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("the action is valid");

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
        "the new step starts without the actor that acted"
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
        json!({ "step": "confirmation" }),
        "the entry event says the new step"
    );
}

#[test]
fn data_from_previous_steps_remains_in_execution() {
    let ir = flow_simple();
    let mut state = start(&ir).expect("start");
    state = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "address": "A Street" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("first action")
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
    .expect("second action");

    assert_eq!(
        result.new_state.data.get("collect"),
        Some(&json!({ "address": "A Street" })),
        "the data of the previous step is not lost"
    );
    assert_eq!(
        result.new_state.current_node,
        Destination::End {
            id: "completed".to_owned(),
            result: Some("Completed".to_owned()),
            ends_service: false,
        },
        "an action that goes to the end leaves the state at the end node (FX-14 completes it)"
    );
}

#[test]
fn field_text_stored_without_edge_spaces() {
    let ir = flow_simple();
    let state = start(&ir).expect("start");

    let result = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "address": "  B Street  " })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("the action is valid");

    assert_eq!(
        result.new_state.data.get("collect"),
        Some(&json!({ "address": "B Street" }))
    );
}

#[test]
fn required_field_missing_returns_list_of_what_is_missing() {
    let ir = flow_simple();
    let state = start(&ir).expect("start");

    let error = execute_action(
        &ir,
        &state,
        "confirm",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("`address` is required");

    let errors = errors_fields(&error);
    assert_eq!(error.api_code(), "invalid_fields");
    assert!(
        errors
            .iter()
            .any(|error| error.contains("`confirm`") && error.contains("`address`")),
        "the message says the action and the field: {errors:?}"
    );
}

#[test]
fn requires_field_step_does_not_declare_warns_that() {
    let ir = flow(vec![
        step(
            "collect",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action("confirm", None, &["cep"], "after")],
        ),
        step(
            "after",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("ok", None)],
        ),
    ]);
    let state = start(&ir).expect("start");

    let error = execute_action(
        &ir,
        &state,
        "confirm",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("`zip` does not exist in the step");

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
    let mut state = start(&ir).expect("start");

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
    .expect("the field was already recorded");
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
            vec![field("age", FieldKind::Number, false, &[])],
            vec![action("ok", None, &[], "after")],
        ),
        step(
            "after",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("end", None)],
        ),
    ]);
    let state = start(&ir).expect("start");

    let error = execute_action(
        &ir,
        &state,
        "ok",
        &fields(json!({ "age": "forty" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("a number received text");

    let errors = errors_fields(&error);
    assert_eq!(errors.len(), 1);
    assert!(
        errors[0].contains("age") && errors[0].contains("number") && errors[0].contains("text"),
        "the message names the field, what was expected and what came: {errors:?}"
    );
}

#[test]
fn each_field_kind_refuses_value_not_its_own() {
    let ir = flow(vec![
        step(
            "registration",
            &[ActionActor::Agent],
            vec![
                field("text", FieldKind::Text, false, &[]),
                field("data", FieldKind::Data, false, &[]),
                field("boolean", FieldKind::Boolean, false, &[]),
                field("attachment", FieldKind::Attachment, false, &[]),
            ],
            vec![action("ok", None, &[], "after")],
        ),
        step(
            "after",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("end", None)],
        ),
    ]);
    let state = start(&ir).expect("start");

    let error = execute_action(
        &ir,
        &state,
        "ok",
        &fields(json!({
            "text": 10,
            "data": "22/11/2026",
            "boolean": "yes",
            "attachment": { "kind": "application/pdf" },
        })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("all values are in the wrong kind");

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
            "registration",
            &[ActionActor::Agent],
            vec![
                field("text", FieldKind::Text, false, &[]),
                field("number", FieldKind::Number, false, &[]),
                field("data", FieldKind::Data, false, &[]),
                field("boolean", FieldKind::Boolean, false, &[]),
                field("attachment", FieldKind::Attachment, false, &[]),
            ],
            vec![action("ok", None, &[], "after")],
        ),
        step(
            "after",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("end", None)],
        ),
    ]);
    let state = start(&ir).expect("start");
    let attachment = json!({ "name": "report.pdf", "kind": "application/pdf", "size": 1024 });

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
    .expect("all values are of the right kind");

    assert_eq!(
        result.new_state.data.get("registration"),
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
            vec![action("ok", None, &[], "after")],
        ),
        step(
            "after",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("end", None)],
        ),
    ]);
    let state = start(&ir).expect("start");

    let error = execute_action(
        &ir,
        &state,
        "ok",
        &fields(json!({ "period": "evening" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("`night` is not in the list");

    let errors = errors_fields(&error);
    assert!(
        errors[0].contains("`morning`") && errors[0].contains("`afternoon`"),
        "the message lists the options: {errors:?}"
    );
}

#[test]
fn field_other_step_and_refused_with_fields_step() {
    let ir = flow_simple();
    let state = start(&ir).expect("start");

    let error = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "cep": "20000-000", "address": "D Street" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("`zip` is not a field of `collect`");

    let errors = errors_fields(&error);
    assert_eq!(errors.len(), 1);
    assert!(
        errors[0].contains("`cep`") && errors[0].contains("`address`"),
        "the message cites the rejected field and the valid ones: {errors:?}"
    );
}

#[test]
fn field_with_prefix_step_and_refused_with_hint() {
    let ir = flow_simple();
    let state = start(&ir).expect("start");

    let error = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "collect.address": "E Street" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("the value comes by field id, without a prefix");

    let errors = errors_fields(&error);
    assert!(
        errors[0].contains("without the step prefix"),
        "the message teaches the right form: {errors:?}"
    );
}

#[test]
fn field_required_not_accepts_value_empty() {
    let ir = flow_simple();
    let state = start(&ir).expect("start");

    let error = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "address": "   " })),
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
            "collect",
            &[ActionActor::Agent],
            vec![field("district", FieldKind::Text, false, &[])],
            vec![
                action("clear", None, &[], "collect"),
                action("confirm", None, &["district"], "after"),
            ],
        ),
        step(
            "after",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("end", None)],
        ),
    ]);
    let state = start(&ir).expect("start");

    let with_null = execute_action(
        &ir,
        &state,
        "clear",
        &fields(json!({ "district": Json::Null })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("an optional field accepts null");
    assert_eq!(
        with_null.new_state.data.get("collect"),
        Some(&json!({ "district": Json::Null }))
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
    .expect_err("null does not fill");
    assert!(errors_fields(&error)[0].contains("`district`"));
}

#[test]
fn actor_outside_actors_step_and_refused() {
    let ir = flow_simple();
    let state = start(&ir).expect("start");

    let error = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "address": "F Street" })),
        ActionActor::Attendant,
        None,
        &context(),
    )
    .expect_err("the step only allows the agent");

    let text = reason(&error);
    assert!(
        text.contains("`attendant`") && text.contains("`agent`"),
        "the message says who tried and who can: {text}"
    );
}

#[test]
fn action_restricted_attendant_refused_for_agent() {
    let ir = flow_with_two_actors();
    let state = start(&ir).expect("start");

    let error = execute_action(
        &ir,
        &state,
        "take_over",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("`take_over` belongs to the attendant");

    let text = reason(&error);
    assert!(
        text.contains("`take_over`") && text.contains("`attendant`"),
        "the message says the action and the owner: {text}"
    );
}

#[test]
fn step_with_two_actors_stays_partial_and_says_who_missing() {
    let ir = flow_with_two_actors();
    let state = start(&ir).expect("start");

    let result = execute_action(
        &ir,
        &state,
        "record",
        &fields(json!({ "summary": "client quer troca" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("the action is valid");

    assert_eq!(
        result.new_state.current_node,
        Destination::Step {
            id: "triage".to_owned()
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
        result.events[1].payload["partial"],
        json!(true),
        "the action event records that the step became partial"
    );
}

#[test]
fn step_advances_when_second_actor_acts() {
    let ir = flow_with_two_actors();
    let mut state = start(&ir).expect("start");
    state = execute_action(
        &ir,
        &state,
        "record",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("first actor")
    .new_state;

    let result = execute_action(
        &ir,
        &state,
        "take_over",
        &without_fields(),
        ActionActor::Attendant,
        None,
        &context(),
    )
    .expect("second actor");

    assert_eq!(
        result.new_state.current_node,
        Destination::Step {
            id: "after".to_owned()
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
        "the second actor completes the step and enters the next one"
    );
}

#[test]
fn both_actors_arrive_same_target_in_any_order() {
    let ir = flow_with_two_actors();

    let mut agent_first = start(&ir).expect("start");
    agent_first = execute_action(
        &ir,
        &agent_first,
        "record",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("agent first")
    .new_state;
    let end_agent_first = execute_action(
        &ir,
        &agent_first,
        "take_over",
        &without_fields(),
        ActionActor::Attendant,
        None,
        &context(),
    )
    .expect("attendant after");

    let mut attendant_first = start(&ir).expect("start");
    attendant_first = execute_action(
        &ir,
        &attendant_first,
        "take_over",
        &without_fields(),
        ActionActor::Attendant,
        None,
        &context(),
    )
    .expect("attendant first")
    .new_state;
    let end_attendant_first = execute_action(
        &ir,
        &attendant_first,
        "record",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("agent after");

    assert_eq!(
        end_agent_first.new_state.current_node, end_attendant_first.new_state.current_node,
        "both orders end in the same step"
    );
    assert_eq!(
        end_agent_first.new_state.current_node,
        Destination::Step {
            id: "after".to_owned()
        }
    );
}

#[test]
fn unrestricted_action_advances_alone() {
    let ir = flow(vec![
        step(
            "triage",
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
    let state = start(&ir).expect("start");

    let result = execute_action(
        &ir,
        &state,
        "resolver",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("the unrestricted action is valid");

    assert_eq!(
        result.new_state.current_node,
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
            "triage",
            &[ActionActor::Agent, ActionActor::Attendant],
            Vec::new(),
            vec![
                action("forward", Some(ActionActor::Attendant), &[], "after"),
                action("resolver", None, &[], "other"),
            ],
        ),
        step(
            "after",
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
    let mut state = start(&ir).expect("start");

    let partial = execute_action(
        &ir,
        &state,
        "resolver",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("the unrestricted action is valid");
    assert_eq!(
        partial.new_state.current_node,
        Destination::Step {
            id: "triage".to_owned()
        },
        "the attendant has not acted yet"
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
    .expect("the attendant acts");
    assert_eq!(
        advanced.new_state.current_node,
        Destination::Step {
            id: "after".to_owned()
        },
        "the route is the one of the last executed action"
    );
}

#[test]
fn action_that_goes_for_end_and_decisive_same_with_other_actor_pending() {
    let ir = flow(vec![
        step(
            "triage",
            &[ActionActor::Agent, ActionActor::Attendant],
            Vec::new(),
            vec![
                action("take_over", Some(ActionActor::Attendant), &[], "after"),
                action_for_end("close", None),
            ],
        ),
        step(
            "after",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("ok", None)],
        ),
    ]);
    let state = start(&ir).expect("start");

    let result = execute_action(
        &ir,
        &state,
        "close",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("the action is valid");

    assert!(
        matches!(result.new_state.current_node, Destination::End { .. }),
        "the exit action leads to the end: {:?}",
        result.new_state.current_node
    );
    assert!(
        result.waiting.is_empty(),
        "there is no one to wait for after the end"
    );
    assert_eq!(
        kinds(&result),
        vec![
            RecordEventKind::ActionExecuted,
            RecordEventKind::StepCompleted,
            RecordEventKind::ExecutionCompleted,
        ],
        "without `step_entered`: the destination is the end, which completes the execution"
    );
    assert_eq!(
        result.new_state.status,
        ExecutionStatus::Completed,
        "the end completes the execution in the same pass"
    );
    assert!(!result.ends_service, "this end does not close the service");
}

#[test]
fn step_with_restricted_action_single_actor_does_not_wait_other() {
    let ir = flow(vec![
        step(
            "collect",
            &[ActionActor::Agent, ActionActor::Attendant],
            Vec::new(),
            vec![
                action("confirm", None, &[], "after"),
                action_for_end("withdraw", Some(ActionActor::Attendant)),
            ],
        ),
        step(
            "after",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("ok", None)],
        ),
    ]);
    let state = start(&ir).expect("start");

    let result = execute_action(
        &ir,
        &state,
        "confirm",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect("the action is valid");

    assert_eq!(
        result.new_state.current_node,
        Destination::Step {
            id: "after".to_owned()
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
            action("take_over", Some(ActionActor::Attendant), &[], "after"),
            action_for_end("withdraw", Some(ActionActor::Attendant)),
            action("free", None, &[], "after"),
            action("record", Some(ActionActor::Agent), &[], "after"),
            action("record_again", Some(ActionActor::Agent), &[], "after"),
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
        "collect",
        &[ActionActor::Agent],
        vec![
            field("address", FieldKind::Text, true, &[]),
            field("district", FieldKind::Text, false, &[]),
            field("period", FieldKind::Option, true, &["morning", "afternoon"]),
        ],
        Vec::new(),
    );
    let mut data = poph_flows::Data::new();
    data.insert(
        "collect".to_owned(),
        json!({ "address": "G Street", "district": "Centro" }),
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
    let state = start(&ir).expect("start");
    let entry = fields(json!({ "address": "H Street" }));

    let first_pass = execute_action(
        &ir,
        &state,
        "confirm",
        &entry,
        ActionActor::Agent,
        Some("key-1"),
        &context(),
    )
    .expect("first pass");
    assert!(!first_pass.repeated);
    assert!(!first_pass.events.is_empty());

    let second_pass = execute_action(
        &ir,
        &first_pass.new_state,
        "confirm",
        &entry,
        ActionActor::Agent,
        Some("key-1"),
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
        Some("key-2"),
        &context(),
    )
    .expect("a new key applies");
    assert!(!third.repeated);
    assert!(!third.events.is_empty());
}

#[test]
fn repeated_key_returns_who_was_missing_when_step_became_partial() {
    let ir = flow_with_two_actors();
    let state = start(&ir).expect("start");
    let first_pass = execute_action(
        &ir,
        &state,
        "record",
        &without_fields(),
        ActionActor::Agent,
        Some("triage-key"),
        &context(),
    )
    .expect("first pass");
    assert_eq!(first_pass.waiting, vec![ActionActor::Attendant]);

    let repeated = execute_action(
        &ir,
        &first_pass.new_state,
        "record",
        &without_fields(),
        ActionActor::Agent,
        Some("triage-key"),
        &context(),
    )
    .expect("repetition");

    assert!(repeated.repeated);
    assert_eq!(
        repeated.waiting,
        vec![ActionActor::Attendant],
        "the repetition returns the same outcome"
    );
    assert!(repeated.events.is_empty());
}

#[test]
fn missing_action_returns_valid_ones_and_changes_nothing() {
    let ir = flow_simple();
    let state = start(&ir).expect("start");

    let error = execute_action(
        &ir,
        &state,
        "complete",
        &fields(json!({ "address": "I Street" })),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("`complete` does not exist");

    let text = reason(&error);
    assert!(
        text.contains("`confirm`") && text.contains("`withdraw`"),
        "the message lists the valid actions: {text}"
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
            "after",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("ok", None)],
        ),
    ]);
    let state = start(&ir).expect("start");

    let error = execute_action(
        &ir,
        &state,
        "anything",
        &without_fields(),
        ActionActor::Agent,
        None,
        &context(),
    )
    .expect_err("the step has no action");
    assert!(reason(&error).contains("none (the step has no exit)"));
}

#[test]
fn already_closed_execution_refuses_action() {
    let ir = flow_simple();
    let mut state = start(&ir).expect("start");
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
    .expect_err("a completed execution does not accept an action");
    assert!(reason(&error).contains("completed"));
}

#[test]
fn execution_stopped_at_decision_settles_before_running_action() {
    let mut ir = flow_simple();
    ir.decisions = vec![poph_flows::ir::Decision {
        id: "choose_route".to_owned(),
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
    let mut state = start(&ir).expect("start");
    state.current_node = Destination::Decision {
        id: "choose_route".to_owned(),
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
    .expect("the decision is resolved and the action counts in the destination step");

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
        vec![action("ok", None, &[], "step_that_does_not_exist")],
    )]);
    let state = start(&ir).expect("start");

    let error = execute_action(
        &ir,
        &state,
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
    let state = start(&ir).expect("start");
    let entry = fields(json!({ "summary": "troca de product" }));

    let first_result = execute_action(
        &ir,
        &state,
        "record",
        &entry,
        ActionActor::Agent,
        Some("key"),
        &context(),
    )
    .expect("first");
    let second_result = execute_action(
        &ir,
        &state,
        "record",
        &entry,
        ActionActor::Agent,
        Some("key"),
        &context(),
    )
    .expect("second");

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

    let state = start(&ir).expect("start");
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
    .expect("the confirm action is valid");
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
    .expect("the ok action is valid");
    assert!(
        matches!(confirmed.new_state.current_node, Destination::End { .. }),
        "{:?}",
        confirmed.new_state.current_node
    );
}

#[test]
fn customer_data_stored_as_value_never_interpreted() {
    let ir = flow_simple();
    let state = start(&ir).expect("start");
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
    .expect("the customer text is only text");

    assert_eq!(
        result.new_state.data["collect"]["address"],
        json!(client),
        "the value comes out as it entered, without becoming code"
    );
}

#[test]
fn state_survives_json_round_trip() {
    let ir = flow_simple();
    let result = execute_action(
        &ir,
        &start(&ir).expect("start"),
        "confirm",
        &fields(json!({ "address": "K Street" })),
        ActionActor::Agent,
        Some("key"),
        &context(),
    )
    .expect("valid action");

    let json = serde_json::to_string(&result.new_state).expect("serializa");
    let returned: State = serde_json::from_str(&json).expect("reads");
    assert_eq!(returned, result.new_state);
}
