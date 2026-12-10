use std::time::Duration;

use poph_flows::ir::Effect;
use poph_flows::{
    SimulationAction, SimulationError, SimulationOptions, SimulationRequest, SimulationStatus,
    TimelineEntry, simulate,
};
use poph_types::ActionActor;
use poph_types::ExecutionStatus;
use poph_types::FieldKind;
use serde_json::{Value as Json, json};

const GUIDED: &str = r#"flow(
    id = "guided_visit",
    name = "Guided visit",
    start = "opening",
    trigger = trigger(
        when = "The customer wants a guided visit.",
        not_when = "The customer only asks the price.",
        examples = ["I want a guided visit"],
    ),
)

step(
    id = "opening",
    name = "Opening",
    on_enter = [message_to_customer("Welcome to the guided visit.")],
    actions = [action("begin", "Begin", goes_to = "collect")],
)

step(
    id = "collect",
    name = "Collect the details",
    fields = [
        field("address", "Full address", required = True),
        field("period", "Period", kind = "option", options = ["morning", "afternoon"], required = True),
        field("urgent", "Is it urgent?", kind = "boolean"),
        field("visits", "Previous visits", kind = "number"),
    ],
    on_enter = [message_to_customer("Tell me the address and the period.")],
    actions = [
        action(
            "recorded",
            "Recorded",
            requires = ["address"],
            goes_to = "classify",
            effects = [notify_whatsapp(to = "5521999990000", message = "Record for {collect.address}")],
        ),
    ],
)

decision(
    id = "classify",
    condition = all_of(
        equal("collect.urgent", "true"),
        any_of(
            equal("collect.period", "morning"),
            greater("collect.visits", "3"),
        ),
    ),
    then = "scheduled",
    otherwise = "queued",
)

step(
    id = "scheduled",
    name = "Scheduled",
    on_enter = [sync_calendar(
        "create",
        start = "2027-01-10T18:00:00-03:00",
        end = "2027-01-10T19:00:00-03:00",
        title = "Visit at {collect.address}",
    )],
    actions = [action("confirmed", "Confirmed", goes_to = end("visit_scheduled", result = "Visit scheduled", ends_service = True))],
)

step(
    id = "queued",
    name = "Queued",
    on_enter = [message_to_customer("The visit entered the normal queue.")],
    actions = [action("waiting", "Waiting", goes_to = end("visit_queued", result = "Visit queued"))],
)
"#;

const ACTORS: &str = r#"flow(
    id = "joint_review",
    name = "Joint review",
    start = "joint",
    trigger = trigger(
        when = "The customer needs a joint review.",
        not_when = "The customer needs nothing.",
        examples = ["please review this"],
    ),
)

step(
    id = "joint",
    name = "Joint work",
    actors = ["agent", "attendant"],
    actions = [
        action("draft", "Draft", actor = "agent", goes_to = "review"),
        action("approve", "Approve", actor = "attendant", goes_to = "approved"),
    ],
)

step(
    id = "review",
    name = "Review",
    actions = [action("send", "Send", actor = "agent", goes_to = end("sent", result = "Sent"))],
)

step(
    id = "approved",
    name = "Approved",
    actions = [action("finish", "Finish", actor = "agent", goes_to = end("done", result = "Approved"))],
)
"#;

const LOOP: &str = r#"flow(
    id = "loop_flow",
    name = "Loop flow",
    start = "loop",
    trigger = trigger(
        when = "The customer loops.",
        not_when = "The customer does not loop.",
        examples = ["again"],
    ),
)

step(
    id = "loop",
    name = "Loop",
    actions = [
        action("again", "Again", goes_to = "loop"),
        action("leave", "Leave", goes_to = end("left", result = "Left")),
    ],
)
"#;

const EFFECTS: &str = r#"flow(
    id = "all_effects",
    name = "All effects",
    start = "ask",
    trigger = trigger(
        when = "The customer asks for everything.",
        not_when = "The customer asks for nothing.",
        examples = ["do everything"],
    ),
)

step(
    id = "ask",
    name = "Ask",
    fields = [field("name", "Name", required = True)],
    actions = [
        action(
            "everything",
            "Everything",
            requires = ["name"],
            goes_to = end("finished", result = "Effects produced"),
            effects = [
                message_to_customer("Ready for {ask.name}."),
                notify_whatsapp(to = "5521999990000", message = "Notice for {ask.name}."),
                forward("Logistics"),
                sync_calendar("remove"),
            ],
        ),
    ],
)
"#;

const TIMEOUT: &str = r#"flow(
    id = "timeout_flow",
    name = "Timeout flow",
    start = "ask",
    trigger = trigger(
        when = "The customer waits for a slow rule.",
        not_when = "The customer does not wait.",
        examples = ["slow"],
    ),
)

step(
    id = "ask",
    name = "Ask",
    actions = [action("check", "Check", goes_to = "classify")],
)

decision(
    id = "classify",
    condition = function("slow"),
    then = "fast",
    otherwise = "fast",
)

step(
    id = "fast",
    name = "Fast",
    actions = [action("done", "Done", goes_to = end("finished", result = "Fast"))],
)

def slow(data):
    total = 0
    for index in range(1000000):
        total = total + index
    return total > 0
"#;

fn by(name: &str) -> SimulationAction {
    SimulationAction {
        action: name.to_owned(),
        actor: None,
        fields: Default::default(),
    }
}

fn by_actor(name: &str, actor: ActionActor) -> SimulationAction {
    SimulationAction {
        action: name.to_owned(),
        actor: Some(actor),
        fields: Default::default(),
    }
}

fn with_fields(name: &str, fields: Json) -> SimulationAction {
    SimulationAction {
        action: name.to_owned(),
        actor: None,
        fields: fields.as_object().cloned().unwrap_or_default(),
    }
}

fn trace(source: &str, actions: Vec<SimulationAction>) -> SimulationRequest {
    SimulationRequest {
        source: source.to_owned(),
        digest: poph_flows::sha256_of_source(source),
        actions,
        stop: None,
    }
}

fn run(source: &str, actions: Vec<SimulationAction>) -> poph_flows::Simulation {
    simulate(&trace(source, actions), &SimulationOptions::default()).expect("the trace runs")
}

#[test]
fn guided_trace_covers_entry_effects_nested_conditions_and_the_terminal_outcome() {
    let simulation = run(
        GUIDED,
        vec![
            by("begin"),
            with_fields(
                "recorded",
                json!({
                    "address": "1 Main Street",
                    "period": "morning",
                    "urgent": true,
                    "visits": 2,
                }),
            ),
            by("confirmed"),
        ],
    );

    assert_eq!(simulation.status, SimulationStatus::Completed);
    assert_eq!(simulation.version, 1);
    assert_eq!(simulation.transitions, 3);
    assert_eq!(
        simulation.visited,
        vec![
            "opening".to_owned(),
            "collect".to_owned(),
            "classify".to_owned(),
            "scheduled".to_owned(),
            "visit_scheduled".to_owned(),
        ]
    );
    assert_eq!(simulation.state.status, ExecutionStatus::Completed);
    assert_eq!(simulation.state.node, "visit_scheduled");
    assert_eq!(simulation.state.node_kind, "end");
    assert_eq!(simulation.state.result.as_deref(), Some("Visit scheduled"));
    assert!(simulation.failure.is_none());
    assert_eq!(
        simulation.output.as_deref(),
        Some("Tell me the address and the period.")
    );

    let decision = simulation
        .timeline
        .iter()
        .find_map(|entry| match entry {
            TimelineEntry::DecisionResolved {
                decision,
                result,
                destination,
            } => Some((decision.as_str(), *result, destination.as_str())),
            _ => None,
        })
        .expect("the decision is in the timeline");
    assert_eq!(decision, ("classify", true, "scheduled"));

    let completed = simulation
        .timeline
        .iter()
        .find_map(|entry| match entry {
            TimelineEntry::ExecutionCompleted {
                end,
                outcome,
                ends_service,
            } => Some((end.as_str(), outcome.as_deref(), *ends_service)),
            _ => None,
        })
        .expect("the end is in the timeline");
    assert_eq!(
        completed,
        ("visit_scheduled", Some("Visit scheduled"), true)
    );

    assert_eq!(
        simulation
            .effects
            .iter()
            .map(|intent| intent.kind())
            .collect::<Vec<_>>(),
        vec![
            "message_to_customer",
            "message_to_customer",
            "notify_whatsapp",
            "sync_calendar",
        ]
    );
}

#[test]
fn guided_trace_takes_the_false_branch_and_reports_the_synthesized_output() {
    let simulation = run(
        GUIDED,
        vec![
            by("begin"),
            with_fields(
                "recorded",
                json!({
                    "address": "2 Side Street",
                    "period": "afternoon",
                    "urgent": true,
                    "visits": 1,
                }),
            ),
            by("waiting"),
        ],
    );

    assert_eq!(simulation.status, SimulationStatus::Completed);
    assert_eq!(simulation.state.result.as_deref(), Some("Visit queued"));
    assert_eq!(
        simulation.output.as_deref(),
        Some("The visit entered the normal queue.")
    );
    let decision = simulation
        .timeline
        .iter()
        .find_map(|entry| match entry {
            TimelineEntry::DecisionResolved {
                result,
                destination,
                ..
            } => Some((*result, destination.as_str())),
            _ => None,
        })
        .expect("the decision is in the timeline");
    assert_eq!(decision, (false, "queued"));
    assert!(
        !simulation
            .effects
            .iter()
            .any(|intent| intent.kind() == "sync_calendar")
    );
}

#[test]
fn every_effect_comes_back_as_an_intent_with_the_resolved_text() {
    let simulation = run(
        EFFECTS,
        vec![with_fields("everything", json!({ "name": "Ana" }))],
    );

    let labels: Vec<&'static str> = simulation
        .effects
        .iter()
        .map(|intent| intent.kind())
        .collect();
    assert_eq!(
        labels,
        vec![
            "message_to_customer",
            "notify_whatsapp",
            "forward",
            "sync_calendar",
        ]
    );
    assert_eq!(simulation.output.as_deref(), Some("Ready for Ana."));
    for intent in &simulation.effects {
        assert_eq!(intent.node, "action:ask.everything");
    }
    match &simulation.effects[0].effect {
        Effect::MessageToCustomer { text } => assert_eq!(text, "Ready for Ana."),
        other => panic!("unexpected effect {other:?}"),
    }
    match &simulation.effects[1].effect {
        Effect::NotifyWhatsApp { to, message } => {
            assert_eq!(to, "5521999990000");
            assert_eq!(message, "Notice for Ana.");
        }
        other => panic!("unexpected effect {other:?}"),
    }
    match &simulation.effects[2].effect {
        Effect::Forward { department } => assert_eq!(department, "Logistics"),
        other => panic!("unexpected effect {other:?}"),
    }
    match &simulation.effects[3].effect {
        Effect::SyncCalendar { operation, .. } => assert_eq!(operation, "remove"),
        other => panic!("unexpected effect {other:?}"),
    }
    assert_eq!(
        simulation
            .timeline
            .iter()
            .filter(|entry| matches!(entry, TimelineEntry::EffectCreated { .. }))
            .count(),
        4
    );
}

#[test]
fn actors_wait_for_each_other_and_a_partial_trace_reports_the_wait() {
    let partial = run(ACTORS, vec![by("draft")]);
    assert_eq!(partial.status, SimulationStatus::Waiting);
    assert_eq!(partial.state.status, ExecutionStatus::Active);
    assert_eq!(partial.state.node, "joint");
    assert_eq!(partial.state.waiting, vec![ActionActor::Attendant]);
    let executed = partial
        .timeline
        .iter()
        .find_map(|entry| match entry {
            TimelineEntry::ActionExecuted {
                action,
                actor,
                partial: is_partial,
                waiting,
                ..
            } => Some((action.as_str(), *actor, *is_partial, waiting.clone())),
            _ => None,
        })
        .expect("the action is in the timeline");
    assert_eq!(
        executed,
        (
            "draft",
            ActionActor::Agent,
            true,
            vec![ActionActor::Attendant]
        )
    );
    let candidates: Vec<&str> = partial
        .candidates
        .iter()
        .map(|candidate| candidate.id.as_str())
        .collect();
    assert_eq!(candidates, vec!["draft", "approve"]);

    let full = run(
        ACTORS,
        vec![
            by("draft"),
            by_actor("approve", ActionActor::Attendant),
            by("finish"),
        ],
    );
    assert_eq!(full.status, SimulationStatus::Completed);
    assert_eq!(full.state.result.as_deref(), Some("Approved"));
    assert_eq!(
        full.visited,
        vec!["joint".to_owned(), "approved".to_owned(), "done".to_owned(),]
    );

    let refused = simulate(
        &trace(ACTORS, vec![by_actor("approve", ActionActor::Agent)]),
        &SimulationOptions::default(),
    )
    .expect_err("the agent cannot run the attendant action");
    assert_eq!(refused.code(), "invalid_action");
    assert!(refused.message().contains("attendant"), "{refused:?}");
}

#[test]
fn loop_returns_to_the_same_step_and_the_node_budget_is_a_typed_error() {
    let simulation = run(LOOP, vec![by("again"), by("again"), by("leave")]);
    assert_eq!(simulation.status, SimulationStatus::Completed);
    assert_eq!(simulation.state.result.as_deref(), Some("Left"));
    let entered = simulation
        .timeline
        .iter()
        .filter(|entry| matches!(entry, TimelineEntry::StepEntered { step } if step == "loop"))
        .count();
    assert_eq!(entered, 3);
    assert_eq!(simulation.visited, vec!["loop", "left"]);

    let options = SimulationOptions {
        max_nodes: 2,
        ..SimulationOptions::default()
    };
    let error = simulate(&trace(LOOP, vec![by("again"), by("again")]), &options)
        .expect_err("the loop passes the budget");
    assert_eq!(error.code(), "step_budget_exceeded");
    assert!(error.message().contains("2"), "{error:?}");
}

#[test]
fn more_transitions_than_the_hard_limit_is_a_typed_error() {
    let actions = (0..51).map(|_| by("again")).collect();
    let error = simulate(&trace(LOOP, actions), &SimulationOptions::default())
        .expect_err("51 transitions are more than the limit");
    assert_eq!(error.code(), "too_many_transitions");
    assert!(error.message().contains("50"), "{error:?}");
}

#[test]
fn a_slow_rule_hits_the_custom_timeout_and_is_reported_as_a_failed_trace() {
    let options = SimulationOptions {
        rule_limits: poph_flows::RuleLimits {
            deadline: Duration::from_millis(10),
            max_ticks: 50_000_000,
            ..poph_flows::RuleLimits::default()
        },
        ..SimulationOptions::default()
    };
    let simulation = simulate(&trace(TIMEOUT, vec![by("check")]), &options)
        .expect("the timeout is a trace outcome");
    assert_eq!(simulation.status, SimulationStatus::Failed);
    assert_eq!(simulation.state.status, ExecutionStatus::Failed);
    assert_eq!(simulation.state.node, "classify");
    let failure = simulation.failure.expect("the trace carries the failure");
    assert_eq!(failure.code, "rule_timeout");
    assert!(
        failure.message.contains("deadline") || failure.message.contains("cancelled"),
        "{failure:?}"
    );
    assert!(
        simulation
            .timeline
            .iter()
            .any(|entry| matches!(entry, TimelineEntry::ExecutionFailed { .. }))
    );
}

#[test]
fn stop_block_returns_partial_traces_with_missing_data_and_candidate_actions() {
    let mut request = trace(GUIDED, vec![by("begin")]);
    request.stop = Some(poph_flows::SimulationStop {
        node: "collect".to_owned(),
    });
    let simulation = simulate(&request, &SimulationOptions::default()).expect("the trace stops");
    assert_eq!(simulation.status, SimulationStatus::Stopped);
    assert_eq!(simulation.transitions, 1);
    assert_eq!(simulation.state.node, "collect");
    let missing: Vec<&str> = simulation
        .missing
        .iter()
        .map(|field| field.field.as_str())
        .collect();
    assert_eq!(missing, vec!["address", "period"]);
    assert_eq!(simulation.missing[0].kind, FieldKind::Text);
    assert_eq!(simulation.missing[0].label.as_str(), "Full address");
    assert_eq!(simulation.candidates.len(), 1);
    assert_eq!(simulation.candidates[0].id, "recorded");
    assert_eq!(simulation.candidates[0].missing, vec!["address".to_owned()]);

    let mut at_start = trace(GUIDED, Vec::new());
    at_start.stop = Some(poph_flows::SimulationStop {
        node: "opening".to_owned(),
    });
    let simulation =
        simulate(&at_start, &SimulationOptions::default()).expect("stops at the start");
    assert_eq!(simulation.status, SimulationStatus::Stopped);
    assert_eq!(simulation.transitions, 0);
    assert_eq!(simulation.effects.len(), 1);
    assert_eq!(simulation.candidates[0].id, "begin");

    let mut at_end = trace(
        EFFECTS,
        vec![with_fields("everything", json!({ "name": "Ana" }))],
    );
    at_end.stop = Some(poph_flows::SimulationStop {
        node: "finished".to_owned(),
    });
    let simulation = simulate(&at_end, &SimulationOptions::default()).expect("stops at the end");
    assert_eq!(simulation.status, SimulationStatus::Stopped);
    assert_eq!(simulation.state.status, ExecutionStatus::Completed);
    assert!(simulation.failure.is_none());

    let mut unknown = trace(GUIDED, Vec::new());
    unknown.stop = Some(poph_flows::SimulationStop {
        node: "ghost".to_owned(),
    });
    let error = simulate(&unknown, &SimulationOptions::default()).expect_err("unknown stop");
    assert_eq!(error.code(), "unknown_stop");

    let mut decision_stop = trace(GUIDED, vec![by("begin")]);
    decision_stop.stop = Some(poph_flows::SimulationStop {
        node: "classify".to_owned(),
    });
    let error = simulate(&decision_stop, &SimulationOptions::default())
        .expect_err("decision is not a stop");
    assert_eq!(error.code(), "unknown_stop");
    assert!(error.message().contains("step or an end"), "{error:?}");
}

#[test]
fn a_trace_without_actions_pauses_and_lists_the_missing_data() {
    let simulation = run(GUIDED, Vec::new());
    assert_eq!(simulation.status, SimulationStatus::Paused);
    assert_eq!(simulation.transitions, 0);
    assert_eq!(simulation.state.node, "opening");
    assert_eq!(simulation.candidates[0].id, "begin");
    assert!(simulation.missing.is_empty());
}

#[test]
fn stale_digest_invalid_source_extra_action_and_data_budget_are_typed_errors() {
    let mut stale = trace(GUIDED, Vec::new());
    stale.digest = "0".repeat(64);
    let error = simulate(&stale, &SimulationOptions::default()).expect_err("stale digest");
    assert_eq!(error.code(), "digest_mismatch");
    assert!(matches!(
        error,
        SimulationError::DigestMismatch { ref supplied, .. }
            if supplied.as_str() == "0".repeat(64)
    ));

    let mut broken = trace("flow(id = \"broken\")\n", Vec::new());
    broken.digest = poph_flows::sha256_of_source(&broken.source);
    let error = simulate(&broken, &SimulationOptions::default()).expect_err("invalid source");
    assert_eq!(error.code(), "invalid_source");
    match error {
        SimulationError::InvalidSource { diagnostics } => {
            assert!(diagnostics.iter().any(|diagnostic| diagnostic.is_error()))
        }
        other => panic!("unexpected error {other:?}"),
    }

    let error = simulate(
        &trace(
            EFFECTS,
            vec![
                with_fields("everything", json!({ "name": "Ana" })),
                by("everything"),
            ],
        ),
        &SimulationOptions::default(),
    )
    .expect_err("an action after the end");
    assert_eq!(error.code(), "unexpected_action");
    assert!(matches!(
        error,
        SimulationError::UnexpectedAction {
            status: ExecutionStatus::Completed,
            ..
        }
    ));

    let options = SimulationOptions {
        max_data_bytes: 8,
        ..SimulationOptions::default()
    };
    let error = simulate(
        &trace(
            EFFECTS,
            vec![with_fields("everything", json!({ "name": "Ana" }))],
        ),
        &options,
    )
    .expect_err("the data passes the budget");
    assert_eq!(error.code(), "data_budget_exceeded");
}

#[test]
fn simulation_never_touches_an_execution_state_and_is_deterministic() {
    let actions = vec![
        by("begin"),
        with_fields(
            "recorded",
            json!({"address": "3 Third Street", "period": "morning", "urgent": false}),
        ),
    ];
    let first = run(GUIDED, actions.clone());
    let second = run(GUIDED, actions);
    assert_eq!(first, second);
    assert_eq!(
        first.state.data["collect"]["address"],
        json!("3 Third Street")
    );
}
