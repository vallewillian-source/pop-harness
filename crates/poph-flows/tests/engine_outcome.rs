use poph_flows::engine::{Context, Fields, abandon, entry_effects, execute_action, start};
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
            field: "collect.nothing".to_owned(),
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
        result: Some(format!("Result of {id}")),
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
        decisions,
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

fn kinds(result: &poph_flows::engine::TransitionOutcome) -> Vec<RecordEventKind> {
    result.events.iter().map(|event| event.kind).collect()
}

fn reason(error: &DomainError) -> String {
    error.to_string()
}

fn flow_with_decision(then: Destination, r#else: Destination) -> Ir {
    flow(
        vec![
            step(
                "collect",
                vec![field("mark", FieldKind::Text, false)],
                vec![action_for(
                    "ir",
                    None,
                    goes_for_decision("choose"),
                    Vec::new(),
                )],
                Vec::new(),
            ),
            step("urgent", Vec::new(), Vec::new(), Vec::new()),
            step("normal", Vec::new(), Vec::new(), Vec::new()),
        ],
        vec![decision(
            "choose",
            Rule::Equal {
                field: "collect.mark".to_owned(),
                value: "urgent".to_owned(),
            },
            then,
            r#else,
        )],
    )
}

#[test]
fn decision_goes_to_true_branch() {
    let ir = flow_with_decision(goes_for("urgent"), goes_for("normal"));
    let state = start(&ir).expect("start");
    let evaluator = RuleEvaluator::without_functions();

    let result = execute_action(
        &ir,
        &state,
        "ir",
        &fields(json!({ "mark": "urgent" })),
        ActionActor::Agent,
        Some("key-1"),
        &Context::new(&evaluator),
    )
    .expect("the action is valid");

    assert_eq!(result.new_state.current_node, goes_for("urgent"));
    assert_eq!(
        kinds(&result),
        vec![
            RecordEventKind::FieldsFilled,
            RecordEventKind::ActionExecuted,
            RecordEventKind::StepCompleted,
            RecordEventKind::DecisionResolved,
            RecordEventKind::StepEntered,
        ],
        "the decision is resolved in the same pass and the destination step is the one that enters"
    );
    assert_eq!(
        result.events[3].payload,
        json!({
            "decision": "choose",
            "result": true,
            "destination": goes_for("urgent"),
        }),
        "the event says the decision, the result and the branch"
    );
}

#[test]
fn decision_goes_to_false_branch() {
    let ir = flow_with_decision(goes_for("urgent"), goes_for("normal"));
    let state = start(&ir).expect("start");
    let evaluator = RuleEvaluator::without_functions();

    let result = execute_action(
        &ir,
        &state,
        "ir",
        &fields(json!({ "mark": "calm" })),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("the action is valid");

    assert_eq!(result.new_state.current_node, goes_for("normal"));
    assert_eq!(
        result.events[3].payload,
        json!({ "decision": "choose", "result": false, "destination": goes_for("normal") })
    );
}

#[test]
fn two_chained_decisions_arrive_at_step_in_one_pass() {
    let ir = flow(
        vec![
            step(
                "collect",
                Vec::new(),
                vec![action_for(
                    "ir",
                    None,
                    goes_for_decision("first"),
                    Vec::new(),
                )],
                Vec::new(),
            ),
            step("arrival", Vec::new(), Vec::new(), Vec::new()),
        ],
        vec![
            decision_always("first", goes_for_decision("second"), goes_for("arrival")),
            decision_always("second", goes_for("arrival"), goes_for("arrival")),
        ],
    );
    let state = start(&ir).expect("start");
    let evaluator = RuleEvaluator::without_functions();

    let result = execute_action(
        &ir,
        &state,
        "ir",
        &without_fields(),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("the action is valid");

    assert_eq!(result.new_state.current_node, goes_for("arrival"));
    let resolved: Vec<&Json> = result
        .events
        .iter()
        .filter(|event| event.kind == RecordEventKind::DecisionResolved)
        .map(|event| &event.payload)
        .collect();
    assert_eq!(
        resolved.len(),
        2,
        "both decisions become events, in order: {resolved:?}"
    );
    assert_eq!(resolved[0]["decision"], json!("first"));
    assert_eq!(resolved[1]["decision"], json!("second"));
}

#[test]
fn decision_cycle_puts_execution_in_failure() {
    let ir = flow(
        vec![step(
            "collect",
            Vec::new(),
            vec![action_for("ir", None, goes_for_decision("a"), Vec::new())],
            Vec::new(),
        )],
        vec![
            decision_always("a", goes_for_decision("b"), goes_for_decision("b")),
            decision_always("b", goes_for_decision("a"), goes_for_decision("a")),
        ],
    );
    let state = start(&ir).expect("start");
    let evaluator = RuleEvaluator::without_functions();

    let result = execute_action(
        &ir,
        &state,
        "ir",
        &without_fields(),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("the pass returns with the outcome, not as a call error");

    assert_eq!(
        result.new_state.status,
        ExecutionStatus::Failed,
        "a decision cycle puts the execution in failure"
    );
    let stored = result
        .new_state
        .reason
        .clone()
        .expect("the reason stays in the state");
    assert!(stored.contains("decision cycle"), "{stored}");
    assert!(
        stored.contains("a → b → a"),
        "the reason shows the path: {stored}"
    );
    assert_eq!(
        kinds(&result).last(),
        Some(&RecordEventKind::ExecutionFailed),
        "the last event is the failure"
    );
    assert_eq!(
        result.events.last().expect("event").payload["reason"],
        json!(stored),
        "the event carries the same reason"
    );
    assert!(result.effects.is_empty());
}

#[test]
fn ten_jumps_pass_and_eleven_crash_execution() {
    fn chain(total: usize) -> Ir {
        let mut decisions = Vec::new();
        for index in 0..total {
            let next_one = if index + 1 == total {
                goes_for("arrival")
            } else {
                goes_for_decision(&format!("d{}", index + 1))
            };
            decisions.push(decision_always(
                &format!("d{index}"),
                next_one.clone(),
                next_one,
            ));
        }
        flow(
            vec![
                step(
                    "collect",
                    Vec::new(),
                    vec![action_for("ir", None, goes_for_decision("d0"), Vec::new())],
                    Vec::new(),
                ),
                step("arrival", Vec::new(), Vec::new(), Vec::new()),
            ],
            decisions,
        )
    }

    let evaluator = RuleEvaluator::without_functions();

    let ir = chain(10);
    let state = start(&ir).expect("start");
    let ten = execute_action(
        &ir,
        &state,
        "ir",
        &without_fields(),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("ten jumps fit under the ceiling");
    assert_eq!(ten.new_state.status, ExecutionStatus::Active);
    assert_eq!(ten.new_state.current_node, goes_for("arrival"));
    assert_eq!(
        ten.events
            .iter()
            .filter(|event| event.kind == RecordEventKind::DecisionResolved)
            .count(),
        10
    );

    let ir = chain(11);
    let state = start(&ir).expect("start");
    let eleven = execute_action(
        &ir,
        &state,
        "ir",
        &without_fields(),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("the pass returns with the outcome");
    assert_eq!(eleven.new_state.status, ExecutionStatus::Failed);
    let stored = eleven.new_state.reason.clone().expect("reason");
    assert!(stored.contains("10 chained decisions"), "{stored}");
    assert!(eleven.effects.is_empty(), "the failure queues no effect");
}

#[test]
fn jump_cap_comes_from_context() {
    let ir = flow(
        vec![
            step(
                "collect",
                Vec::new(),
                vec![action_for("ir", None, goes_for_decision("d0"), Vec::new())],
                Vec::new(),
            ),
            step("arrival", Vec::new(), Vec::new(), Vec::new()),
        ],
        vec![
            decision_always("d0", goes_for_decision("d1"), goes_for_decision("d1")),
            decision_always("d1", goes_for_decision("d2"), goes_for_decision("d2")),
            decision_always("d2", goes_for_decision("d3"), goes_for_decision("d3")),
            decision_always("d3", goes_for("arrival"), goes_for("arrival")),
        ],
    );
    let state = start(&ir).expect("start");
    let evaluator = RuleEvaluator::without_functions();

    let with_cap_three = execute_action(
        &ir,
        &state,
        "ir",
        &without_fields(),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator).with_jump_limit(3),
    )
    .expect("the pass returns with the outcome");
    assert_eq!(with_cap_three.new_state.status, ExecutionStatus::Failed);

    let with_cap_four = execute_action(
        &ir,
        &state,
        "ir",
        &without_fields(),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator).with_jump_limit(4),
    )
    .expect("the pass returns with the outcome");
    assert_eq!(with_cap_four.new_state.status, ExecutionStatus::Active);
    assert_eq!(with_cap_four.new_state.current_node, goes_for("arrival"));
}

#[test]
fn decision_that_points_for_step_missing_and_ir_divergent() {
    let ir = flow_with_decision(goes_for("ghost"), goes_for("normal"));
    let state = start(&ir).expect("start");
    let evaluator = RuleEvaluator::without_functions();

    let error = execute_action(
        &ir,
        &state,
        "ir",
        &fields(json!({ "mark": "urgent" })),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect_err("the branch destination does not exist in the structure");
    assert!(
        matches!(error, DomainError::IrDivergent { .. }),
        "{error:?}"
    );
    assert!(reason(&error).contains("ghost"), "{}", reason(&error));
}

#[test]
fn rule_that_does_not_evaluate_puts_execution_in_failure() {
    let ir = flow(
        vec![
            step(
                "collect",
                Vec::new(),
                vec![action_for(
                    "ir",
                    None,
                    goes_for_decision("choose"),
                    Vec::new(),
                )],
                Vec::new(),
            ),
            step("normal", Vec::new(), Vec::new(), Vec::new()),
        ],
        vec![decision(
            "choose",
            Rule::Function {
                name: "grave".to_owned(),
            },
            goes_for("normal"),
            goes_for("normal"),
        )],
    );
    let state = start(&ir).expect("start");
    let evaluator = RuleEvaluator::without_functions();

    let result = execute_action(
        &ir,
        &state,
        "ir",
        &without_fields(),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("the pass returns with the outcome");

    assert_eq!(result.new_state.status, ExecutionStatus::Failed);
    let stored = result.new_state.reason.clone().expect("reason");
    assert!(stored.contains("invalid rule"), "{stored}");
    assert_eq!(
        result.new_state.current_node,
        goes_for_decision("choose"),
        "the execution stops at the decision it could not evaluate"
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
            "collect",
            Vec::new(),
            vec![action_for(
                "complete",
                None,
                end("completed", false),
                Vec::new(),
            )],
            Vec::new(),
        )],
        Vec::new(),
    );
    let state = start(&ir).expect("start");
    let evaluator = RuleEvaluator::without_functions();

    let result = execute_action(
        &ir,
        &state,
        "complete",
        &without_fields(),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("the action is valid");

    assert_eq!(result.new_state.status, ExecutionStatus::Completed);
    assert_eq!(
        result.new_state.result,
        Some("Result of completed".to_owned())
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
            "end": "completed",
            "result": "Result of completed",
            "closes_service": false,
        })
    );
}

#[test]
fn end_with_ends_service_asks_for_closure() {
    let ir = flow(
        vec![step(
            "collect",
            Vec::new(),
            vec![action_for(
                "complete",
                None,
                end("completed", true),
                Vec::new(),
            )],
            Vec::new(),
        )],
        Vec::new(),
    );
    let state = start(&ir).expect("start");
    let evaluator = RuleEvaluator::without_functions();

    let result = execute_action(
        &ir,
        &state,
        "complete",
        &without_fields(),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("the action is valid");

    assert_eq!(result.new_state.status, ExecutionStatus::Completed);
    assert!(
        result.ends_service,
        "the end asks for the closing; the caller is who closes"
    );
    assert_eq!(
        result.events.last().expect("event").payload["closes_service"],
        json!(true)
    );
}

#[test]
fn decision_leading_to_end_also_concludes() {
    let ir = flow_with_decision(end("completed", true), goes_for("normal"));
    let state = start(&ir).expect("start");
    let evaluator = RuleEvaluator::without_functions();

    let result = execute_action(
        &ir,
        &state,
        "ir",
        &fields(json!({ "mark": "urgent" })),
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
                "collect",
                vec![field("address", FieldKind::Text, true)],
                vec![action_for(
                    "confirm",
                    None,
                    goes_for("confirmation"),
                    vec![
                        Effect::MessageToCustomer {
                            text: "Order for {collect.address}, from contact {client.peer}"
                                .to_owned(),
                        },
                        Effect::NotifyWhatsApp {
                            to: "5521999990000".to_owned(),
                            message: "Case {case.id}: {collect.address}".to_owned(),
                        },
                        Effect::Forward {
                            department: "Logistics".to_owned(),
                        },
                    ],
                )],
                Vec::new(),
            ),
            step(
                "confirmation",
                Vec::new(),
                Vec::new(),
                vec![Effect::MessageToCustomer {
                    text: "Confirming the order.".to_owned(),
                }],
            ),
        ],
        Vec::new(),
    )
}

#[test]
fn effects_come_in_ir_order_with_resolved_text() {
    let ir = flow_with_effects();
    let state = start(&ir).expect("start");
    let evaluator = RuleEvaluator::without_functions();
    let context = Context::new(&evaluator)
        .with_case("case-1")
        .with_client("5521900000000");

    let result = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "address": "10 Flowers Street" })),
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
            "action:collect.confirm/0",
            "action:collect.confirm/1",
            "action:collect.confirm/2",
            "step:confirmation/0",
        ],
        "the order is the declared one, and the key says the node and the position"
    );
    assert_eq!(
        result.effects[0].effect,
        Effect::MessageToCustomer {
            text: "Order for 10 Flowers Street, from contact 5521900000000".to_owned()
        }
    );
    assert_eq!(
        result.effects[1].effect,
        Effect::NotifyWhatsApp {
            to: "5521999990000".to_owned(),
            message: "Case case-1: 10 Flowers Street".to_owned()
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
            .filter(|event| event.kind == RecordEventKind::EffectCreated)
            .count(),
        4,
        "each effect enters the queue with its event"
    );
}

#[test]
fn effect_key_stable_for_same_input() {
    let ir = flow_with_effects();
    let state = start(&ir).expect("start");
    let evaluator = RuleEvaluator::without_functions();
    let context = Context::new(&evaluator).with_case("case-1");
    let entry = fields(json!({ "address": "A Street" }));

    let first_result = execute_action(
        &ir,
        &state,
        "confirm",
        &entry,
        ActionActor::Agent,
        None,
        &context,
    )
    .expect("first");
    let second_result = execute_action(
        &ir,
        &state,
        "confirm",
        &entry,
        ActionActor::Agent,
        None,
        &context,
    )
    .expect("second");

    assert_eq!(
        first_result.effects, second_result.effects,
        "same entry, same keys"
    );
}

#[test]
fn effect_variable_that_does_not_exist_becomes_empty_text() {
    let ir = flow(
        vec![step(
            "collect",
            Vec::new(),
            vec![action_for(
                "confirm",
                None,
                end("completed", false),
                vec![Effect::MessageToCustomer {
                    text: "Order for {collect.address}.".to_owned(),
                }],
            )],
            Vec::new(),
        )],
        Vec::new(),
    );
    let state = start(&ir).expect("start");
    let evaluator = RuleEvaluator::without_functions();

    let result = execute_action(
        &ir,
        &state,
        "confirm",
        &without_fields(),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("the action is valid");

    assert_eq!(
        result.effects[0].effect,
        Effect::MessageToCustomer {
            text: "Order for .".to_owned()
        },
        "a missing variable comes out empty (FLX59 warns on publication)"
    );
}

#[test]
fn customer_data_enters_as_value_in_effect_text() {
    let ir = flow(
        vec![step(
            "collect",
            vec![field("address", FieldKind::Text, true)],
            vec![action_for(
                "confirm",
                None,
                end("completed", false),
                vec![Effect::MessageToCustomer {
                    text: "Order: {collect.address}".to_owned(),
                }],
            )],
            Vec::new(),
        )],
        Vec::new(),
    );
    let state = start(&ir).expect("start");
    let evaluator = RuleEvaluator::without_functions();

    let result = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "address": "  A Street  " })),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("the action is valid");

    assert_eq!(
        result.effects[0].effect,
        Effect::MessageToCustomer {
            text: "Order: A Street".to_owned()
        },
        "the canonical text of the field enters as the value"
    );
}

#[test]
fn entry_effects_of_first_step_come_from_public_function() {
    let ir = flow(
        vec![step(
            "opening",
            Vec::new(),
            Vec::new(),
            vec![Effect::NotifyWhatsApp {
                to: "5521999990000".to_owned(),
                message: "Service {case.id} started".to_owned(),
            }],
        )],
        Vec::new(),
    );
    let state = start(&ir).expect("start");
    let evaluator = RuleEvaluator::without_functions();
    let context = Context::new(&evaluator).with_case("case-9");
    let data: Data = state.data.clone();

    let effects = entry_effects(&ir, "opening", &data, &context).expect("the step exists");
    assert_eq!(effects.len(), 1);
    assert_eq!(effects[0].key, "step:opening/0");
    assert_eq!(
        effects[0].effect,
        Effect::NotifyWhatsApp {
            to: "5521999990000".to_owned(),
            message: "Service case-9 started".to_owned()
        }
    );

    let error = entry_effects(&ir, "ghost", &data, &context).expect_err("the step does not exist");
    assert!(
        matches!(error, DomainError::IrDivergent { .. }),
        "{error:?}"
    );
}

#[test]
fn step_with_entry_effect_becomes_effect_on_advance() {
    let ir = flow_with_effects();
    let state = start(&ir).expect("start");
    let evaluator = RuleEvaluator::without_functions();

    let result = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "address": "B Street" })),
        ActionActor::Agent,
        None,
        &Context::new(&evaluator),
    )
    .expect("the action is valid");

    assert_eq!(result.new_state.current_node, goes_for("confirmation"));
    assert_eq!(
        result.effects.last().expect("effect").key,
        "step:confirmation/0"
    );
    assert_eq!(
        result.events.last().expect("event").kind,
        RecordEventKind::EffectCreated,
        "the effect of the new step is the last event of the pass"
    );
}

#[test]
fn abandonment_marks_execution_and_produces_no_effect() {
    let ir = flow_with_effects();
    let state = start(&ir).expect("start");

    let result = abandon(
        &state,
        "  the customer asked to stop  ",
        ActionActor::Agent,
        None,
    )
    .expect("the execution is active");

    assert_eq!(result.new_state.status, ExecutionStatus::Abandoned);
    assert_eq!(
        result.new_state.reason,
        Some("the customer asked to stop".to_owned()),
        "the reason is recorded without the surrounding spaces"
    );
    assert!(
        result.effects.is_empty(),
        "abandonment does not trigger an effect"
    );
    assert!(result.waiting.is_empty());
    assert!(!result.ends_service);
    assert_eq!(kinds(&result), vec![RecordEventKind::ExecutionAbandoned]);
    assert_eq!(
        result.events[0].payload,
        json!({ "reason": "the customer asked to stop", "no": "collect" })
    );
}

#[test]
fn abandonment_without_reason_refused_and_closed_execution_is_not_abandoned_again() {
    let ir = flow_with_effects();
    let state = start(&ir).expect("start");

    let error = abandon(&state, "   ", ActionActor::Agent, None).expect_err("reason empty");
    assert!(matches!(error, DomainError::Validation { .. }), "{error:?}");

    let abandoned = abandon(&state, "desistiu", ActionActor::Attendant, None)
        .expect("abandons")
        .new_state;
    let error = abandon(&abandoned, "again", ActionActor::Agent, None)
        .expect_err("it is already abandoned");
    assert!(matches!(error, DomainError::Conflict { .. }), "{error:?}");
}

#[test]
fn repeating_key_duplicates_neither_event_nor_effect() {
    let ir = flow_with_effects();
    let state = start(&ir).expect("start");
    let evaluator = RuleEvaluator::without_functions();
    let context = Context::new(&evaluator).with_case("case-1");
    let entry = fields(json!({ "address": "C Street" }));

    let first_result = execute_action(
        &ir,
        &state,
        "confirm",
        &entry,
        ActionActor::Agent,
        Some("key-1"),
        &context,
    )
    .expect("first");

    let second_result = execute_action(
        &ir,
        &first_result.new_state,
        "confirm",
        &entry,
        ActionActor::Agent,
        Some("key-1"),
        &context,
    )
    .expect("repeated");

    assert!(second_result.repeated);
    assert!(
        second_result.events.is_empty(),
        "repeating does not record an event"
    );
    assert!(
        second_result.effects.is_empty(),
        "repeating does not queue an effect"
    );
    assert!(
        !second_result.ends_service,
        "repeating does not ask for a closing"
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
    let state = start(&ir).expect("start");
    let evaluator = RuleEvaluator::without_functions();
    let context = Context::new(&evaluator)
        .with_case("case-1")
        .with_client("5521900000000");
    let entry = fields(json!({ "address": "D Street" }));

    let first_result = execute_action(
        &ir,
        &state,
        "confirm",
        &entry,
        ActionActor::Agent,
        Some("key"),
        &context,
    )
    .expect("first");
    let second_result = execute_action(
        &ir,
        &state,
        "confirm",
        &entry,
        ActionActor::Agent,
        Some("key"),
        &context,
    )
    .expect("second");

    assert_eq!(first_result, second_result);
    assert!(first_result.ends_service == second_result.ends_service);
}

fn flow_with_calendar_effects() -> Ir {
    flow(
        vec![
            step(
                "collect",
                vec![
                    field("data", FieldKind::Text, true),
                    field("end", FieldKind::Text, false),
                    field("address", FieldKind::Text, false),
                    field("executor", FieldKind::Text, false),
                ],
                vec![action_for(
                    "confirm",
                    None,
                    goes_for("visit_end"),
                    vec![Effect::SyncCalendar {
                        operation: "create".to_owned(),
                        start: Some("{collect.data}".to_owned()),
                        end: Some("{collect.end}".to_owned()),
                        title: Some("Visit {case.id}".to_owned()),
                        location: Some("{collect.address}".to_owned()),
                        executor: Some("{collect.executor}".to_owned()),
                    }],
                )],
                Vec::new(),
            ),
            step(
                "visit_end",
                Vec::new(),
                Vec::new(),
                vec![Effect::SyncCalendar {
                    operation: "update".to_owned(),
                    start: Some("{collect.data}".to_owned()),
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
    let state = start(&ir).expect("start");
    let evaluator = RuleEvaluator::without_functions();
    let context = Context::new(&evaluator)
        .with_case("case-42")
        .with_client("5521900000000");

    let result = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({
            "data": "2027-01-10T18:00:00-03:00",
            "end": "2027-01-10T19:00:00-03:00",
            "address": "10 Flowers Street",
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
            ("action:collect.confirm/0", "sync_calendar"),
            ("step:visit_end/0", "sync_calendar"),
        ]
    );
    assert_eq!(
        result.effects[0].effect,
        Effect::SyncCalendar {
            operation: "create".to_owned(),
            start: Some("2027-01-10T18:00:00-03:00".to_owned()),
            end: Some("2027-01-10T19:00:00-03:00".to_owned()),
            title: Some("Visit case-42".to_owned()),
            location: Some("10 Flowers Street".to_owned()),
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
    let json = serde_json::to_value(&result.effects[1].effect).expect("effect JSON");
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
            .filter(|event| event.kind == RecordEventKind::EffectCreated)
            .count(),
        2,
        "each effect enters the queue with its event"
    );
}
