use std::collections::BTreeSet;

use poph_flows::{
    Code, Department, Diagnostic, Ir, Limits, compile, resolve_departments, validate,
};
use serde_json::{Value, json};

fn golden(name: &str) -> Value {
    let path = format!(
        "{}/../../tests/flows/ir/{name}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn ir(value: &Value) -> Ir {
    Ir::from_json(&value.to_string()).expect("the mutated IR is still valid JSON")
}

fn codes(diagnostics: &[Diagnostic]) -> BTreeSet<Code> {
    diagnostics.iter().map(|d| d.code).collect()
}

#[test]
fn three_golden_irs_have_no_diagnostic() {
    for name in ["schedule_visit", "triage_support", "confirm_delivery"] {
        let diagnostic = validate(&ir(&golden(name)));
        assert!(
            diagnostic.is_empty(),
            "{name} has a diagnostic: {diagnostic:?}"
        );
    }
}

struct Case {
    name: &'static str,
    base: &'static str,
    code: Code,
    mutation: fn(&mut Value),
    passage: &'static str,
}

fn field(id: &str) -> Value {
    json!({"id": id, "label": "Extra", "kind": "text", "required": false, "options": [], "help": null})
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "two steps with the same id",
            base: "confirm_delivery",
            code: Code::DuplicateId,
            mutation: |v| v["steps"][1]["id"] = json!("identification"),
            passage: "steps[1]",
        },
        Case {
            name: "two fields with the same id in the step",
            base: "confirm_delivery",
            code: Code::DuplicateId,
            mutation: |v| v["steps"][2]["fields"] = json!([field("extra"), field("extra")]),
            passage: "fields[1]",
        },
        Case {
            name: "two ends with the same id",
            base: "confirm_delivery",
            code: Code::DuplicateId,
            mutation: |v| {
                let first_result = v["ends"][0].clone();
                v["ends"][1] = first_result;
            },
            passage: "ends[1]",
        },
        Case {
            name: "an action that goes to a missing step",
            base: "confirm_delivery",
            code: Code::UnknownDestination,
            mutation: |v| v["steps"][0]["actions"][0]["goes_to"]["id"] = json!("does_not_exist"),
            passage: "> goes_to",
        },
        Case {
            name: "a start that is not a step",
            base: "confirm_delivery",
            code: Code::UnknownDestination,
            mutation: |v| v["start"] = json!("does_not_exist"),
            passage: "start",
        },
        Case {
            name: "a decision that goes to a missing decision",
            base: "triage_support",
            code: Code::UnknownDestination,
            mutation: |v| {
                v["decisions"][0]["then"] = json!({"kind": "decision", "id": "does_not_exist"})
            },
            passage: "> then",
        },
        Case {
            name: "a destination to an end not declared in ends",
            base: "confirm_delivery",
            code: Code::UnknownDestination,
            mutation: |v| v["steps"][1]["actions"][0]["goes_to"]["id"] = json!("other_end"),
            passage: "> goes_to",
        },
        Case {
            name: "the same end with a result different from the declared one",
            base: "confirm_delivery",
            code: Code::DivergentEnd,
            mutation: |v| v["ends"][0]["result"] = json!("Something else"),
            passage: "> goes_to",
        },
        Case {
            name: "requires a field the step does not have",
            base: "confirm_delivery",
            code: Code::UnknownRequirement,
            mutation: |v| v["steps"][0]["actions"][0]["requires"] = json!(["zip"]),
            passage: "> requires",
        },
        Case {
            name: "an option field with a single option",
            base: "confirm_delivery",
            code: Code::InvalidOptions,
            mutation: |v| v["steps"][1]["fields"][0]["options"] = json!(["yes"]),
            passage: "fields[0]",
        },
        Case {
            name: "a text field with options",
            base: "confirm_delivery",
            code: Code::InvalidOptions,
            mutation: |v| v["steps"][0]["fields"][0]["options"] = json!(["yes", "no"]),
            passage: "fields[0]",
        },
        Case {
            name: "an action of an actor the step does not allow",
            base: "confirm_delivery",
            code: Code::InvalidRuleOrActor,
            mutation: |v| v["steps"][0]["actions"][0]["actor"] = json!("attendant"),
            passage: "> actor",
        },
        Case {
            name: "a decision that calls a missing def",
            base: "triage_support",
            code: Code::InvalidRuleOrActor,
            mutation: |v| {
                v["decisions"][0]["condition"]["args"][1]["name"] = json!("does_not_exist")
            },
            passage: "decisions[0] (id \"classify\") > condition",
        },
        Case {
            name: "a rule that compares a field without a step",
            base: "triage_support",
            code: Code::MalformedCombinator,
            mutation: |v| {
                v["decisions"][0]["condition"] =
                    json!({"kind": "equal", "field": "no_dot", "value": "yes"})
            },
            passage: " > condition",
        },
        Case {
            name: "a rule that compares a missing field",
            base: "triage_support",
            code: Code::UnknownField,
            mutation: |v| {
                v["decisions"][0]["condition"] =
                    json!({"kind": "equal", "field": "report.missing", "value": "yes"})
            },
            passage: " > condition",
        },
        Case {
            name: "a decision that points to itself",
            base: "triage_support",
            code: Code::DecisionCycle,
            mutation: |v| {
                v["decisions"][0]["otherwise"] = json!({"kind": "decision", "id": "classify"})
            },
            passage: "decisions[0] (id \"classify\")",
        },
        Case {
            name: "a flow above the node ceiling",
            base: "schedule_visit",
            code: Code::NodeLimit,
            mutation: |v| {
                let model = v["steps"][0].clone();
                let list = v["steps"].as_array_mut().expect("steps is a list");
                for i in 0..60 {
                    let mut new_stage = model.clone();
                    new_stage["id"] = json!(format!("extra_{i}"));
                    list.push(new_stage);
                }
            },
            passage: "flow (id",
        },
        Case {
            name: "a step without an action",
            base: "confirm_delivery",
            code: Code::StageWithoutAction,
            mutation: |v| v["steps"][2]["actions"] = json!([]),
            passage: "steps[2]",
        },
        Case {
            name: "an unreachable step",
            base: "confirm_delivery",
            code: Code::Unreachable,
            mutation: |v| {
                let mut new_stage = v["steps"][0].clone();
                new_stage["id"] = json!("solta");
                new_stage["name"] = json!("Solta");
                new_stage["actions"][0]["id"] = json!("leave");
                new_stage["actions"][0]["goes_to"] = json!({"kind": "end", "id": "completed", "result": "Delivery confirmed", "ends_service": true});
                v["steps"].as_array_mut().expect("list").push(new_stage);
            },
            passage: "steps[3]",
        },
        Case {
            name: "a field nobody uses",
            base: "confirm_delivery",
            code: Code::UnusedField,
            mutation: |v| v["steps"][2]["fields"] = json!([field("extra")]),
            passage: "fields[0]",
        },
        Case {
            name: "a comparison with a value outside the options",
            base: "triage_support",
            code: Code::OutsideOptions,
            mutation: |v| {
                v["decisions"][0]["condition"] =
                    json!({"kind": "equal", "field": "report.affects_now", "value": "maybe"})
            },
            passage: " > condition",
        },
        Case {
            name: "a condition that always gives the same result",
            base: "triage_support",
            code: Code::ContradictoryCondition,
            mutation: |v| {
                v["decisions"][0]["condition"] = json!({
                    "kind": "all_of",
                    "args": [
                        {"kind": "equal", "field": "report.affects_now", "value": "yes"},
                        {"kind": "different", "field": "report.affects_now", "value": "yes"}
                    ]
                })
            },
            passage: " > condition",
        },
        Case {
            name: "greater on a field that is not a number",
            base: "triage_support",
            code: Code::TextComparison,
            mutation: |v| {
                v["decisions"][0]["condition"] =
                    json!({"kind": "greater", "field": "report.summary", "value": "10"})
            },
            passage: " > condition",
        },
        Case {
            name: "a def no decision uses",
            base: "triage_support",
            code: Code::UnusedDef,
            mutation: |v| {
                v["decisions"][0]["condition"] =
                    json!({"kind": "equal", "field": "report.affects_now", "value": "yes"})
            },
            passage: "defs[0] (name \"serious_problem\")",
        },
        Case {
            name: "a message with an invalid format variable",
            base: "confirm_delivery",
            code: Code::InvalidVariable,
            mutation: |v| v["steps"][1]["on_enter"][0]["text"] = json!("Hello {client.name}"),
            passage: "steps[1] (id \"confirmation\") > on_enter[0] > text",
        },
        Case {
            name: "a message with a missing field variable",
            base: "confirm_delivery",
            code: Code::VariableWithoutField,
            mutation: |v| {
                v["steps"][1]["on_enter"][0]["text"] =
                    json!("I will confirm order {identification.missing}.")
            },
            passage: "steps[1] (id \"confirmation\") > on_enter[0] > text",
        },
        Case {
            name: "on_enter with a variable of the step itself",
            base: "confirm_delivery",
            code: Code::VariableFromOwnStep,
            mutation: |v| {
                v["steps"][1]["on_enter"][0]["text"] =
                    json!("Was the delivery received? {confirmation.received}")
            },
            passage: "steps[1] (id \"confirmation\") > on_enter[0] > text",
        },
        Case {
            name: "the `not_` combinator with two conditions",
            base: "triage_support",
            code: Code::MalformedCombinator,
            mutation: |v| {
                v["decisions"][0]["condition"] = json!({
                    "kind": "not_",
                    "args": [
                        {"kind": "equal", "field": "report.affects_now", "value": "yes"},
                        {"kind": "equal", "field": "report.summary", "value": "x"}
                    ]
                })
            },
            passage: "decisions[0] (id \"classify\") > condition",
        },
    ]
}

#[test]
fn each_code_semantic_catches_ir_outside() {
    let mut seen: BTreeSet<Code> = BTreeSet::new();
    let mut failures: Vec<String> = Vec::new();
    for case in cases() {
        let mut value = golden(case.base);
        (case.mutation)(&mut value);
        let diagnostic = validate(&ir(&value));
        let Some(finding) = diagnostic.iter().find(|d| d.code == case.code) else {
            failures.push(format!(
                "{}: {} did not appear (has {:?})",
                case.name,
                case.code,
                codes(&diagnostic)
            ));
            continue;
        };
        let path = finding.path().unwrap_or("<no path>");
        if !path.contains(case.passage) {
            failures.push(format!(
                "{}: path `{path}` does not contain `{}`",
                case.name, case.passage
            ));
        }
        if finding.line().is_some() || finding.column().is_some() {
            failures.push(format!(
                "{}: {} came with line {:?} and column {:?}",
                case.name,
                case.code,
                finding.line(),
                finding.column()
            ));
        }
        seen.insert(case.code);
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
    for required in [
        Code::DuplicateId,
        Code::UnknownDestination,
        Code::DivergentEnd,
        Code::UnknownRequirement,
        Code::InvalidOptions,
        Code::InvalidRuleOrActor,
        Code::MalformedCombinator,
        Code::UnknownField,
        Code::DecisionCycle,
        Code::NodeLimit,
        Code::StageWithoutAction,
        Code::Unreachable,
        Code::UnusedField,
        Code::OutsideOptions,
        Code::ContradictoryCondition,
        Code::TextComparison,
        Code::UnusedDef,
        Code::InvalidVariable,
        Code::VariableWithoutField,
        Code::VariableFromOwnStep,
    ] {
        assert!(
            seen.contains(&required),
            "{required} without an external IR case"
        );
    }
}

#[test]
fn diagnostics_and_nodes_order_does_not_change_between_calls() {
    let mut value = golden("confirm_delivery");
    value["steps"][0]["actions"][0]["requires"] = json!(["order", "zip"]);
    value["steps"][1]["fields"][0]["options"] = json!(["yes"]);
    value["steps"][2]["actions"] = json!([]);

    let first_pass = validate(&ir(&value));
    let second_pass = validate(&ir(&value));
    assert_eq!(
        first_pass, second_pass,
        "the same IR has to give the same list"
    );

    let codes: Vec<Code> = first_pass.iter().map(|d| d.code).collect();
    assert_eq!(
        codes,
        vec![
            Code::UnknownRequirement,
            Code::InvalidOptions,
            Code::StageWithoutAction,
        ],
        "the diagnostics come out in the order of the IR nodes: {first_pass:?}"
    );
    let paths: Vec<&str> = first_pass.iter().map(|d| d.path().unwrap_or("")).collect();
    assert!(paths[0].starts_with("steps[0]"), "{paths:?}");
    assert!(paths[1].starts_with("steps[1]"), "{paths:?}");
    assert!(paths[2].starts_with("steps[2]"), "{paths:?}");
}

#[test]
fn validator_agrees_with_compiler_notices() {
    for (code, source) in [
        (
            Code::StageWithoutAction,
            script("", "[]", ""),
        ),
        (
            Code::UnusedField,
            script(
                "field(\"name\", \"Nome\"), field(\"extra\", \"Extra\")",
                "[action(\"next\", \"Next\", requires = [\"name\"], goes_to = end(\"ready\"))]",
                "",
            ),
        ),
        (
            Code::OutsideOptions,
            [
                script(
                    "field(\"period\", \"Period\", kind = \"option\", options = [\"morning\", \"tarde\"])",
                    "[action(\"next\", \"Next\", goes_to = end(\"ready\"))]",
                    "",
                ),
                decision("equal(\"entry.period\", \"night\")"),
            ]
            .concat(),
        ),
        (
            Code::ContradictoryCondition,
            [
                script(
                    "field(\"period\", \"Period\", kind = \"option\", options = [\"morning\", \"tarde\"])",
                    "[action(\"next\", \"Next\", goes_to = end(\"ready\"))]",
                    "",
                ),
                decision(
                    "all_of(equal(\"entry.period\", \"morning\"), different(\"entry.period\", \"morning\"))",
                ),
            ]
            .concat(),
        ),
        (
            Code::TextComparison,
            [
                script(
                    "field(\"name\", \"Nome\")",
                    "[action(\"next\", \"Next\", goes_to = end(\"ready\"))]",
                    "",
                ),
                decision("greater(\"entry.name\", \"10\")"),
            ]
            .concat(),
        ),
        (
            Code::UnusedDef,
            format!(
                "{}def serious_problem(data):\n    return True\n",
                script(
                    "field(\"name\", \"Nome\")",
                    "[action(\"next\", \"Next\", requires = [\"name\"], goes_to = end(\"ready\"))]",
                    "",
                )
            ),
        ),
        (
            Code::ActorWithoutAction,
            script(
                "field(\"name\", \"Nome\")",
                "[action(\"next\", \"Next\", requires = [\"name\"], actor = \"agent\", goes_to = end(\"ready\"))]",
                "actors = [\"agent\", \"attendant\"],",
            ),
        ),
        (
            Code::VariableWithoutField,
            script(
                "field(\"name\", \"Nome\")",
                "[action(\"next\", \"Next\", requires = [\"name\"], goes_to = end(\"ready\"))]",
                "on_enter = [message_to_customer(\"Hello, {entry.missing}.\")],",
            ),
        ),
        (
            Code::VariableFromOwnStep,
            script(
                "field(\"name\", \"Nome\")",
                "[action(\"next\", \"Next\", requires = [\"name\"], goes_to = end(\"ready\"))]",
                "on_enter = [message_to_customer(\"Hello, {entry.name}.\")],",
            ),
        ),
        (
            Code::Unreachable,
            [
                script(
                    "field(\"name\", \"Nome\")",
                    "[action(\"next\", \"Next\", requires = [\"name\"], goes_to = end(\"ready\"))]",
                    "",
                ),
                "step(id = \"loose\", name = \"Loose\", actions = [action(\"leave\", \"Leave\", goes_to = end(\"ready\"))])\n".to_owned(),
            ]
            .concat(),
        ),
    ] {
        let compiled = compile(&source, &Limits::default());
        assert!(
            compiled.ir.is_some(),
            "{code}: the test script has to generate IR; diagnostics: {:?}",
            compiled.diagnostics
        );
        assert!(
            codes(&compiled.diagnostics).contains(&code),
            "{code}: the compiler did not emit (has {:?})",
            codes(&compiled.diagnostics)
        );
        let of_ir = validate(compiled.ir.as_ref().expect("IR"));
        assert!(
            codes(&of_ir).contains(&code),
            "{code}: the validator did not emit on the IR (has {:?})",
            codes(&of_ir)
        );
    }
}

fn script(fields: &str, actions: &str, extra_step: &str) -> String {
    format!(
        r#"flow(
    id = "test",
    name = "Test",
    start = "entry",
    trigger = trigger(
        when = "The customer wants to test.",
        not_when = "The customer does not want to test.",
        examples = ["I want to test"],
    ),
)

step(
    id = "entry",
    name = "Entry",
    {extra_step}
    fields = [{fields}],
    actions = {actions},
)
"#
    )
}

fn decision(rule: &str) -> String {
    format!(
        "decision(id = \"choice\", condition = {rule}, then = \"entry\", otherwise = \"entry\")\n"
    )
}

fn forwards_for_department(name: &str) -> Ir {
    let mut value = golden("confirm_delivery");
    value["steps"][2]["actions"][0]["effects"][0]["department"] = json!(name);
    ir(&value)
}

#[test]
fn maps_mentioned_department_to_org_id() {
    let flow = ir(&golden("confirm_delivery"));
    let departments = vec![Department {
        id: "dep_logistica".to_owned(),
        name: "Logistics".to_owned(),
    }];
    let (resolutions, diagnostics) = resolve_departments(&flow, &departments);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(
        resolutions,
        vec![poph_flows::Resolution {
            name: "Logistics".to_owned(),
            department_id: Some("dep_logistica".to_owned()),
        }]
    );
}

#[test]
fn department_org_lacks_becomes_flx65_notice_without_id() {
    let flow = ir(&golden("confirm_delivery"));
    let (resolutions, diagnostics) = resolve_departments(
        &flow,
        &[Department {
            id: "dep_x".to_owned(),
            name: "Financial".to_owned(),
        }],
    );
    assert_eq!(resolutions.len(), 1);
    assert_eq!(resolutions[0].name, "Logistics");
    assert_eq!(resolutions[0].department_id, None);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code, Code::UnknownDepartment);
    assert!(
        !diagnostics[0].is_error(),
        "FLX65 is a warning, not an error"
    );
    assert!(
        diagnostics[0]
            .path()
            .is_some_and(|path| path.contains("steps[2] (id \"loss\") > actions[0] > effects[0]")),
        "{:?}",
        diagnostics[0].path()
    );
    assert!(diagnostics[0].message.contains("Logistics"));
}

#[test]
fn repeated_name_in_org_becomes_notice_and_does_not_resolve() {
    let flow = ir(&golden("confirm_delivery"));
    let departments = vec![
        Department {
            id: "dep_1".to_owned(),
            name: "Logistics".to_owned(),
        },
        Department {
            id: "dep_2".to_owned(),
            name: " logistics".to_owned(),
        },
    ];
    let (resolutions, diagnostics) = resolve_departments(&flow, &departments);
    assert_eq!(resolutions[0].department_id, None);
    assert_eq!(diagnostics.len(), 1);
    assert!(
        diagnostics[0].message.contains("2 departments"),
        "{:?}",
        diagnostics[0].message
    );
}

#[test]
fn matching_ignores_case_and_spaces_but_not_accent() {
    let flow = forwards_for_department("  LOGISTICS ");
    let (resolutions, diagnostics) = resolve_departments(
        &flow,
        &[Department {
            id: "dep_1".to_owned(),
            name: "Logistics".to_owned(),
        }],
    );
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(resolutions[0].department_id.as_deref(), Some("dep_1"));
    let flow = forwards_for_department("Cafe");
    let (resolutions, diagnostics) = resolve_departments(
        &flow,
        &[Department {
            id: "dep_1".to_owned(),
            name: "Caf\u{e9}".to_owned(),
        }],
    );
    assert_eq!(resolutions[0].department_id, None);
    assert_eq!(diagnostics.len(), 1);
}

#[test]
fn flow_without_forwarding_has_no_effect_and_does_not_warn() {
    let (resolutions, diagnostics) = resolve_departments(&ir(&golden("schedule_visit")), &[]);
    assert!(resolutions.is_empty());
    assert!(diagnostics.is_empty());
}

#[test]
fn valid_variable_does_not_become_notice() {
    let mut value = golden("confirm_delivery");
    value["steps"][1]["on_enter"][0]["text"] =
        json!("Order {identification.order} from the client {client.peer} (case {case.id}).");
    value["steps"][1]["actions"][0]["effects"][0]["message"] =
        json!("Order {identification.order} delivered to {client.peer}.");
    let diagnostic = validate(&ir(&value));
    assert!(diagnostic.is_empty(), "{diagnostic:?}");
}

#[test]
fn name_mentioned_twice_appears_once() {
    let mut value = golden("confirm_delivery");
    value["steps"][0]["on_enter"] = json!([{"kind": "forward", "department": "Logistics"}]);
    let flow = ir(&value);
    let (resolutions, diagnostics) = resolve_departments(
        &flow,
        &[Department {
            id: "dep_1".to_owned(),
            name: "Logistics".to_owned(),
        }],
    );
    assert_eq!(resolutions.len(), 1, "{resolutions:?}");
    assert_eq!(resolutions[0].department_id.as_deref(), Some("dep_1"));
    assert!(diagnostics.is_empty());
    let (resolutions, _) = resolve_departments(&flow, &[]);
    assert_eq!(resolutions.len(), 1);
}

#[test]
fn all_codes_are_documented() {
    let path = format!(
        "{}/../../docs/reference/flow-language.md",
        env!("CARGO_MANIFEST_DIR")
    );
    let document = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    let missing: Vec<&str> = Code::ALL
        .iter()
        .filter(|code| !document.contains(code.as_text()))
        .map(|code| code.as_text())
        .collect();
    assert!(
        missing.is_empty(),
        "code outside §10 of flow-language.md: {missing:?}"
    );
}

fn schedule_script() -> &'static str {
    r#"flow(
    id = "schedule",
    name = "Schedule",
    start = "entry",
    trigger = trigger(
        when = "The customer wants to schedule.",
        not_when = "The customer does not want to schedule.",
        examples = ["I want to schedule"],
    ),
)

step(
    id = "entry",
    name = "Entry",
    fields = [
        field("data", "Data", required = True),
        field("end", "End"),
        field("address", "Address"),
        field("executor", "Executor"),
    ],
    actions = [action(
        "next",
        "Next",
        requires = ["data", "end", "address", "executor"],
        effects = [sync_calendar(
            "create",
            start = "{entry.data}",
            end = "{entry.end}",
            title = "Visit {case.id}",
            location = "{entry.address}",
            executor = "{entry.executor}",
        )],
        goes_to = "reschedule",
    )],
)

step(
    id = "reschedule",
    name = "Reschedule",
    on_enter = [sync_calendar("update", start = "{entry.data}")],
    actions = [action("close", "Close", effects = [sync_calendar("remove")], goes_to = end("ready"))],
)
"#
}

fn schedule_value() -> Value {
    let compiled = compile(schedule_script(), &Limits::default());
    assert!(compiled.ir.is_some(), "{:?}", compiled.diagnostics);
    let ir = compiled.ir.expect("Schedule IR");
    serde_json::to_value(&ir).expect("IR em JSON")
}

#[test]
fn calendar_effect_valid_ir_has_no_diagnostic() {
    let diagnostic = validate(&ir(&schedule_value()));
    assert!(diagnostic.is_empty(), "{diagnostic:?}");
}

#[test]
fn calendar_effect_shape_is_validated_on_external_ir() {
    type Mutation = fn(&mut Value);
    let mutations: Vec<(&str, Mutation, Code)> = vec![
        (
            "unknown operation",
            |v| v["steps"][0]["actions"][0]["effects"][0]["operation"] = json!("delete"),
            Code::InvalidEffect,
        ),
        (
            "create without start",
            |v| v["steps"][0]["actions"][0]["effects"][0]["start"] = Value::Null,
            Code::InvalidEffect,
        ),
        (
            "malformed start",
            |v| v["steps"][0]["actions"][0]["effects"][0]["start"] = json!("22/11/2026 14:42"),
            Code::InvalidEffect,
        ),
        (
            "start without a timezone",
            |v| v["steps"][0]["actions"][0]["effects"][0]["start"] = json!("2027-01-10T18:00:00"),
            Code::InvalidEffect,
        ),
        (
            "end before the start",
            |v| {
                v["steps"][0]["actions"][0]["effects"][0]["start"] =
                    json!("2027-01-10T18:00:00-03:00");
                v["steps"][0]["actions"][0]["effects"][0]["end"] =
                    json!("2027-01-10T17:00:00-03:00");
            },
            Code::InvalidEffect,
        ),
        (
            "remove with an argument",
            |v| {
                v["steps"][0]["actions"][0]["effects"][0]["operation"] = json!("remove");
                v["steps"][0]["actions"][0]["effects"][0]["title"] = json!("Visit");
            },
            Code::InvalidEffect,
        ),
        (
            "a missing variable in the start",
            |v| {
                v["steps"][0]["actions"][0]["effects"][0]["start"] = json!("{entry.does_not_exist}")
            },
            Code::VariableWithoutField,
        ),
        (
            "a variable with an invalid format",
            |v| v["steps"][0]["actions"][0]["effects"][0]["start"] = json!("{client.name}"),
            Code::InvalidVariable,
        ),
    ];
    for (name, mutation, code) in mutations {
        let mut value = schedule_value();
        mutation(&mut value);
        let diagnostic = validate(&ir(&value));
        assert!(
            diagnostic.iter().any(|d| d.code == code),
            "{name}: expected {code}, got {diagnostic:?}"
        );
    }
}

fn document_script() -> &'static str {
    r#"flow(
    id = "doc_flow",
    name = "Document flow",
    start = "collect",
    trigger = trigger(
        when = "The customer wants the document.",
        not_when = "The customer does not want the document.",
        examples = ["send the document"],
    ),
)

step(
    id = "collect",
    name = "Collect",
    fields = [
        field("name", "Name", required = True),
        field("plan", "Plan", kind = "option", options = ["annual", "monthly"], required = True),
    ],
    actions = [
        action("next", "Next", requires = ["name", "plan"], goes_to = "send_doc"),
    ],
)

step(
    id = "confirm",
    name = "Confirm",
    actions = [
        action("done", "Done", goes_to = end("done", result = "Done")),
    ],
)

send_document(
    id = "send_doc",
    name = "Send document",
    document = "file_1",
    values = [
        document_value("name", source = "collect.name"),
        document_value("plan", source = "collect.plan", equals = "annual"),
    ],
    goes_to = "confirm",
)
"#
}

fn document_value() -> Value {
    let compiled = compile(document_script(), &Limits::default());
    assert!(
        !compiled.has_error(),
        "base document flow: {:?}",
        compiled.diagnostics
    );
    let flow_ir = compiled.ir.expect("base document IR");
    serde_json::to_value(&flow_ir).expect("IR em JSON")
}

#[test]
fn component_flow_ir_validates_without_diagnostics() {
    let diagnostic = validate(&ir(&document_value()));
    assert!(diagnostic.is_empty(), "{diagnostic:?}");
}

#[test]
fn component_ir_diagnostics_follow_the_document_codes() {
    type Mutation = fn(&mut Value);
    let mutations: Vec<(&str, Mutation, Code, bool)> = vec![
        (
            "document not chosen",
            |v| v["components"][0]["document"] = json!(""),
            Code::DocumentDeclaration,
            true,
        ),
        (
            "same document field mapped twice",
            |v| {
                let duplicated = v["components"][0]["values"][0].clone();
                v["components"][0]["values"]
                    .as_array_mut()
                    .expect("values is a list")
                    .push(duplicated);
            },
            Code::DocumentDeclaration,
            true,
        ),
        (
            "origin step does not exist",
            |v| v["components"][0]["values"][0]["source"]["path"] = json!("ghost.name"),
            Code::UnknownSource,
            true,
        ),
        (
            "origin field does not exist",
            |v| v["components"][0]["values"][0]["source"]["path"] = json!("collect.ghost"),
            Code::UnknownSource,
            true,
        ),
        (
            "origin collected only after the component",
            |v| {
                v["steps"][1]["fields"] = json!([field("signature")]);
                v["components"][0]["values"]
                    .as_array_mut()
                    .expect("values is a list")
                    .push(json!({
                        "field": "signature",
                        "source": {"kind": "collected", "path": "confirm.signature"},
                    }));
            },
            Code::UnknownSource,
            true,
        ),
        (
            "attachment as origin",
            |v| v["steps"][0]["fields"][0]["kind"] = json!("attachment"),
            Code::IncompatibleSource,
            true,
        ),
        (
            "equals on a text origin",
            |v| {
                v["components"][0]["values"][1]["source"] = json!({
                    "kind": "collected_equals",
                    "path": "collect.name",
                    "value": "annual",
                });
            },
            Code::IncompatibleSource,
            true,
        ),
        (
            "component points to a missing step",
            |v| {
                v["components"][0]["goes_to"] = json!({"kind": "step", "id": "ghost"});
            },
            Code::UnknownDestination,
            true,
        ),
        (
            "action points to a missing component",
            |v| {
                v["steps"][0]["actions"][0]["goes_to"] =
                    json!({"kind": "component", "id": "ghost"});
            },
            Code::UnknownDestination,
            true,
        ),
        (
            "origin required on no path through the exit action",
            |v| v["steps"][0]["actions"][0]["requires"] = json!(["name"]),
            Code::OptionalSource,
            false,
        ),
    ];
    for (name, mutation, code, is_error) in mutations {
        let mut value = document_value();
        mutation(&mut value);
        let diagnostic = validate(&ir(&value));
        assert!(
            diagnostic
                .iter()
                .any(|d| d.code == code && d.is_error() == is_error),
            "{name}: expected {code} error={is_error}, got {diagnostic:?}"
        );
        if code == Code::OptionalSource {
            assert!(
                !diagnostic.iter().any(|d| d.code == Code::UnknownSource),
                "{name}: the origin is available, only not guaranteed: {diagnostic:?}"
            );
        }
    }
}

#[test]
fn component_as_start_gives_flx35() {
    let mut value = document_value();
    value["start"] = json!("send_doc");
    let diagnostic = validate(&ir(&value));
    assert!(
        diagnostic
            .iter()
            .any(|d| d.code == Code::ComponentRoute && d.is_error() && d.path() == Some("start")),
        "expected FLX35 at start, got {diagnostic:?}"
    );
}

#[test]
fn component_cycles_without_a_step_give_flx35() {
    let mut value = document_value();
    value["components"][0]["goes_to"] = json!({"kind": "component", "id": "send_doc"});
    let diagnostic = validate(&ir(&value));
    assert!(
        diagnostic
            .iter()
            .any(|d| d.code == Code::ComponentRoute && d.is_error()),
        "expected FLX35 for a component self-cycle, got {diagnostic:?}"
    );

    let mut value = document_value();
    value["decisions"] = json!([{
        "id": "check",
        "condition": {"kind": "equal", "field": "collect.plan", "value": "annual"},
        "then": {"kind": "component", "id": "send_doc"},
        "otherwise": {"kind": "step", "id": "confirm"},
    }]);
    value["components"][0]["goes_to"] = json!({"kind": "decision", "id": "check"});
    let diagnostic = validate(&ir(&value));
    assert!(
        diagnostic
            .iter()
            .any(|d| d.code == Code::ComponentRoute && d.is_error()),
        "expected FLX35 for a cycle through a decision, got {diagnostic:?}"
    );
}
