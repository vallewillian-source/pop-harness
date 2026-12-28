use std::sync::OnceLock;

use poph_flows::engine::{Context, Fields, entry_effects, execute_action, required_actors, start};
use poph_flows::ir::{
    Action, Decision, Destination, Effect, End, Field, Flow, Ir, Rule, Step, Trigger,
};
use poph_flows::rules::{Data, RuleEvaluator};
use poph_types::{ActionActor, ExecutionStatus, FieldKind, RecordEventKind};
use serde_json::{Value as Json, json};

fn context() -> Context<'static> {
    static EVALUATOR: OnceLock<RuleEvaluator> = OnceLock::new();
    Context::new(EVALUATOR.get_or_init(RuleEvaluator::without_functions))
}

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

fn field_option(id: &str, options: &[&str]) -> Field {
    Field {
        id: id.to_owned(),
        label: id.to_uppercase(),
        kind: FieldKind::Option,
        required: true,
        options: options.iter().map(|option| (*option).to_owned()).collect(),
        help: None,
    }
}

fn action(id: &str, actor: Option<ActionActor>, requires: &[&str], target: Destination) -> Action {
    Action {
        id: id.to_owned(),
        label: id.to_uppercase(),
        requires: requires.iter().map(|name| (*name).to_owned()).collect(),
        actor,
        goes_to: target,
        effects: Vec::new(),
    }
}

fn action_for_step(
    id: &str,
    actor: Option<ActionActor>,
    requires: &[&str],
    goes_for: &str,
) -> Action {
    action(
        id,
        actor,
        requires,
        Destination::Step {
            id: goes_for.to_owned(),
        },
    )
}

fn action_for_end(
    id: &str,
    actor: Option<ActionActor>,
    result: &str,
    closes_service: bool,
) -> Action {
    action(
        id,
        actor,
        &[],
        Destination::End {
            id: "completed".to_owned(),
            result: Some(result.to_owned()),
            ends_service: closes_service,
        },
    )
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

fn step_with_entry(
    id: &str,
    actors: &[ActionActor],
    fields: Vec<Field>,
    actions: Vec<Action>,
    enter: Vec<Effect>,
) -> Step {
    Step {
        on_enter: enter,
        ..step(id, actors, fields, actions)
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

fn goes_for(id: &str) -> Destination {
    Destination::Step { id: id.to_owned() }
}

fn flow(beginning: &str, steps: Vec<Step>, decisions: Vec<Decision>) -> Ir {
    Ir {
        schema_version: poph_flows::ir::SCHEMA_VERSION,
        flow: Flow {
            id: "test_parity".to_owned(),
            name: "Parity test".to_owned(),
            description: None,
        },
        trigger: Trigger {
            when: "the customer asks for a quote".to_owned(),
            not_when: None,
            examples: vec!["I want a quote".to_owned()],
        },
        start: beginning.to_owned(),
        steps,
        decisions,
        components: Vec::new(),
        ends: vec![
            End {
                id: "completed".to_owned(),
                result: Some("Completed".to_owned()),
                ends_service: false,
            },
            End {
                id: "closed".to_owned(),
                result: Some("Service closed".to_owned()),
                ends_service: true,
            },
        ],
        defs: Vec::new(),
    }
}

fn fields(value: Json) -> Fields {
    value
        .as_object()
        .expect("the case supplies a fields object")
        .clone()
}

fn without_fields() -> Fields {
    Fields::new()
}

fn data(value: Json) -> Data {
    value
        .as_object()
        .expect("the case supplies a data object")
        .clone()
}

fn kinds(result: &poph_flows::engine::TransitionOutcome) -> Vec<RecordEventKind> {
    result.events.iter().map(|event| event.kind).collect()
}

fn flow_two_actors() -> Ir {
    flow(
        "execution",
        vec![
            step(
                "execution",
                &[ActionActor::Agent, ActionActor::Attendant],
                Vec::new(),
                vec![
                    action_for_step("agent_completes", Some(ActionActor::Agent), &[], "after"),
                    action_for_step(
                        "attendant_approves",
                        Some(ActionActor::Attendant),
                        &[],
                        "after",
                    ),
                ],
            ),
            step(
                "after",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end(
                    "close",
                    Some(ActionActor::Agent),
                    "Done",
                    false,
                )],
            ),
        ],
        Vec::new(),
    )
}

#[test]
fn auto_advances_when_only_required_actor_is_who_acted() {
    let ir = flow(
        "opening",
        vec![
            step(
                "opening",
                &[ActionActor::Agent],
                vec![field("report", FieldKind::Text, true)],
                vec![action_for_step("record_report", None, &["report"], "quote")],
            ),
            step(
                "quote",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("close", None, "Done", false)],
            ),
        ],
        Vec::new(),
    );
    let state = start(&ir).expect("the execution starts");

    let result = execute_action(
        &ir,
        &state,
        "record_report",
        &fields(json!({ "report": "Burnt shower" })),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("the action is accepted");

    assert_eq!(result.new_state.current_node, goes_for("quote"));
    assert_eq!(result.new_state.status, ExecutionStatus::Active);
    assert_eq!(
        result.new_state.data["opening"]["report"],
        json!("Burnt shower")
    );
    assert!(
        result.waiting.is_empty(),
        "whoever acts alone leaves nobody pending"
    );
    assert!(kinds(&result).contains(&RecordEventKind::StepEntered));
}

#[test]
fn auto_stays_partial_when_other_restricted_actor_missing() {
    let ir = flow_two_actors();
    let state = start(&ir).expect("the execution starts");

    let result = execute_action(
        &ir,
        &state,
        "attendant_approves",
        &without_fields(),
        ActionActor::Attendant,
        Some("k1"),
        &context(),
    )
    .expect("the action is accepted");

    assert_eq!(result.new_state.current_node, goes_for("execution"));
    assert_eq!(result.new_state.status, ExecutionStatus::Active);
    assert_eq!(
        result.new_state.actors_who_acted,
        vec![ActionActor::Attendant]
    );
    assert_eq!(
        result.waiting,
        vec![ActionActor::Agent],
        "Python returns `waiting_on == [agent]`"
    );
    assert_eq!(kinds(&result), vec![RecordEventKind::ActionExecuted]);
    assert_eq!(
        required_actors(ir.steps.first().expect("there is a step")),
        vec![ActionActor::Agent, ActionActor::Attendant]
    );
}

#[test]
fn auto_advances_when_second_actor_restricted_acts() {
    let ir = flow_two_actors();
    let state = start(&ir).expect("the execution starts");
    let partial = execute_action(
        &ir,
        &state,
        "attendant_approves",
        &without_fields(),
        ActionActor::Attendant,
        Some("k1"),
        &context(),
    )
    .expect("the first action is accepted");

    let result = execute_action(
        &ir,
        &partial.new_state,
        "agent_completes",
        &without_fields(),
        ActionActor::Agent,
        Some("k2"),
        &context(),
    )
    .expect("the second action is accepted");

    assert_eq!(result.new_state.current_node, goes_for("after"));
    assert!(result.waiting.is_empty());
    assert_eq!(result.new_state.actors_who_acted, Vec::new());
    assert_eq!(kinds(&result)[0], RecordEventKind::ActionExecuted);
    assert!(kinds(&result).contains(&RecordEventKind::StepCompleted));
}

#[test]
fn auto_both_actors_arrive_same_target_in_any_order() {
    let ir = flow_two_actors();
    let state = start(&ir).expect("the execution starts");

    let agent_first = execute_action(
        &ir,
        &state,
        "agent_completes",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("the agent action is accepted");
    assert_eq!(agent_first.waiting, vec![ActionActor::Attendant]);
    let after = execute_action(
        &ir,
        &agent_first.new_state,
        "attendant_approves",
        &without_fields(),
        ActionActor::Attendant,
        Some("k2"),
        &context(),
    )
    .expect("the attendant action is accepted");
    assert_eq!(after.new_state.current_node, goes_for("after"));

    let attendant_first = execute_action(
        &ir,
        &state,
        "attendant_approves",
        &without_fields(),
        ActionActor::Attendant,
        Some("k1"),
        &context(),
    )
    .expect("the attendant action is accepted");
    assert_eq!(attendant_first.waiting, vec![ActionActor::Agent]);
    let after = execute_action(
        &ir,
        &attendant_first.new_state,
        "agent_completes",
        &without_fields(),
        ActionActor::Agent,
        Some("k2"),
        &context(),
    )
    .expect("the agent action is accepted");
    assert_eq!(after.new_state.current_node, goes_for("after"));
}

#[test]
fn auto_actor_without_own_action_does_not_lock_step() {
    let ir = flow(
        "opening",
        vec![
            step(
                "opening",
                &[ActionActor::Agent, ActionActor::Attendant],
                Vec::new(),
                vec![action_for_step(
                    "report",
                    Some(ActionActor::Agent),
                    &[],
                    "agendamento",
                )],
            ),
            step(
                "agendamento",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("close", None, "Done", false)],
            ),
        ],
        Vec::new(),
    );
    let state = start(&ir).expect("the execution starts");

    let result = execute_action(
        &ir,
        &state,
        "report",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("the action is accepted");

    assert_eq!(result.new_state.current_node, goes_for("agendamento"));
    assert!(result.waiting.is_empty());
}

#[test]
fn auto_action_leading_to_end_is_decisive_with_other_actor_pending() {
    let ir = flow(
        "quote",
        vec![
            step(
                "quote",
                &[ActionActor::Agent, ActionActor::Attendant],
                Vec::new(),
                vec![
                    action_for_end("cancel", Some(ActionActor::Agent), "Cancelled", false),
                    action_for_step("approve", Some(ActionActor::Attendant), &[], "closing"),
                ],
            ),
            step(
                "closing",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("close", None, "Done", false)],
            ),
        ],
        Vec::new(),
    );
    let state = start(&ir).expect("the execution starts");

    let result = execute_action(
        &ir,
        &state,
        "cancel",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("the action is accepted");

    assert_eq!(result.new_state.status, ExecutionStatus::Completed);
    assert_eq!(result.new_state.result.as_deref(), Some("Cancelled"));
    assert_eq!(
        kinds(&result).last(),
        Some(&RecordEventKind::ExecutionCompleted)
    );
    assert!(result.waiting.is_empty());
}

#[test]
fn action_restricted_attendant_refused_for_agent() {
    let ir = flow(
        "validation",
        vec![
            step(
                "validation",
                &[ActionActor::Agent, ActionActor::Attendant],
                Vec::new(),
                vec![
                    action_for_step("validate", Some(ActionActor::Attendant), &[], "after"),
                    action_for_end("close", None, "Done", false),
                ],
            ),
            step(
                "after",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("close", None, "Done", false)],
            ),
        ],
        Vec::new(),
    );
    let state = start(&ir).expect("the execution starts");

    let error = execute_action(
        &ir,
        &state,
        "validate",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect_err("the agent does not execute the attendant action");

    assert_eq!(error.api_code(), "invalid_action");
    assert!(
        error
            .to_string()
            .contains("restricted to actor `attendant`"),
        "{error}"
    );
}

#[test]
fn actor_outside_actors_step_and_refused() {
    let ir = flow(
        "human_service",
        vec![step(
            "human_service",
            &[ActionActor::Attendant],
            Vec::new(),
            vec![action_for_end("close", None, "Done", false)],
        )],
        Vec::new(),
    );
    let state = start(&ir).expect("the execution starts");

    let error = execute_action(
        &ir,
        &state,
        "close",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect_err("the agent does not act in this step");

    assert_eq!(error.api_code(), "invalid_action");
    assert!(
        error
            .to_string()
            .contains("does not act in step `human_service`"),
        "{error}"
    );
}

#[test]
fn missing_action_returns_valid_ones_and_changes_nothing() {
    let ir = flow(
        "quote",
        vec![
            step(
                "quote",
                &[ActionActor::Agent],
                Vec::new(),
                vec![
                    action_for_step("send_quote", None, &[], "closing"),
                    action_for_end("cancel", None, "Cancelled", false),
                ],
            ),
            step(
                "closing",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("close", None, "Done", false)],
            ),
        ],
        Vec::new(),
    );
    let state = start(&ir).expect("the execution starts");

    let error = execute_action(
        &ir,
        &state,
        "approve",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect_err("the action does not exist in the step");

    let message = error.to_string();
    assert_eq!(error.api_code(), "invalid_action");
    assert!(message.contains("`send_quote`"), "{message}");
    assert!(message.contains("`cancel`"), "{message}");
    assert!(state.data.is_empty());
    assert!(state.keys.is_empty());
    assert_eq!(state.current_node, goes_for("quote"));
}

#[test]
fn closed_execution_does_not_accept_action() {
    let ir = flow(
        "collect",
        vec![step(
            "collect",
            &[ActionActor::Agent],
            Vec::new(),
            vec![
                action_for_end("complete", None, "Done", false),
                action_for_step("go_back", None, &[], "collect"),
            ],
        )],
        Vec::new(),
    );
    let state = start(&ir).expect("the execution starts");
    let finished = execute_action(
        &ir,
        &state,
        "complete",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("the action is accepted");
    assert_eq!(finished.new_state.status, ExecutionStatus::Completed);

    let error = execute_action(
        &ir,
        &finished.new_state,
        "go_back",
        &without_fields(),
        ActionActor::Agent,
        Some("k2"),
        &context(),
    )
    .expect_err("a completed execution does not accept an action");

    assert_eq!(error.api_code(), "invalid_action");
    assert!(
        error.to_string().contains("does not accept an action"),
        "{error}"
    );
}

#[test]
fn no_state_closing_pending() {
    let error = ExecutionStatus::from_text("closing_pending")
        .expect_err("`closing_pending` is not an execution situation in the Harness");

    assert_eq!(error.api_code(), "validation_error");
    assert!(
        error
            .to_string()
            .contains("accepted: active, completed, abandoned, failed"),
        "{error}"
    );
    for situation in ["active", "completed", "abandoned", "failed"] {
        assert!(
            ExecutionStatus::from_text(situation).is_ok(),
            "`{situation}` is a valid situation"
        );
    }
}

#[test]
fn conditional_with_operators_pop_atende_chooses_branch() {
    let evaluator = RuleEvaluator::without_functions();
    let execution = data(json!({
        "quote": {
            "kind": "plumbing",
            "value": 800,
            "confirmed": true,
            "active": false,
            "services": "water and gas",
            "a": 10,
            "b": 20,
        }
    }));

    let cases: Vec<(&str, Rule, bool)> = vec![
        (
            "`kind == \"hidraulica\"`",
            Rule::Equal {
                field: "quote.kind".to_owned(),
                value: "plumbing".to_owned(),
            },
            true,
        ),
        (
            "`kind == \"eletrica\"`",
            Rule::Equal {
                field: "quote.kind".to_owned(),
                value: "electrical".to_owned(),
            },
            false,
        ),
        (
            "`value > 500`",
            Rule::Greater {
                field: "quote.value".to_owned(),
                value: "500".to_owned(),
            },
            true,
        ),
        (
            "`value > 1000`",
            Rule::Greater {
                field: "quote.value".to_owned(),
                value: "1000".to_owned(),
            },
            false,
        ),
        (
            "`value >= 800`, built as `not_(less(...))`",
            Rule::Not {
                args: vec![Rule::Less {
                    field: "quote.value".to_owned(),
                    value: "800".to_owned(),
                }],
            },
            true,
        ),
        (
            "`confirmed == true`",
            Rule::Equal {
                field: "quote.confirmed".to_owned(),
                value: "true".to_owned(),
            },
            true,
        ),
        (
            "`a > 5 and b > 15`",
            Rule::AllOf {
                args: vec![
                    Rule::Greater {
                        field: "quote.a".to_owned(),
                        value: "5".to_owned(),
                    },
                    Rule::Greater {
                        field: "quote.b".to_owned(),
                        value: "15".to_owned(),
                    },
                ],
            },
            true,
        ),
        (
            "`a > 15 and b > 5`",
            Rule::AllOf {
                args: vec![
                    Rule::Greater {
                        field: "quote.a".to_owned(),
                        value: "15".to_owned(),
                    },
                    Rule::Greater {
                        field: "quote.b".to_owned(),
                        value: "5".to_owned(),
                    },
                ],
            },
            false,
        ),
        (
            "`a > 15 or b > 15`",
            Rule::AnyOf {
                args: vec![
                    Rule::Greater {
                        field: "quote.a".to_owned(),
                        value: "15".to_owned(),
                    },
                    Rule::Greater {
                        field: "quote.b".to_owned(),
                        value: "15".to_owned(),
                    },
                ],
            },
            true,
        ),
        (
            "`not active`",
            Rule::Not {
                args: vec![Rule::Equal {
                    field: "quote.active".to_owned(),
                    value: "true".to_owned(),
                }],
            },
            true,
        ),
        (
            "`\"water\" in services`",
            Rule::Contains {
                field: "quote.services".to_owned(),
                value: "water".to_owned(),
            },
            true,
        ),
        (
            "`\"electrical\" in services`",
            Rule::Contains {
                field: "quote.services".to_owned(),
                value: "electrical".to_owned(),
            },
            false,
        ),
    ];

    for (name, rule, expected_json) in cases {
        let obtained = evaluator
            .evaluate(&rule, &execution)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(obtained, expected_json, "{name}");
    }
}

#[test]
fn two_conditionals_chained_choose_step_final() {
    let ir = flow(
        "triage",
        vec![
            step(
                "triage",
                &[ActionActor::Agent],
                vec![
                    field_option("kind", &["plumbing", "electrical"]),
                    field("value", FieldKind::Number, true),
                ],
                vec![action(
                    "next",
                    None,
                    &["kind", "value"],
                    Destination::Decision {
                        id: "kind_define".to_owned(),
                    },
                )],
            ),
            step(
                "caro",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("close", None, "Caro", false)],
            ),
            step(
                "barato",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("close", None, "Barato", false)],
            ),
        ],
        vec![
            decision(
                "kind_define",
                Rule::Equal {
                    field: "triage.kind".to_owned(),
                    value: "plumbing".to_owned(),
                },
                Destination::Decision {
                    id: "value_define".to_owned(),
                },
                goes_for("barato"),
            ),
            decision(
                "value_define",
                Rule::Greater {
                    field: "triage.value".to_owned(),
                    value: "500".to_owned(),
                },
                goes_for("caro"),
                goes_for("barato"),
            ),
        ],
    );
    let state = start(&ir).expect("the execution starts");

    let result = execute_action(
        &ir,
        &state,
        "next",
        &fields(json!({ "kind": "plumbing", "value": 800 })),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("the action is accepted");

    assert_eq!(result.new_state.current_node, goes_for("caro"));
    let resolvidas: Vec<&poph_flows::engine::Event> = result
        .events
        .iter()
        .filter(|event| event.kind == RecordEventKind::DecisionResolved)
        .collect();
    assert_eq!(resolvidas.len(), 2, "two decisions in a single pass");
    assert_eq!(resolvidas[0].payload["decision"], json!("kind_define"));
    assert_eq!(resolvidas[1].payload["decision"], json!("value_define"));
}

const SCRIPT_WITH_DEF: &str = r#"
flow(
    id = "test_parity_def",
    name = "Parity test with def",
    start = "triage",
    trigger = trigger(
        when = "the customer reports a problem",
        not_when = "the customer wants to talk to a person",
        examples = ["the shower stopped"],
    ),
)

step(
    id = "triage",
    name = "Triage",
    fields = [field("report", "Report", required = True)],
    actions = [action("next", "Next", requires = ["report"], goes_to = end("ready"))],
)

end("ready", result = "Recorded")

def serious(data):
    summary = data.get("triage", {}).get("report", "").lower()
    return "stopped" in summary
"#;

#[test]
fn conditional_with_def_chooses_branch() {
    let load = poph_flows::compiler::Limits {
        load_deadline: std::time::Duration::from_secs(60),
        ..poph_flows::compiler::Limits::default()
    };
    let evaluator = RuleEvaluator::new_with(SCRIPT_WITH_DEF, &load, Default::default())
        .expect("the support script loads");
    let ir = flow(
        "triage",
        vec![
            step(
                "triage",
                &[ActionActor::Agent],
                vec![field("report", FieldKind::Text, true)],
                vec![action(
                    "next",
                    None,
                    &["report"],
                    Destination::Decision {
                        id: "serious_or_simple".to_owned(),
                    },
                )],
            ),
            step(
                "serious",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("close", None, "Grave", false)],
            ),
            step(
                "simple",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("close", None, "Simple", false)],
            ),
        ],
        vec![decision(
            "serious_or_simple",
            Rule::Function {
                name: "serious".to_owned(),
            },
            goes_for("serious"),
            goes_for("simple"),
        )],
    );
    let context = Context::new(&evaluator);
    let state = start(&ir).expect("the execution starts");

    let case_severe = execute_action(
        &ir,
        &state,
        "next",
        &fields(json!({ "report": "The shower stopped heating" })),
        ActionActor::Agent,
        Some("k1"),
        &context,
    )
    .expect("the action is accepted");
    assert_eq!(case_severe.new_state.current_node, goes_for("serious"));

    let case_simple = execute_action(
        &ir,
        &state,
        "next",
        &fields(json!({ "report": "I want to replace the kitchen tap" })),
        ActionActor::Agent,
        Some("k2"),
        &context,
    )
    .expect("the action is accepted");
    assert_eq!(case_simple.new_state.current_node, goes_for("simple"));
}

#[test]
fn conditional_to_missing_step_fails_closed() {
    let ir = flow(
        "triage",
        vec![step(
            "triage",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action(
                "next",
                None,
                &[],
                Destination::Decision {
                    id: "branch".to_owned(),
                },
            )],
        )],
        vec![decision(
            "branch",
            Rule::Empty {
                field: "triage.nothing".to_owned(),
            },
            goes_for("ghost"),
            goes_for("triage"),
        )],
    );
    let state = start(&ir).expect("the execution starts");

    let error = execute_action(
        &ir,
        &state,
        "next",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect_err("a missing destination is an IR divergence");

    assert_eq!(error.api_code(), "ir_divergent");
    assert!(error.to_string().contains("`ghost`"), "{error}");
}

#[test]
fn field_required_missing_returns_list() {
    let ir = flow(
        "opening",
        vec![
            step(
                "opening",
                &[ActionActor::Agent],
                vec![
                    field("value", FieldKind::Number, true),
                    field("description", FieldKind::Text, true),
                ],
                vec![action_for_step(
                    "send_quote",
                    None,
                    &["value", "description"],
                    "closing",
                )],
            ),
            step(
                "closing",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("close", None, "Done", false)],
            ),
        ],
        Vec::new(),
    );
    let state = start(&ir).expect("the execution starts");

    let error = execute_action(
        &ir,
        &state,
        "send_quote",
        &fields(json!({ "value": 1000.0 })),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect_err("the required field is missing");

    assert_eq!(error.api_code(), "invalid_fields");
    let message = error.to_string();
    assert!(message.contains("`description`"), "{message}");
    assert!(message.contains("has not been filled yet"), "{message}");
}

#[test]
fn field_text_refusal_number() {
    let ir = flow(
        "opening",
        vec![step(
            "opening",
            &[ActionActor::Agent],
            vec![field("report", FieldKind::Text, true)],
            vec![action_for_end("record", None, "Done", false)],
        )],
        Vec::new(),
    );
    let state = start(&ir).expect("the execution starts");

    let accepted = execute_action(
        &ir,
        &state,
        "record",
        &fields(json!({ "report": "  short text  " })),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("text is accepted");
    assert_eq!(
        accepted.new_state.data["opening"]["report"],
        json!("short text"),
        "the text is recorded without the surrounding spaces"
    );

    let error = execute_action(
        &ir,
        &state,
        "record",
        &fields(json!({ "report": 42 })),
        ActionActor::Agent,
        Some("k2"),
        &context(),
    )
    .expect_err("a number is not text");

    assert_eq!(error.api_code(), "invalid_fields");
    assert!(error.to_string().contains("expected text"), "{error}");
}

#[test]
fn field_number_refusal_text() {
    let ir = flow(
        "quote",
        vec![step(
            "quote",
            &[ActionActor::Agent],
            vec![field("value", FieldKind::Number, true)],
            vec![action_for_end("send", None, "Sent", false)],
        )],
        Vec::new(),
    );
    let state = start(&ir).expect("the execution starts");

    let accepted = execute_action(
        &ir,
        &state,
        "send",
        &fields(json!({ "value": 1000.0 })),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("a number is accepted");
    assert_eq!(accepted.new_state.data["quote"]["value"], json!(1000.0));

    let error = execute_action(
        &ir,
        &state,
        "send",
        &fields(json!({ "value": "mil" })),
        ActionActor::Agent,
        Some("k2"),
        &context(),
    )
    .expect_err("text is not a number");

    assert_eq!(error.api_code(), "invalid_fields");
    assert!(error.to_string().contains("expected a number"), "{error}");
}

#[test]
fn field_option_refusal_value_outside_list() {
    let ir = flow(
        "triage",
        vec![step(
            "triage",
            &[ActionActor::Agent],
            vec![field_option("period", &["manha", "afternoon"])],
            vec![action_for_end("schedule", None, "Scheduled", false)],
        )],
        Vec::new(),
    );
    let state = start(&ir).expect("the execution starts");

    let accepted = execute_action(
        &ir,
        &state,
        "schedule",
        &fields(json!({ "period": "afternoon" })),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("a declared option is accepted");
    assert_eq!(
        accepted.new_state.data["triage"]["period"],
        json!("afternoon")
    );

    let error = execute_action(
        &ir,
        &state,
        "schedule",
        &fields(json!({ "period": "madrugada" })),
        ActionActor::Agent,
        Some("k2"),
        &context(),
    )
    .expect_err("a value outside the list is rejected");

    assert_eq!(error.api_code(), "invalid_fields");
    let message = error.to_string();
    assert!(message.contains("expected one of the options"), "{message}");
    assert!(message.contains("manha"), "{message}");
    assert!(message.contains("afternoon"), "{message}");
}

#[test]
fn date_field_accepts_iso_refuses_free_text() {
    let ir = flow(
        "agendamento",
        vec![step(
            "agendamento",
            &[ActionActor::Agent],
            vec![field("visit_datetime", FieldKind::Data, true)],
            vec![action_for_end("confirm", None, "Confirmed", false)],
        )],
        Vec::new(),
    );
    let state = start(&ir).expect("the execution starts");

    let accepted = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "visit_datetime": "2026-03-15T14:00:00" })),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("an ISO date is accepted");
    assert_eq!(
        accepted.new_state.data["agendamento"]["visit_datetime"],
        json!("2026-03-15T14:00:00")
    );

    let error = execute_action(
        &ir,
        &state,
        "confirm",
        &fields(json!({ "visit_datetime": "tomorrow morning" })),
        ActionActor::Agent,
        Some("k2"),
        &context(),
    )
    .expect_err("free text is not a date");

    assert_eq!(error.api_code(), "invalid_fields");
    assert!(
        error.to_string().contains("expected an ISO 8601 date"),
        "{error}"
    );
}

#[test]
fn pop_atende_closed_became_end_that_concludes_execution() {
    let ir = flow(
        "closing",
        vec![step(
            "closing",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("complete", None, "Service completed", false)],
        )],
        Vec::new(),
    );
    let state = start(&ir).expect("the execution starts");

    let result = execute_action(
        &ir,
        &state,
        "complete",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("the action is accepted");

    assert_eq!(result.new_state.status, ExecutionStatus::Completed);
    assert_eq!(
        result.new_state.result.as_deref(),
        Some("Service completed")
    );
    assert_eq!(result.new_state.reason, None);
    assert_eq!(
        kinds(&result),
        vec![
            RecordEventKind::ActionExecuted,
            RecordEventKind::StepCompleted,
            RecordEventKind::ExecutionCompleted
        ]
    );
}

#[test]
fn end_only_asks_for_closure_when_it_declares_that() {
    let ir = flow(
        "closing",
        vec![step(
            "closing",
            &[ActionActor::Agent],
            Vec::new(),
            vec![
                action_for_end("complete", None, "Completed", false),
                action_for_end("close_all", None, "Closed", true),
            ],
        )],
        Vec::new(),
    );
    let state = start(&ir).expect("the execution starts");

    let without_close = execute_action(
        &ir,
        &state,
        "complete",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("the action is accepted");
    assert_eq!(without_close.new_state.status, ExecutionStatus::Completed);
    assert!(
        !without_close.ends_service,
        "completing the flow does not close the service"
    );

    let closing = execute_action(
        &ir,
        &state,
        "close_all",
        &without_fields(),
        ActionActor::Agent,
        Some("k2"),
        &context(),
    )
    .expect("the action is accepted");
    assert_eq!(closing.new_state.status, ExecutionStatus::Completed);
    assert!(
        closing.ends_service,
        "the end that declares the closing asks the caller for the closing"
    );
}

#[test]
fn closure_is_declared_not_deduced_from_step_name() {
    let mut closed = step(
        "closed",
        &[ActionActor::Agent],
        Vec::new(),
        vec![
            action_for_step("reopen", None, &[], "opening"),
            action_for_end("complete", None, "Completed", false),
        ],
    );
    closed.name = "Closed".to_owned();
    let ir = flow(
        "opening",
        vec![
            step(
                "opening",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_step("next", None, &[], "closed")],
            ),
            closed,
        ],
        Vec::new(),
    );
    let state = start(&ir).expect("the execution starts");

    let result = execute_action(
        &ir,
        &state,
        "next",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("the action is accepted");

    assert_eq!(result.new_state.current_node, goes_for("closed"));
    assert_eq!(
        result.new_state.status,
        ExecutionStatus::Active,
        "arriving at a step called `Closed` closes nothing"
    );
    assert!(!result.ends_service);
}

#[test]
fn there_are_only_two_action_actors() {
    for accepted in ["agent", "attendant"] {
        assert!(
            ActionActor::from_text(accepted).is_ok(),
            "`{accepted}` is an action actor"
        );
    }
    for refused in [
        "client", "client", "provider", "operator", "system", "system",
    ] {
        let error = ActionActor::from_text(refused)
            .expect_err("POP Atende actor that the Harness does not have");
        assert_eq!(error.api_code(), "validation_error");
        assert!(
            error.to_string().contains("accepted: agent, attendant"),
            "`{refused}`: {error}"
        );
    }
}

#[test]
fn notification_and_forwarding_come_as_action_effect() {
    let mut notify = action_for_end("complete", None, "Completed", false);
    notify.effects = vec![
        Effect::NotifyWhatsApp {
            to: "5521999990000".to_owned(),
            message: "The service for customer {client.peer} was completed".to_owned(),
        },
        Effect::Forward {
            department: "financial".to_owned(),
        },
    ];
    let ir = flow(
        "collect",
        vec![step(
            "collect",
            &[ActionActor::Agent],
            Vec::new(),
            vec![notify],
        )],
        Vec::new(),
    );
    let evaluator = RuleEvaluator::without_functions();
    let context = Context::new(&evaluator).with_client("cli_fiction");
    let state = start(&ir).expect("the execution starts");

    let result = execute_action(
        &ir,
        &state,
        "complete",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context,
    )
    .expect("the action is accepted");

    assert_eq!(result.effects.len(), 2);
    assert_eq!(result.effects[0].key, "action:collect.complete/0");
    assert_eq!(result.effects[0].kind(), "notify_whatsapp");
    assert_eq!(
        result.effects[0].effect,
        Effect::NotifyWhatsApp {
            to: "5521999990000".to_owned(),
            message: "The service for customer cli_fiction was completed".to_owned(),
        }
    );
    assert_eq!(result.effects[1].key, "action:collect.complete/1");
    assert_eq!(result.effects[1].kind(), "forward");
    assert_eq!(
        result.effects[1].effect,
        Effect::Forward {
            department: "financial".to_owned(),
        }
    );
    let created = kinds(&result)
        .into_iter()
        .filter(|kind| *kind == RecordEventKind::EffectCreated)
        .count();
    assert_eq!(created, 2);
}

#[test]
fn step_entry_message_comes_out_when_execution_starts() {
    let ir = flow(
        "opening",
        vec![
            step_with_entry(
                "opening",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("close", None, "Done", false)],
                vec![Effect::MessageToCustomer {
                    text: "Hello, {client.peer}! I will help you now.".to_owned(),
                }],
            ),
            step(
                "closing",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("close", None, "Done", false)],
            ),
        ],
        Vec::new(),
    );
    let evaluator = RuleEvaluator::without_functions();
    let context = Context::new(&evaluator).with_client("cli_fiction");
    let state = start(&ir).expect("the execution starts");

    let effects = entry_effects(&ir, "opening", &state.data, &context).expect("the step exists");

    assert_eq!(effects.len(), 1);
    assert_eq!(effects[0].key, "step:opening/0");
    assert_eq!(
        effects[0].effect,
        Effect::MessageToCustomer {
            text: "Hello, cli_fiction! I will help you now.".to_owned(),
        }
    );
}

#[test]
fn missing_variable_in_text_renders_empty() {
    let ir = flow(
        "triage",
        vec![step_with_entry(
            "triage",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("close", None, "Done", false)],
            vec![
                Effect::MessageToCustomer {
                    text: "Address recorded: {triage.zip}.".to_owned(),
                },
                Effect::MessageToCustomer {
                    text: "Unpaired key: {triage.zip".to_owned(),
                },
            ],
        )],
        Vec::new(),
    );
    let evaluator = RuleEvaluator::without_functions();
    let context = Context::new(&evaluator);
    let state = start(&ir).expect("the execution starts");

    let effects = entry_effects(&ir, "triage", &state.data, &context).expect("the step exists");

    assert_eq!(
        effects[0].effect,
        Effect::MessageToCustomer {
            text: "Address recorded: .".to_owned(),
        },
        "a variable that does not exist comes out empty, without breaking the text"
    );
    assert_eq!(
        effects[1].effect,
        Effect::MessageToCustomer {
            text: "Unpaired key: {triage.zip".to_owned(),
        },
        "`{{` without a closing is the author text, not a variable"
    );
}

#[test]
fn start_is_declared_in_flow_not_marked_on_step() {
    let ir = flow(
        "half",
        vec![
            step(
                "first_is_not_the_entry_one",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_step("ir", None, &[], "half")],
            ),
            step(
                "half",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_step(
                    "ir",
                    None,
                    &[],
                    "first_is_not_the_entry_one",
                )],
            ),
        ],
        Vec::new(),
    );

    let state = start(&ir).expect("the execution starts");

    assert_eq!(state.current_node, goes_for("half"));
    assert_eq!(state.status, ExecutionStatus::Active);
    assert!(state.data.is_empty());
    assert!(state.actors_who_acted.is_empty());
}
