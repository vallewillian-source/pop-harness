use std::collections::BTreeSet;

use poph_flows::availability;
use poph_flows::ir::{
    Action, Component, Decision, Destination, End, Field, Flow, Ir, Rule, Step, Trigger,
};
use poph_types::FieldKind;

fn text_field(id: &str, required: bool) -> Field {
    Field {
        id: id.to_owned(),
        label: id.to_owned(),
        kind: FieldKind::Text,
        required,
        options: Vec::new(),
        help: None,
    }
}

fn action(id: &str, requires: &[&str], goes_to: Destination) -> Action {
    Action {
        id: id.to_owned(),
        label: id.to_owned(),
        requires: requires
            .iter()
            .map(|required| required.to_string())
            .collect(),
        actor: None,
        goes_to,
        effects: Vec::new(),
    }
}

fn step(id: &str, fields: Vec<Field>, actions: Vec<Action>) -> Step {
    Step {
        id: id.to_owned(),
        name: id.to_owned(),
        instruction: None,
        action_actors: Vec::new(),
        fields,
        actions,
        on_enter: Vec::new(),
    }
}

fn decision(id: &str, then: Destination, otherwise: Destination) -> Decision {
    Decision {
        id: id.to_owned(),
        condition: Rule::Empty {
            field: "entry.name".to_owned(),
        },
        then,
        otherwise,
    }
}

fn send(id: &str, goes_to: Destination) -> Component {
    Component::SendDocument {
        id: id.to_owned(),
        name: id.to_owned(),
        document: "file_1".to_owned(),
        message: None,
        values: Vec::new(),
        goes_to,
    }
}

fn step_dest(id: &str) -> Destination {
    Destination::Step { id: id.to_owned() }
}

fn component_dest(id: &str) -> Destination {
    Destination::Component { id: id.to_owned() }
}

fn end_dest() -> Destination {
    Destination::End {
        id: "done".to_owned(),
        result: Some("Done".to_owned()),
        ends_service: true,
    }
}

fn flow_ir(
    start: &str,
    steps: Vec<Step>,
    decisions: Vec<Decision>,
    components: Vec<Component>,
) -> Ir {
    Ir {
        schema_version: 1,
        flow: Flow {
            id: "doc_flow".to_owned(),
            name: "Document flow".to_owned(),
            description: None,
        },
        trigger: Trigger {
            when: "The customer wants the document.".to_owned(),
            not_when: None,
            examples: vec!["send the document".to_owned()],
        },
        start: start.to_owned(),
        steps,
        decisions,
        components,
        ends: vec![End {
            id: "done".to_owned(),
            result: Some("Done".to_owned()),
            ends_service: true,
        }],
        defs: Vec::new(),
    }
}

fn paths(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|item| item.to_string()).collect()
}

#[test]
fn single_path_guarantees_only_what_the_exit_action_requires() {
    let ir = flow_ir(
        "collect",
        vec![step(
            "collect",
            vec![text_field("name", false), text_field("notes", true)],
            vec![action("next", &["name"], component_dest("send_doc"))],
        )],
        vec![],
        vec![send("send_doc", end_dest())],
    );
    let result = availability(&ir);
    let send_doc = &result["send_doc"];
    assert!(send_doc.reachable);
    assert_eq!(send_doc.guaranteed, paths(&["collect.name"]));
    assert_eq!(send_doc.possible, paths(&["collect.name", "collect.notes"]));
    assert!(send_doc.is_guaranteed("collect.name"));
    assert!(!send_doc.is_guaranteed("collect.notes"));
    assert!(send_doc.is_possible("collect.notes"));
}

#[test]
fn branch_with_data_on_one_side_is_possible_not_guaranteed() {
    let ir = flow_ir(
        "entry",
        vec![
            step(
                "entry",
                vec![text_field("name", false)],
                vec![action("next", &[], step_dest("check"))],
            ),
            step(
                "step_a",
                vec![text_field("extra", false)],
                vec![action("next", &["extra"], component_dest("send_doc"))],
            ),
            step(
                "step_b",
                vec![],
                vec![action("next", &[], component_dest("send_doc"))],
            ),
        ],
        vec![decision("check", step_dest("step_a"), step_dest("step_b"))],
        vec![send("send_doc", end_dest())],
    );
    let result = availability(&ir);
    let send_doc = &result["send_doc"];
    assert!(send_doc.reachable);
    assert_eq!(send_doc.possible, paths(&["entry.name", "step_a.extra"]));
    assert_eq!(send_doc.guaranteed, BTreeSet::new());
    assert!(send_doc.is_possible("step_a.extra"));
    assert!(!send_doc.is_guaranteed("step_a.extra"));
    assert!(!send_doc.is_guaranteed("entry.name"));
}

#[test]
fn branch_where_every_path_requires_the_field_guarantees_it() {
    let ir = flow_ir(
        "entry",
        vec![
            step(
                "entry",
                vec![text_field("name", false)],
                vec![action("next", &["name"], step_dest("check"))],
            ),
            step(
                "step_a",
                vec![text_field("x", false)],
                vec![action("next", &[], component_dest("send_doc"))],
            ),
            step(
                "step_b",
                vec![text_field("y", false)],
                vec![action("next", &[], component_dest("send_doc"))],
            ),
        ],
        vec![decision("check", step_dest("step_a"), step_dest("step_b"))],
        vec![send("send_doc", end_dest())],
    );
    let result = availability(&ir);
    let send_doc = &result["send_doc"];
    assert_eq!(send_doc.guaranteed, paths(&["entry.name"]));
    assert_eq!(
        send_doc.possible,
        paths(&["entry.name", "step_a.x", "step_b.y"])
    );
}

#[test]
fn optional_step_field_is_possible_not_guaranteed() {
    let ir = flow_ir(
        "entry",
        vec![
            step(
                "entry",
                vec![text_field("name", false)],
                vec![action("next", &["name"], step_dest("check"))],
            ),
            step(
                "opt_step",
                vec![text_field("extra", false)],
                vec![action("next", &["extra"], component_dest("send_doc"))],
            ),
            step(
                "plain",
                vec![],
                vec![action("next", &[], component_dest("send_doc"))],
            ),
        ],
        vec![decision("check", step_dest("opt_step"), step_dest("plain"))],
        vec![send("send_doc", end_dest())],
    );
    let result = availability(&ir);
    let send_doc = &result["send_doc"];
    assert_eq!(send_doc.guaranteed, paths(&["entry.name"]));
    assert_eq!(send_doc.possible, paths(&["entry.name", "opt_step.extra"]));
    assert!(send_doc.is_possible("opt_step.extra"));
    assert!(!send_doc.is_guaranteed("opt_step.extra"));
}

#[test]
fn cycle_back_to_the_collecting_step_keeps_the_guarantee() {
    let ir = flow_ir(
        "collect",
        vec![step(
            "collect",
            vec![text_field("name", false)],
            vec![action("next", &["name"], component_dest("send_doc"))],
        )],
        vec![],
        vec![send("send_doc", step_dest("collect"))],
    );
    let result = availability(&ir);
    let send_doc = &result["send_doc"];
    assert!(send_doc.reachable);
    assert_eq!(send_doc.guaranteed, paths(&["collect.name"]));
    assert_eq!(send_doc.possible, paths(&["collect.name"]));
}

#[test]
fn revisited_step_in_a_loop_keeps_what_every_pass_requires() {
    let ir = flow_ir(
        "entry",
        vec![
            step(
                "entry",
                vec![text_field("name", false)],
                vec![action("next", &["name"], step_dest("loop_step"))],
            ),
            step(
                "loop_step",
                vec![text_field("count", false)],
                vec![action("next", &["count"], step_dest("check"))],
            ),
        ],
        vec![decision(
            "check",
            step_dest("loop_step"),
            component_dest("send_doc"),
        )],
        vec![send("send_doc", end_dest())],
    );
    let result = availability(&ir);
    let send_doc = &result["send_doc"];
    assert!(send_doc.reachable);
    assert_eq!(
        send_doc.guaranteed,
        paths(&["entry.name", "loop_step.count"])
    );
    assert_eq!(send_doc.possible, paths(&["entry.name", "loop_step.count"]));
}

#[test]
fn two_documents_in_sequence_share_the_guaranteed_data() {
    let ir = flow_ir(
        "collect",
        vec![step(
            "collect",
            vec![text_field("name", false), text_field("plan", false)],
            vec![action(
                "next",
                &["name", "plan"],
                component_dest("send_one"),
            )],
        )],
        vec![],
        vec![
            send("send_one", component_dest("send_two")),
            send("send_two", end_dest()),
        ],
    );
    let result = availability(&ir);
    assert_eq!(result.len(), 2);
    for id in ["send_one", "send_two"] {
        let component = &result[id];
        assert!(component.reachable, "{id}");
        assert_eq!(
            component.guaranteed,
            paths(&["collect.name", "collect.plan"]),
            "{id}"
        );
        assert_eq!(
            component.possible,
            paths(&["collect.name", "collect.plan"]),
            "{id}"
        );
    }
}

#[test]
fn field_collected_only_after_the_component_is_not_available() {
    let ir = flow_ir(
        "collect",
        vec![
            step(
                "collect",
                vec![text_field("name", false)],
                vec![action("next", &["name"], component_dest("send_doc"))],
            ),
            step(
                "confirm",
                vec![text_field("signature", false)],
                vec![action("done", &[], end_dest())],
            ),
        ],
        vec![],
        vec![send("send_doc", step_dest("confirm"))],
    );
    let result = availability(&ir);
    let send_doc = &result["send_doc"];
    assert_eq!(send_doc.possible, paths(&["collect.name"]));
    assert_eq!(send_doc.guaranteed, paths(&["collect.name"]));
    assert!(!send_doc.is_possible("confirm.signature"));
}

#[test]
fn unreachable_component_has_no_availability() {
    let ir = flow_ir(
        "collect",
        vec![
            step(
                "collect",
                vec![text_field("name", false)],
                vec![action("done", &[], end_dest())],
            ),
            step(
                "detour",
                vec![text_field("signature", false)],
                vec![action("next", &[], component_dest("send_doc"))],
            ),
        ],
        vec![],
        vec![send("send_doc", end_dest())],
    );
    let result = availability(&ir);
    let send_doc = &result["send_doc"];
    assert!(!send_doc.reachable);
    assert_eq!(send_doc.guaranteed, BTreeSet::new());
    assert_eq!(send_doc.possible, BTreeSet::new());
}

#[test]
fn component_as_start_has_no_availability() {
    let ir = flow_ir(
        "send_doc",
        vec![step(
            "collect",
            vec![text_field("name", false)],
            vec![action("next", &["name"], component_dest("send_doc"))],
        )],
        vec![],
        vec![send("send_doc", end_dest())],
    );
    let result = availability(&ir);
    let send_doc = &result["send_doc"];
    assert!(!send_doc.reachable);
    assert_eq!(send_doc.guaranteed, BTreeSet::new());
    assert_eq!(send_doc.possible, BTreeSet::new());
}
