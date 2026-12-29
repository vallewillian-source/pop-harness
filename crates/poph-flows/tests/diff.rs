use poph_flows::ir::{
    Action, Component, Decision, Def, Destination, DocumentSource, DocumentValue, Effect, End,
    Field, Flow, Ir, Rule, Step, Trigger,
};
use poph_flows::{Change, ChangeType, Impact, diff};
use poph_types::{ActionActor, FieldKind};

fn base() -> Ir {
    let path = format!(
        "{}/../../tests/flows/ir/schedule_visit.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    Ir::from_json(&text).expect("the golden IR is valid JSON")
}

fn with(ir: &Ir, modify: impl FnOnce(&mut Ir)) -> Ir {
    let mut copy = ir.clone();
    modify(&mut copy);
    copy
}

fn in_step<'a>(ir: &'a mut Ir, id: &str) -> &'a mut Step {
    ir.steps
        .iter_mut()
        .find(|step| step.id == id)
        .expect("the step exists in the base")
}

fn in_action<'a>(ir: &'a mut Ir, step: &str, action: &str) -> &'a mut Action {
    in_step(ir, step)
        .actions
        .iter_mut()
        .find(|candidate| candidate.id == action)
        .expect("the action exists in the base")
}

fn field(id: &str, label: &str, kind: FieldKind, required: bool, options: &[&str]) -> Field {
    Field {
        id: id.to_owned(),
        label: label.to_owned(),
        kind,
        required,
        options: options.iter().map(|option| (*option).to_owned()).collect(),
        help: None,
    }
}

fn action(
    id: &str,
    label: &str,
    requires: &[&str],
    actor: Option<ActionActor>,
    goes_for: Destination,
) -> Action {
    Action {
        id: id.to_owned(),
        label: label.to_owned(),
        requires: requires.iter().map(|field| (*field).to_owned()).collect(),
        actor,
        goes_to: goes_for,
        effects: Vec::new(),
    }
}

fn make_step(id: &str, name: &str, instruction: Option<&str>, actions: Vec<Action>) -> Step {
    Step {
        id: id.to_owned(),
        name: name.to_owned(),
        instruction: instruction.map(str::to_owned),
        action_actors: vec![ActionActor::Agent],
        fields: Vec::new(),
        actions,
        on_enter: Vec::new(),
    }
}

fn step(id: &str) -> Destination {
    Destination::Step { id: id.to_owned() }
}

fn end(id: &str, result: Option<&str>, ends_service: bool) -> Destination {
    Destination::End {
        id: id.to_owned(),
        result: result.map(str::to_owned),
        ends_service,
    }
}

fn make_end(id: &str, result: Option<&str>, ends_service: bool) -> End {
    End {
        id: id.to_owned(),
        result: result.map(str::to_owned),
        ends_service,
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

fn equal(field: &str, value: &str) -> Rule {
    Rule::Equal {
        field: field.to_owned(),
        value: value.to_owned(),
    }
}

fn single(list: &[Change], kind: ChangeType) -> &Change {
    let found: Vec<&Change> = list.iter().filter(|change| change.kind == kind).collect();
    assert_eq!(
        found.len(),
        1,
        "expected one change {kind:?}; got {list:#?}"
    );
    found[0]
}

fn kinds(list: &[Change]) -> Vec<ChangeType> {
    list.iter().map(|change| change.kind).collect()
}

const ALL_KINDS: [ChangeType; 31] = [
    ChangeType::NewStage,
    ChangeType::RemovedStage,
    ChangeType::InstructionChanged,
    ChangeType::StageActorsChanged,
    ChangeType::NewField,
    ChangeType::RemovedField,
    ChangeType::FieldNowRequired,
    ChangeType::FieldNoLongerRequired,
    ChangeType::FieldTypeChanged,
    ChangeType::FieldOptionsChanged,
    ChangeType::ActionNowRequires,
    ChangeType::ActionNoLongerRequires,
    ChangeType::NewAction,
    ChangeType::RemovedAction,
    ChangeType::DestinationChanged,
    ChangeType::ActionActorChanged,
    ChangeType::RuleChanged,
    ChangeType::NewDecision,
    ChangeType::RemovedDecision,
    ChangeType::NewEnd,
    ChangeType::RemovedEnd,
    ChangeType::EndChanged,
    ChangeType::NewEffect,
    ChangeType::RemovedEffect,
    ChangeType::TriggerChanged,
    ChangeType::StartChanged,
    ChangeType::TextChanged,
    ChangeType::NewComponent,
    ChangeType::RemovedComponent,
    ChangeType::DocumentChanged,
    ChangeType::ValuesChanged,
];

#[test]
fn flows_identical_return_list_empty() {
    let ir = base();
    assert!(diff(&ir, &ir).is_empty());
}

#[test]
fn json_round_trip_produces_no_change() {
    let ir = base();
    let r#return = Ir::from_json(&ir.to_json()).expect("the stored IR reads back");
    assert!(diff(&ir, &r#return).is_empty());
}

#[test]
fn same_input_always_same_list_in_same_order() {
    let a = base();
    let b = with(&a, |ir| {
        in_step(ir, "collect").name = "Collect the data".to_owned();
        in_action(ir, "collect", "confirm").goes_to =
            end("completed", Some("Visit scheduled"), false);
        ir.trigger.when = "When the customer asks to reschedule.".to_owned();
    });
    let first_pass = diff(&a, &b);
    let second_pass = diff(&a, &b);
    assert_eq!(first_pass, second_pass);
    assert_eq!(
        kinds(&first_pass),
        vec![
            ChangeType::TriggerChanged,
            ChangeType::TextChanged,
            ChangeType::DestinationChanged,
        ],
        "the flow comes first, then the steps"
    );
}

#[test]
fn item_order_in_script_produces_no_change() {
    let a = base();
    let b = with(&a, |ir| ir.steps.reverse());
    assert!(diff(&a, &b).is_empty());
}

#[test]
fn codes_kind_and_impact_match_with_json_api() {
    for kind in ALL_KINDS {
        let json = serde_json::to_string(&kind).expect("o kind serializa");
        assert_eq!(json, format!("\"{}\"", kind.code()), "kind {kind:?}");
    }
    for impact in [
        Impact::None,
        Impact::NewServices,
        Impact::NewDataRequested,
        Impact::RouteChanged,
        Impact::EffectTriggered,
    ] {
        let json = serde_json::to_string(&impact).expect("the impact serializes");
        assert_eq!(json, format!("\"{}\"", impact.code()), "impact {impact:?}");
    }
}

#[test]
fn new_step_without_arrival_does_not_change_conversation() {
    let a = base();
    let b = with(&a, |ir| {
        ir.steps
            .push(make_step("review", "Review the data", None, Vec::new()));
    });
    let list = diff(&a, &b);
    assert_eq!(list.len(), 1, "{list:#?}");
    let new_stage = single(&list, ChangeType::NewStage);
    assert_eq!(new_stage.impact, Impact::None);
    assert_eq!(new_stage.target, "step:review");
    assert_eq!(
        new_stage.text,
        "step `review` (Review the data) is new, but no action or decision leads to it: nothing changes in the conversation."
    );
}

#[test]
fn new_step_receiving_arrival_changes_route() {
    let a = base();
    let b = with(&a, |ir| {
        ir.steps
            .push(make_step("review", "Review the data", None, Vec::new()));
        in_action(ir, "collect", "confirm").goes_to = step("review");
    });
    let list = diff(&a, &b);
    let new_stage = single(&list, ChangeType::NewStage);
    assert_eq!(new_stage.impact, Impact::RouteChanged);
    assert_eq!(
        new_stage.text,
        "step `review` (Review the data) is new and is already the destination of some action or decision: new conversations go through it."
    );
}

#[test]
fn removed_step_that_was_reached_changes_route() {
    let a = base();
    let b = with(&a, |ir| {
        ir.steps.retain(|step| step.id != "confirmation");
        in_action(ir, "collect", "confirm").goes_to =
            end("completed", Some("Visit scheduled"), false);
    });
    let list = diff(&a, &b);
    let removed_stage = single(&list, ChangeType::RemovedStage);
    assert_eq!(removed_stage.impact, Impact::RouteChanged);
    assert_eq!(removed_stage.target, "step:confirmation");
    assert_eq!(
        removed_stage.text,
        "step `confirmation` (Confirm the visit) was removed: new conversations no longer go through it."
    );
}

#[test]
fn removed_step_without_arrival_does_not_change_conversation() {
    let a = with(&base(), |ir| {
        ir.steps.push(make_step("sobra", "Sobra", None, Vec::new()));
    });
    let b = base();
    let list = diff(&a, &b);
    assert_eq!(list.len(), 1, "{list:#?}");
    let removed_stage = single(&list, ChangeType::RemovedStage);
    assert_eq!(removed_stage.impact, Impact::None);
    assert_eq!(
        removed_stage.text,
        "step `sobra` (Sobra) was removed, but no action or decision used it: nothing changes in the conversation."
    );
}

#[test]
fn instruction_changed_applies_only_to_new_conversations() {
    let a = base();
    let b = with(&a, |ir| {
        in_step(ir, "collect").instruction = Some("Just ask for the address.".to_owned());
    });
    let list = diff(&a, &b);
    let changed = single(&list, ChangeType::InstructionChanged);
    assert_eq!(changed.impact, Impact::NewServices);
    assert_eq!(changed.target, "step:collect");
    assert_eq!(
        changed.text,
        "the instruction of step `collect` changed from \"Ask for the address and the preferred period. One question at a time.\" to \"Just ask for the address.\": it applies to new conversations."
    );
}

#[test]
fn actors_step_changed_changes_route() {
    let a = base();
    let b = with(&a, |ir| {
        in_step(ir, "collect").action_actors = vec![ActionActor::Agent, ActionActor::Attendant];
    });
    let list = diff(&a, &b);
    let changed = single(&list, ChangeType::StageActorsChanged);
    assert_eq!(changed.impact, Impact::RouteChanged);
    assert_eq!(
        changed.text,
        "the actions of step `collect` are now performed by agent or attendant."
    );
}

#[test]
fn renaming_step_and_field_does_not_change_conversation() {
    let a = base();
    let b = with(&a, |ir| {
        in_step(ir, "collect").name = "Collect the data".to_owned();
        in_step(ir, "collect").fields[0].label = "Address".to_owned();
    });
    let list = diff(&a, &b);
    assert_eq!(list.len(), 2, "{list:#?}");
    assert!(list.iter().all(|m| m.impact == Impact::None), "{list:#?}");
    let name = list
        .iter()
        .find(|m| m.target == "step:collect")
        .expect("the step name appears");
    assert_eq!(name.kind, ChangeType::TextChanged);
    assert_eq!(name.target, "step:collect");
    assert_eq!(
        name.text,
        "the name of step `collect` changed from \"Collect the details\" to \"Collect the data\"."
    );
    let label = list
        .iter()
        .find(|m| m.target == "step:collect/field:address")
        .expect("the field label appears");
    assert_eq!(label.kind, ChangeType::TextChanged);
    assert_eq!(
        label.text,
        "the label of field `address` in step `collect` changed from \"Full address\" to \"Address\": the agent now uses the new name when asking."
    );
}

#[test]
fn field_new_asks_given_new() {
    let a = base();
    let b = with(&a, |ir| {
        in_step(ir, "collect")
            .fields
            .push(field("cep", "CEP", FieldKind::Text, false, &[]));
    });
    let list = diff(&a, &b);
    let new_item = single(&list, ChangeType::NewField);
    assert_eq!(new_item.impact, Impact::NewDataRequested);
    assert_eq!(new_item.target, "step:collect/field:cep");
    assert_eq!(
        new_item.text,
        "step `collect` now collects field `cep` (CEP): the agent will ask for this data in new conversations."
    );
}

#[test]
fn removed_field_no_longer_requested_in_new_conversations() {
    let a = base();
    let b = with(&a, |ir| {
        in_step(ir, "collect")
            .fields
            .retain(|field| field.id != "period");
        in_action(ir, "collect", "confirm").requires = vec!["address".to_owned()];
    });
    let list = diff(&a, &b);
    let removed_item = single(&list, ChangeType::RemovedField);
    assert_eq!(removed_item.impact, Impact::NewServices);
    assert_eq!(removed_item.target, "step:collect/field:period");
    assert_eq!(
        removed_item.text,
        "step `collect` no longer collects field `period` (Period): in new conversations, the agent will not ask for this data."
    );
}

#[test]
fn field_becoming_required_asks_new_value() {
    let a = with(&base(), |ir| {
        in_step(ir, "collect").fields[0].required = false;
    });
    let b = base();
    let list = diff(&a, &b);
    let now = single(&list, ChangeType::FieldNowRequired);
    assert_eq!(now.impact, Impact::NewDataRequested);
    assert_eq!(now.target, "step:collect/field:address");
    assert_eq!(
        now.text,
        "field `address` of step `collect` is now required: the agent will ask for it before completing the step."
    );
}

#[test]
fn field_no_longer_required_applies_to_new_conversations() {
    let a = base();
    let b = with(&a, |ir| {
        in_step(ir, "collect").fields[0].required = false;
    });
    let list = diff(&a, &b);
    let left = single(&list, ChangeType::FieldNoLongerRequired);
    assert_eq!(left.impact, Impact::NewServices);
    assert_eq!(
        left.text,
        "field `address` of step `collect` is no longer required: in new conversations, the step can be completed without it."
    );
}

#[test]
fn field_with_other_kind_asks_given_new_way() {
    let a = base();
    let b = with(&a, |ir| {
        in_step(ir, "collect").fields[1].kind = FieldKind::Text;
    });
    let list = diff(&a, &b);
    let changed = single(&list, ChangeType::FieldTypeChanged);
    assert_eq!(changed.impact, Impact::NewDataRequested);
    assert_eq!(
        changed.text,
        "field `period` of step `collect` changed from option to text: the agent will now ask for the data in the new way."
    );
}

#[test]
fn option_field_with_other_options_asks_new_value() {
    let a = base();
    let b = with(&a, |ir| {
        in_step(ir, "collect").fields[1]
            .options
            .push("evening".to_owned());
    });
    let list = diff(&a, &b);
    let changed = single(&list, ChangeType::FieldOptionsChanged);
    assert_eq!(changed.impact, Impact::NewDataRequested);
    assert_eq!(
        changed.text,
        "the options of field `period` in step `collect` changed from (morning, afternoon) to (morning, afternoon, evening)."
    );
}

#[test]
fn action_new_changes_route() {
    let a = base();
    let b = with(&a, |ir| {
        in_step(ir, "collect").actions.push(action(
            "reschedule",
            "Customer wants to reschedule",
            &[],
            None,
            step("confirmation"),
        ));
    });
    let list = diff(&a, &b);
    let new_stage = single(&list, ChangeType::NewAction);
    assert_eq!(new_stage.impact, Impact::RouteChanged);
    assert_eq!(new_stage.target, "step:collect/action:reschedule");
    assert_eq!(
        new_stage.text,
        "step `collect` gained action `reschedule` (Customer wants to reschedule), which leads to step `confirmation` (Confirm the visit)."
    );
}

#[test]
fn action_removed_changes_route() {
    let a = with(&base(), |ir| {
        in_step(ir, "collect").actions.push(action(
            "reschedule",
            "Customer wants to reschedule",
            &[],
            None,
            step("confirmation"),
        ));
    });
    let b = base();
    let list = diff(&a, &b);
    let removed_stage = single(&list, ChangeType::RemovedAction);
    assert_eq!(removed_stage.impact, Impact::RouteChanged);
    assert_eq!(removed_stage.target, "step:collect/action:reschedule");
    assert_eq!(
        removed_stage.text,
        "step `collect` lost action `reschedule` (Customer wants to reschedule): the agent can no longer use it."
    );
}

#[test]
fn target_action_changed_changes_route() {
    let a = base();
    let b = with(&a, |ir| {
        in_action(ir, "collect", "confirm").goes_to =
            end("completed", Some("Visit scheduled"), false);
    });
    let list = diff(&a, &b);
    let target = single(&list, ChangeType::DestinationChanged);
    assert_eq!(target.impact, Impact::RouteChanged);
    assert_eq!(target.target, "step:collect/action:confirm");
    assert_eq!(
        target.text,
        "action `confirm` of step `collect` now leads to end `completed`, and before it led to step `confirmation` (Confirm the visit)."
    );
}

#[test]
fn action_that_passes_require_field_asks_given() {
    let a = base();
    let b = with(&a, |ir| {
        in_step(ir, "collect")
            .fields
            .push(field("cep", "CEP", FieldKind::Text, false, &[]));
        in_action(ir, "collect", "confirm")
            .requires
            .push("cep".to_owned());
    });
    let list = diff(&a, &b);
    assert_eq!(
        kinds(&list),
        vec![ChangeType::NewField, ChangeType::ActionNowRequires]
    );
    let requires = single(&list, ChangeType::ActionNowRequires);
    assert_eq!(requires.impact, Impact::NewDataRequested);
    assert_eq!(requires.target, "step:collect/action:confirm");
    assert_eq!(
        requires.text,
        "action `confirm` of step `collect` now requires field `cep` (CEP): the agent will ask for this data before moving on."
    );
}

#[test]
fn action_that_leaves_require_field_applies_for_services_new() {
    let a = base();
    let b = with(&a, |ir| {
        in_action(ir, "collect", "confirm")
            .requires
            .retain(|field| field != "address");
    });
    let list = diff(&a, &b);
    let left = single(&list, ChangeType::ActionNoLongerRequires);
    assert_eq!(left.impact, Impact::NewServices);
    assert_eq!(
        left.text,
        "action `confirm` of step `collect` no longer requires field `address`: in new conversations, the agent can move on without it."
    );
}

#[test]
fn actor_action_changed_changes_route() {
    let a = base();
    let b = with(&a, |ir| {
        in_action(ir, "collect", "confirm").actor = Some(ActionActor::Attendant);
    });
    let list = diff(&a, &b);
    let actor = single(&list, ChangeType::ActionActorChanged);
    assert_eq!(actor.impact, Impact::RouteChanged);
    assert_eq!(
        actor.text,
        "action `confirm` of step `collect` is now performed only by the attendant."
    );
}

#[test]
fn rule_decision_changed_changes_route() {
    let with_decision = |condition: Rule| {
        with(&base(), |ir| {
            ir.decisions.push(decision(
                "classify",
                condition,
                step("confirmation"),
                end("withdrawal", Some("Customer gave up"), false),
            ));
        })
    };
    let a = with_decision(equal("collect.period", "morning"));
    let b = with_decision(Rule::Different {
        field: "collect.period".to_owned(),
        value: "morning".to_owned(),
    });
    let list = diff(&a, &b);
    let rule = single(&list, ChangeType::RuleChanged);
    assert_eq!(rule.impact, Impact::RouteChanged);
    assert_eq!(rule.target, "decision:classify");
    assert_eq!(
        rule.text,
        "the condition of decision `classify` changed: it is now true when `collect.period` is different from \"morning\"."
    );
}

#[test]
fn branch_decision_that_changes_target_changes_route() {
    let with_decision = |r#else: Destination| {
        with(&base(), |ir| {
            ir.decisions.push(decision(
                "classify",
                equal("collect.period", "morning"),
                step("confirmation"),
                r#else,
            ));
        })
    };
    let a = with_decision(end("withdrawal", Some("Customer gave up"), false));
    let b = with_decision(end("completed", Some("Visit scheduled"), false));
    let list = diff(&a, &b);
    let target = single(&list, ChangeType::DestinationChanged);
    assert_eq!(target.impact, Impact::RouteChanged);
    assert_eq!(target.target, "decision:classify/branch:otherwise");
    assert_eq!(
        target.text,
        "the false branch of decision `classify` now leads to end `completed`, and before it led to end `withdrawal`."
    );
}

#[test]
fn branch_true_decision_that_changes_target_changes_route() {
    let with_decision = |then: Destination| {
        with(&base(), |ir| {
            ir.decisions.push(decision(
                "classify",
                equal("collect.period", "morning"),
                then,
                end("withdrawal", Some("Customer gave up"), false),
            ));
        })
    };
    let a = with_decision(step("confirmation"));
    let b = with_decision(end("completed", Some("Visit scheduled"), false));
    let list = diff(&a, &b);
    let target = single(&list, ChangeType::DestinationChanged);
    assert_eq!(target.impact, Impact::RouteChanged);
    assert_eq!(target.target, "decision:classify/branch:then");
    assert_eq!(
        target.text,
        "the true branch of decision `classify` now leads to end `completed`, and before it led to step `confirmation` (Confirm the visit)."
    );
}

#[test]
fn new_decision_without_arrival_does_not_change_conversation() {
    let a = base();
    let b = with(&a, |ir| {
        ir.decisions.push(decision(
            "classify",
            equal("collect.period", "morning"),
            step("confirmation"),
            end("withdrawal", Some("Customer gave up"), false),
        ));
    });
    let list = diff(&a, &b);
    let new_stage = single(&list, ChangeType::NewDecision);
    assert_eq!(new_stage.impact, Impact::None);
    assert_eq!(new_stage.target, "decision:classify");
    assert_eq!(
        new_stage.text,
        "decision `classify` is new, but no action or decision leads to it: nothing changes in the conversation."
    );
}

#[test]
fn new_decision_receiving_arrival_changes_route() {
    let a = base();
    let b = with(&a, |ir| {
        ir.decisions.push(decision(
            "classify",
            equal("collect.period", "morning"),
            step("confirmation"),
            end("withdrawal", Some("Customer gave up"), false),
        ));
        in_action(ir, "collect", "confirm").goes_to = Destination::Decision {
            id: "classify".to_owned(),
        };
    });
    let list = diff(&a, &b);
    let new_stage = single(&list, ChangeType::NewDecision);
    assert_eq!(new_stage.impact, Impact::RouteChanged);
    assert_eq!(
        new_stage.text,
        "decision `classify` is new and is already the destination of some action or decision: new conversations go through it."
    );
}

#[test]
fn removed_decision_without_arrival_does_not_change_conversation() {
    let a = with(&base(), |ir| {
        ir.decisions.push(decision(
            "classify",
            equal("collect.period", "morning"),
            step("confirmation"),
            end("withdrawal", Some("Customer gave up"), false),
        ));
    });
    let b = base();
    let list = diff(&a, &b);
    let removed_stage = single(&list, ChangeType::RemovedDecision);
    assert_eq!(removed_stage.impact, Impact::None);
    assert_eq!(
        removed_stage.text,
        "decision `classify` was removed, but no action or decision used it: nothing changes in the conversation."
    );
}

#[test]
fn new_end_without_arrival_does_not_change_conversation() {
    let a = base();
    let b = with(&a, |ir| ir.ends.push(make_end("new_exit", None, false)));
    let list = diff(&a, &b);
    let new_item = single(&list, ChangeType::NewEnd);
    assert_eq!(new_item.impact, Impact::None);
    assert_eq!(new_item.target, "end:new_exit");
    assert_eq!(
        new_item.text,
        "end `new_exit` is new, but no action or decision leads to it: nothing changes in the conversation."
    );
}

#[test]
fn removed_end_without_arrival_does_not_change_conversation() {
    let a = with(&base(), |ir| ir.ends.push(make_end("extra", None, false)));
    let b = base();
    let list = diff(&a, &b);
    let removed_item = single(&list, ChangeType::RemovedEnd);
    assert_eq!(removed_item.impact, Impact::None);
    assert_eq!(
        removed_item.text,
        "end `extra` was removed, but no action or decision used it: nothing changes in the conversation."
    );
}

#[test]
fn end_that_starts_closing_service_changes_route() {
    let a = base();
    let b = with(&a, |ir| {
        ir.ends
            .iter_mut()
            .find(|end| end.id == "withdrawal")
            .expect("the end exists")
            .ends_service = true;
    });
    let list = diff(&a, &b);
    let changed = single(&list, ChangeType::EndChanged);
    assert_eq!(changed.impact, Impact::RouteChanged);
    assert_eq!(changed.target, "end:withdrawal");
    assert_eq!(
        changed.text,
        "end `withdrawal` now also closes the service: the conversation and the Case are closed when it is reached."
    );
}

#[test]
fn summary_end_changed_does_not_change_conversation() {
    let a = base();
    let b = with(&a, |ir| {
        ir.ends
            .iter_mut()
            .find(|end| end.id == "completed")
            .expect("the end exists")
            .result = Some("Visit confirmed".to_owned());
    });
    let list = diff(&a, &b);
    let changed = single(&list, ChangeType::EndChanged);
    assert_eq!(changed.impact, Impact::None);
    assert_eq!(
        changed.text,
        "the result of end `completed` changed from \"Visit scheduled\" to \"Visit confirmed\"."
    );
}

#[test]
fn special_rule_used_by_decision_changes_route_when_text_changes() {
    let with_def = |source: &str| {
        with(&base(), |ir| {
            ir.decisions.push(decision(
                "classify",
                Rule::Function {
                    name: "afinidade".to_owned(),
                },
                step("confirmation"),
                end("withdrawal", Some("Customer gave up"), false),
            ));
            ir.defs.push(Def {
                name: "afinidade".to_owned(),
                source: source.to_owned(),
            });
        })
    };
    let a = with_def("def afinidade(data):\n    return True\n");
    let b = with_def("def afinidade(data):\n    return False\n");
    let list = diff(&a, &b);
    let rule = single(&list, ChangeType::RuleChanged);
    assert_eq!(rule.impact, Impact::RouteChanged);
    assert_eq!(rule.target, "def:afinidade");
    assert_eq!(
        rule.text,
        "the text of special rule `afinidade` changed: the decisions that use it now decide with the new version."
    );
}

#[test]
fn new_special_rule_unused_does_not_change_conversation() {
    let a = base();
    let b = with(&a, |ir| {
        ir.defs.push(Def {
            name: "unused".to_owned(),
            source: "def unused(data):\n    return True\n".to_owned(),
        });
    });
    let list = diff(&a, &b);
    let new_stage = single(&list, ChangeType::RuleChanged);
    assert_eq!(new_stage.impact, Impact::None);
    assert_eq!(new_stage.target, "def:unused");
    assert_eq!(
        new_stage.text,
        "special rule `unused` is new, but no decision uses it: nothing changes in the conversation."
    );
}

#[test]
fn new_effect_in_action_fires_effect() {
    let a = base();
    let b = with(&a, |ir| {
        in_action(ir, "collect", "confirm")
            .effects
            .push(Effect::MessageToCustomer {
                text: "Visit scheduled!".to_owned(),
            });
    });
    let list = diff(&a, &b);
    let new_item = single(&list, ChangeType::NewEffect);
    assert_eq!(new_item.impact, Impact::EffectTriggered);
    assert_eq!(new_item.target, "step:collect/action:confirm");
    assert_eq!(
        new_item.text,
        "action `confirm` of step `collect` will now send to the customer: \"Visit scheduled!\"."
    );
}

#[test]
fn effect_removed_from_action_fires_effect() {
    let a = with(&base(), |ir| {
        in_action(ir, "collect", "confirm")
            .effects
            .push(Effect::MessageToCustomer {
                text: "Visit scheduled!".to_owned(),
            });
    });
    let b = base();
    let list = diff(&a, &b);
    let removed_item = single(&list, ChangeType::RemovedEffect);
    assert_eq!(removed_item.impact, Impact::EffectTriggered);
    assert_eq!(
        removed_item.text,
        "action `confirm` of step `collect` will no longer send to the customer: \"Visit scheduled!\"."
    );
}

#[test]
fn entry_effect_and_team_notice_have_own_text() {
    let a = base();
    let b = with(&a, |ir| {
        in_step(ir, "confirmation")
            .on_enter
            .push(Effect::NotifyWhatsApp {
                to: "+55 11 90000-0000".to_owned(),
                message: "New visit".to_owned(),
            });
        in_step(ir, "confirmation").on_enter.push(Effect::Forward {
            department: "Sales".to_owned(),
        });
    });
    let list = diff(&a, &b);
    assert_eq!(
        kinds(&list),
        vec![ChangeType::NewEffect, ChangeType::NewEffect]
    );
    assert_eq!(
        list[0].text,
        "on entering step `confirmation`, the flow will now send to the team, at number +55 11 90000-0000: \"New visit\"."
    );
    assert_eq!(
        list[1].text,
        "on entering step `confirmation`, the flow will now forward the service to department `Sales`."
    );
    assert!(list.iter().all(|m| m.impact == Impact::EffectTriggered));
}

#[test]
fn effect_of_new_step_without_arrival_does_not_fire() {
    let a = base();
    let b = with(&a, |ir| {
        let mut sobra = make_step("sobra", "Sobra", None, Vec::new());
        sobra.on_enter.push(Effect::MessageToCustomer {
            text: "Oi".to_owned(),
        });
        ir.steps.push(sobra);
    });
    let list = diff(&a, &b);
    assert_eq!(kinds(&list), vec![ChangeType::NewStage], "{list:#?}");
    assert_eq!(list[0].impact, Impact::None);
}

#[test]
fn effect_that_already_existed_does_not_appear_again() {
    let with_effect_1 = |ir: &mut Ir| {
        in_action(ir, "collect", "confirm")
            .effects
            .push(Effect::MessageToCustomer {
                text: "Visit scheduled!".to_owned(),
            });
    };
    let a = with(&base(), with_effect_1);
    let b = with(&a, |ir| {
        in_action(ir, "collect", "confirm")
            .effects
            .push(Effect::Forward {
                department: "Sales".to_owned(),
            });
    });
    let list = diff(&a, &b);
    assert_eq!(kinds(&list), vec![ChangeType::NewEffect], "{list:#?}");
    assert_eq!(
        list[0].text,
        "action `confirm` of step `collect` will now forward the service to department `Sales`."
    );
}

#[test]
fn trigger_changed_applies_to_new_conversations() {
    let a = base();
    let b = with(&a, |ir| {
        ir.trigger = Trigger {
            when: "When the customer asks to reschedule.".to_owned(),
            not_when: None,
            examples: Vec::new(),
        };
    });
    let list = diff(&a, &b);
    let trigger = single(&list, ChangeType::TriggerChanged);
    assert_eq!(trigger.impact, Impact::NewServices);
    assert_eq!(trigger.target, "trigger");
    assert_eq!(
        trigger.text,
        "the criteria for starting this flow changed: in new conversations, Jev now uses the new criteria."
    );
}

#[test]
fn initial_step_changed_applies_to_new_conversations() {
    let a = base();
    let b = with(&a, |ir| ir.start = "confirmation".to_owned());
    let list = diff(&a, &b);
    let beginning = single(&list, ChangeType::StartChanged);
    assert_eq!(beginning.impact, Impact::NewServices);
    assert_eq!(beginning.target, "flow");
    assert_eq!(
        beginning.text,
        "new conversations now start at step `confirmation` instead of step `collect`."
    );
}

#[test]
fn flow_name_changed_does_not_change_conversation() {
    let a = base();
    let b = with(&a, |ir| {
        ir.flow = Flow {
            id: ir.flow.id.clone(),
            name: "Book a visit".to_owned(),
            description: ir.flow.description.clone(),
        };
    });
    let list = diff(&a, &b);
    let name = single(&list, ChangeType::TextChanged);
    assert_eq!(name.impact, Impact::None);
    assert_eq!(name.target, "flow");
    assert_eq!(
        name.text,
        "the flow name changed from \"Schedule a visit\" to \"Book a visit\"."
    );
}

#[test]
fn list_order_in_large_change_is_always_same() {
    let a = base();
    let b = with(&a, |ir| {
        ir.start = "confirmation".to_owned();
        in_step(ir, "collect").fields[0].required = false;
        in_step(ir, "collect")
            .fields
            .push(field("cep", "CEP", FieldKind::Text, false, &[]));
        in_action(ir, "collect", "confirm")
            .requires
            .push("cep".to_owned());
        in_action(ir, "collect", "confirm").goes_to =
            end("completed", Some("Visit scheduled"), false);
        ir.steps.retain(|step| step.id != "confirmation");
    });
    let list = diff(&a, &b);
    assert_eq!(
        kinds(&list),
        vec![
            ChangeType::StartChanged,
            ChangeType::FieldNoLongerRequired,
            ChangeType::NewField,
            ChangeType::ActionNowRequires,
            ChangeType::DestinationChanged,
            ChangeType::RemovedStage,
        ]
    );
    assert_eq!(list, diff(&a, &b), "two calls give the same list");
}

fn send_component(id: &str) -> Component {
    Component::SendDocument {
        id: id.to_owned(),
        name: "Send document".to_owned(),
        document: "file_proposal".to_owned(),
        message: Some("Here it is.".to_owned()),
        values: vec![
            DocumentValue {
                field: "name".to_owned(),
                source: DocumentSource::Collected {
                    path: "collect.address".to_owned(),
                },
            },
            DocumentValue {
                field: "plan".to_owned(),
                source: DocumentSource::CollectedEquals {
                    path: "collect.period".to_owned(),
                    value: "morning".to_owned(),
                },
            },
            DocumentValue {
                field: "validity".to_owned(),
                source: DocumentSource::Fixed {
                    value: "30 days".to_owned(),
                },
            },
            DocumentValue {
                field: "accepted".to_owned(),
                source: DocumentSource::FixedMark { value: true },
            },
            DocumentValue {
                field: "notes".to_owned(),
                source: DocumentSource::Blank,
            },
        ],
        goes_to: step("confirmation"),
    }
}

#[test]
fn new_component_without_arrival_does_not_change_conversation() {
    let a = base();
    let b = with(&a, |ir| {
        ir.components.push(send_component("send_proposal"));
    });
    let list = diff(&a, &b);
    assert_eq!(list.len(), 1, "{list:#?}");
    let change = single(&list, ChangeType::NewComponent);
    assert_eq!(change.impact, Impact::None);
    assert_eq!(change.target, "component:send_proposal");
    assert_eq!(
        change.text,
        "component `send_proposal` (Send document) is new, but no action, decision or component leads to it: nothing changes in the conversation."
    );
}

#[test]
fn new_component_receiving_arrival_changes_route() {
    let a = base();
    let b = with(&a, |ir| {
        ir.components.push(send_component("send_proposal"));
        in_action(ir, "collect", "confirm").goes_to = Destination::Component {
            id: "send_proposal".to_owned(),
        };
    });
    let list = diff(&a, &b);
    let change = single(&list, ChangeType::NewComponent);
    assert_eq!(change.impact, Impact::RouteChanged);
    assert_eq!(
        change.text,
        "component `send_proposal` (Send document) is new and is already the destination of some action, decision or component: new conversations go through it."
    );
    let destination = single(&list, ChangeType::DestinationChanged);
    assert_eq!(destination.impact, Impact::RouteChanged);
    assert!(destination.text.contains("component `send_proposal`"));
}

#[test]
fn component_changes_document_message_values_and_destination() {
    let a = with(&base(), |ir| {
        ir.components.push(send_component("send_proposal"));
    });
    let b = with(&a, |ir| {
        let Component::SendDocument {
            name,
            document,
            message,
            values,
            goes_to,
            ..
        } = &mut ir.components[0];
        *name = "Send proposal".to_owned();
        *document = "file_other".to_owned();
        *message = Some("New message.".to_owned());
        values[2].source = DocumentSource::Fixed {
            value: "60 days".to_owned(),
        };
        *goes_to = end("completed", Some("Visit scheduled"), false);
    });
    let list = diff(&a, &b);
    let kinds: Vec<ChangeType> = kinds(&list);
    assert_eq!(
        kinds,
        vec![
            ChangeType::TextChanged,
            ChangeType::DocumentChanged,
            ChangeType::TextChanged,
            ChangeType::ValuesChanged,
            ChangeType::DestinationChanged,
        ],
        "{list:#?}"
    );
    assert_eq!(list[0].impact, Impact::None);
    assert_eq!(list[1].impact, Impact::EffectTriggered);
    assert_eq!(list[1].target, "component:send_proposal/document");
    assert_eq!(list[2].impact, Impact::EffectTriggered);
    assert_eq!(list[2].target, "component:send_proposal/message");
    assert_eq!(list[3].impact, Impact::EffectTriggered);
    assert_eq!(list[3].target, "component:send_proposal/values");
    assert_eq!(list[4].impact, Impact::RouteChanged);
    assert_eq!(list[4].target, "component:send_proposal");
    assert!(list[4].text.contains("end `completed`"));
}

#[test]
fn components_round_trip_through_json_without_a_change() {
    let a = with(&base(), |ir| {
        ir.components.push(send_component("send_proposal"));
    });
    let restored = Ir::from_json(&a.to_json()).expect("the stored IR reads back");
    assert_eq!(a, restored);
    assert!(diff(&a, &restored).is_empty());
    let json = a.to_json();
    assert!(json.contains("\"components\":[{"));
    assert!(json.contains("\"kind\":\"send_document\""));
    assert!(json.contains("\"kind\":\"fixed_mark\",\"value\":true"));
}
