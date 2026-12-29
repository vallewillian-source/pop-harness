use poph_flows::authoring::{
    EditOp, LowerEdit, LowerRequest, LowerStatus, SpanKind, lower, project,
};
use poph_flows::ir::Ir;
use poph_flows::{Limits, sha256_of_source};
use serde_json::{Value, json};

const MATRIX: &str = r#"# Header comment kept across structural edits.
# Second header line.
flow(
    id = "matrix",
    name = "Matrix",
    description = "Every authorable surface.",
    start = "collect",
    trigger = trigger(
        when = "The customer asks for the matrix.",
        not_when = "The customer asks for nothing.",
        examples = ["matrix", "run the matrix"],
    ),
)

def classify(data):
    # Opaque body comment.
    score = int(data.get("score", 0))
    return score > 10

step(
    id = "collect",
    name = "Collect",
    instruction = "Ask for the details.",
    actors = ["agent", "attendant"],
    fields = [
        field("name", "Name", kind = "text", required = True, help = "Full name"),
        field("score", "Score", kind = "number"),
        field("when", "When", kind = "data", required = True),
        field("active", "Active", kind = "boolean"),
        field("plan", "Plan", kind = "option", options = ["basic", "pro"], required = True),
        field("file", "File", kind = "attachment"),
    ],
    on_enter = [
        message_to_customer("Hello {collect.name}, case {case.id}."),
        notify_whatsapp(to = "5521999990000", message = "Collected {collect.name}."),
    ],
    actions = [
        action(
            "done",
            "Done",
            requires = ["name", "plan"],
            actor = "attendant",
            goes_to = "route",
            effects = [
                forward("Logistics"),
                sync_calendar(
                    "create",
                    start = "{collect.when}",
                    end = "{collect.when}",
                    title = "Visit {case.id}",
                    location = "Office",
                    executor = "{client.peer}",
                ),
            ],
        ),
        action("skip", "Skip", goes_to = end("closed", result = "Skipped", ends_service = True)),
    ],
)

decision(
    id = "route",
    condition = any_of(
        all_of(
            equal("collect.plan", "pro"),
            not_(empty("collect.name")),
            greater("collect.score", "10"),
        ),
        different("collect.active", "False"),
        less("collect.score", "0"),
        contains("collect.name", "vip"),
        function("classify"),
    ),
    then = "finish",
    otherwise = end("closed", result = "Skipped", ends_service = True),
)

step(
    id = "finish",
    name = "Finish",
    actions = [
        action("end", "End", goes_to = end("closed", result = "Skipped", ends_service = True)),
    ],
)
"#;

fn limits() -> Limits {
    Limits::default()
}

fn valid(source: &str) -> poph_flows::authoring::Projection {
    let projection = project(source, &limits());
    let errors: Vec<String> = projection
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.is_error())
        .map(|diagnostic| format!("{}: {}", diagnostic.code.as_text(), diagnostic.message))
        .collect();
    assert!(errors.is_empty(), "errors: {errors:?}\n{source}");
    assert_eq!(
        projection.status,
        poph_flows::authoring::ProjectionStatus::Valid
    );
    projection
}

fn example(name: &str) -> String {
    let path = format!(
        "{}/../../tests/flows/examples/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn set(source: &str, path: &str, value: Value) -> poph_flows::authoring::Lowered {
    let projection = valid(source);
    let request = LowerRequest {
        source: Some(source.to_owned()),
        digest: Some(sha256_of_source(source)),
        document: None,
        edits: vec![LowerEdit {
            op: EditOp::Set,
            path: path.to_owned(),
            value: Some(value),
            index: None,
            to: None,
            id: None,
        }],
    };
    let lowered = lower(&request, &limits());
    assert_eq!(
        lowered.base_digest.as_deref(),
        Some(projection.digest.as_str())
    );
    lowered
}

fn rename(source: &str, path: &str, id: &str) -> poph_flows::authoring::Lowered {
    lower(
        &LowerRequest {
            source: Some(source.to_owned()),
            digest: Some(sha256_of_source(source)),
            document: None,
            edits: vec![LowerEdit {
                op: EditOp::Rename,
                path: path.to_owned(),
                value: None,
                index: None,
                to: None,
                id: Some(id.to_owned()),
            }],
        },
        &limits(),
    )
}

fn assert_valid(lowered: &poph_flows::authoring::Lowered) {
    let issues: Vec<String> = lowered
        .issues
        .iter()
        .map(|issue| format!("{}: {}", issue.code, issue.message))
        .collect();
    assert!(
        issues.is_empty(),
        "issues: {issues:?}\nsource:\n{}",
        lowered.source
    );
    assert_eq!(
        lowered.status,
        LowerStatus::Valid,
        "diagnostics: {:?}\nsource:\n{}",
        lowered
            .diagnostics
            .iter()
            .map(|diagnostic| (diagnostic.code.as_text(), diagnostic.message.clone()))
            .collect::<Vec<_>>(),
        lowered.source
    );
    assert_eq!(
        lowered
            .semantic_equality
            .as_ref()
            .map(|semantic| semantic.equal),
        Some(true)
    );
}

fn path_exists(projection: &poph_flows::authoring::Projection, path: &str) -> bool {
    projection.spans.iter().any(|span| span.path == path)
}

fn expected_paths(ir: &Ir) -> Vec<String> {
    let mut paths = vec![
        "flow".to_owned(),
        "flow.id".to_owned(),
        "flow.name".to_owned(),
        "flow.start".to_owned(),
        "trigger".to_owned(),
        "trigger.when".to_owned(),
    ];
    if ir.flow.description.is_some() {
        paths.push("flow.description".to_owned());
    }
    if ir.trigger.not_when.is_some() {
        paths.push("trigger.not_when".to_owned());
    }
    if !ir.trigger.examples.is_empty() {
        paths.push("trigger.examples".to_owned());
        for index in 0..ir.trigger.examples.len() {
            paths.push(format!("trigger.examples[{index}]"));
        }
    }
    for (step, value) in ir.steps.iter().enumerate() {
        paths.push(format!("steps[{step}]"));
        paths.push(format!("steps[{step}].id"));
        paths.push(format!("steps[{step}].name"));
        if value.instruction.is_some() {
            paths.push(format!("steps[{step}].instruction"));
        }
        if value.action_actors != [poph_types::ActionActor::Agent] {
            paths.push(format!("steps[{step}].actors"));
            for index in 0..value.action_actors.len() {
                paths.push(format!("steps[{step}].actors[{index}]"));
            }
        }
        if !value.fields.is_empty() {
            paths.push(format!("steps[{step}].fields"));
        }
        for (field, definition) in value.fields.iter().enumerate() {
            let base = format!("steps[{step}].fields[{field}]");
            paths.push(base.clone());
            paths.push(format!("{base}.id"));
            paths.push(format!("{base}.label"));
            if definition.kind != poph_types::FieldKind::Text {
                paths.push(format!("{base}.kind"));
            }
            if definition.required {
                paths.push(format!("{base}.required"));
            }
            if !definition.options.is_empty() {
                paths.push(format!("{base}.options"));
                for option in 0..definition.options.len() {
                    paths.push(format!("{base}.options[{option}]"));
                }
            }
            if definition.help.is_some() {
                paths.push(format!("{base}.help"));
            }
        }
        if !value.on_enter.is_empty() {
            paths.push(format!("steps[{step}].on_enter"));
        }
        for (effect, definition) in value.on_enter.iter().enumerate() {
            for path in effect_paths(definition, &format!("steps[{step}].on_enter[{effect}]")) {
                paths.push(path);
            }
        }
        if !value.actions.is_empty() {
            paths.push(format!("steps[{step}].actions"));
        }
        for (action, definition) in value.actions.iter().enumerate() {
            let base = format!("steps[{step}].actions[{action}]");
            paths.push(base.clone());
            paths.push(format!("{base}.id"));
            paths.push(format!("{base}.label"));
            paths.push(format!("{base}.goes_to"));
            if !definition.requires.is_empty() {
                paths.push(format!("{base}.requires"));
                for requirement in 0..definition.requires.len() {
                    paths.push(format!("{base}.requires[{requirement}]"));
                }
            }
            if definition.actor.is_some() {
                paths.push(format!("{base}.actor"));
            }
            if !definition.effects.is_empty() {
                paths.push(format!("{base}.effects"));
            }
            for (effect, effect_value) in definition.effects.iter().enumerate() {
                for path in effect_paths(effect_value, &format!("{base}.effects[{effect}]")) {
                    paths.push(path);
                }
            }
        }
    }
    for (decision, value) in ir.decisions.iter().enumerate() {
        paths.push(format!("decisions[{decision}]"));
        paths.push(format!("decisions[{decision}].id"));
        paths.push(format!("decisions[{decision}].condition"));
        paths.push(format!("decisions[{decision}].then"));
        paths.push(format!("decisions[{decision}].otherwise"));
        condition_paths(
            &value.condition,
            &format!("decisions[{decision}].condition"),
            &mut paths,
        );
    }
    for index in 0..ir.ends.len() {
        paths.push(format!("ends[{index}]"));
    }
    for (index, _) in ir.defs.iter().enumerate() {
        paths.push(format!("defs[{index}]"));
        paths.push(format!("defs[{index}].name"));
    }
    paths
}

fn effect_paths(effect: &poph_flows::ir::Effect, base: &str) -> Vec<String> {
    use poph_flows::ir::Effect;
    let mut paths = vec![base.to_owned()];
    match effect {
        Effect::MessageToCustomer { .. } => paths.push(format!("{base}.text")),
        Effect::NotifyWhatsApp { .. } => {
            paths.push(format!("{base}.to"));
            paths.push(format!("{base}.message"));
        }
        Effect::Forward { .. } => paths.push(format!("{base}.department")),
        Effect::SyncCalendar {
            start,
            end,
            title,
            location,
            executor,
            ..
        } => {
            paths.push(format!("{base}.operation"));
            for (name, present) in [
                ("start", start.is_some()),
                ("end", end.is_some()),
                ("title", title.is_some()),
                ("location", location.is_some()),
                ("executor", executor.is_some()),
            ] {
                if present {
                    paths.push(format!("{base}.{name}"));
                }
            }
        }
        Effect::SendDocument { .. } => {}
    }
    paths
}

fn condition_paths(rule: &poph_flows::ir::Rule, base: &str, paths: &mut Vec<String>) {
    use poph_flows::ir::Rule;
    match rule {
        Rule::AllOf { args } | Rule::AnyOf { args } | Rule::Not { args } => {
            for (index, argument) in args.iter().enumerate() {
                let child = format!("{base}.args[{index}]");
                paths.push(child.clone());
                condition_paths(argument, &child, paths);
            }
        }
        Rule::Equal { .. }
        | Rule::Different { .. }
        | Rule::Greater { .. }
        | Rule::Less { .. }
        | Rule::Contains { .. } => {
            paths.push(format!("{base}.field"));
            paths.push(format!("{base}.value"));
        }
        Rule::Empty { .. } => paths.push(format!("{base}.field")),
        Rule::Function { .. } => paths.push(format!("{base}.name")),
    }
}

#[test]
fn projection_indexes_every_authorable_feature_path() {
    let projection = valid(MATRIX);
    let ir = projection.ir.as_ref().expect("IR");
    for path in expected_paths(ir) {
        assert!(
            path_exists(&projection, &path),
            "no source span for `{path}`\nspans: {:?}",
            projection
                .spans
                .iter()
                .map(|span| span.path.as_str())
                .collect::<Vec<_>>()
        );
    }
    let ends: Vec<&str> = projection
        .spans
        .iter()
        .filter(|span| span.path.starts_with("ends["))
        .map(|span| span.path.as_str())
        .collect();
    assert_eq!(ends, vec!["ends[0]"]);
    for span in &projection.spans {
        assert!(span.start < span.end, "{span:?}");
        assert!(projection.source.is_char_boundary(span.start as usize));
        assert!(projection.source.is_char_boundary(span.end as usize));
        assert!(span.end as usize <= projection.source.len());
    }
}

#[test]
fn fresh_typed_document_round_trips_through_source() {
    let projection = valid(MATRIX);
    let ir = projection.ir.clone().expect("IR");
    let document = serde_json::to_value(&ir).expect("IR JSON");
    let lowered = lower(
        &LowerRequest {
            source: None,
            digest: None,
            document: Some(document),
            edits: Vec::new(),
        },
        &limits(),
    );
    assert_valid(&lowered);
    assert_eq!(lowered.ir.as_ref(), Some(&ir));
    assert_eq!(
        lowered.base_digest, None,
        "fresh graphs have no base digest"
    );
    let reparsed = valid(&lowered.source);
    assert_eq!(reparsed.ir.as_ref(), Some(&ir));
}

#[test]
fn imported_examples_round_trip_through_fresh_source() {
    for name in [
        "schedule_visit.star",
        "triage_support.star",
        "confirm_delivery.star",
    ] {
        let source = example(name);
        let projection = valid(&source);
        let ir = projection.ir.clone().expect("IR");
        let lowered = lower(
            &LowerRequest {
                source: None,
                digest: None,
                document: Some(serde_json::to_value(&ir).expect("JSON")),
                edits: Vec::new(),
            },
            &limits(),
        );
        assert_valid(&lowered);
        assert_eq!(lowered.ir.as_ref(), Some(&ir), "{name}");
    }
}

#[test]
fn scalar_edit_touches_only_its_span_and_keeps_comments() {
    let projection = valid(MATRIX);
    let anchor = projection
        .spans
        .iter()
        .find(|span| span.path == "steps[0].name")
        .expect("span")
        .clone();
    let lowered = set(MATRIX, "steps[0].name", json!("Collect everything"));
    assert_valid(&lowered);
    assert_eq!(
        &lowered.source[..anchor.start as usize],
        &MATRIX[..anchor.start as usize]
    );
    let replacement = "\"Collect everything\"";
    assert_eq!(
        &lowered.source[anchor.start as usize + replacement.len()..],
        &MATRIX[anchor.end as usize..]
    );
    assert!(lowered.source.contains("# Header comment kept"));
    assert!(lowered.source.contains("# Opaque body comment."));
    let mut expected = projection.ir.clone().expect("IR");
    expected.steps[0].name = "Collect everything".to_owned();
    assert_eq!(lowered.ir.as_ref(), Some(&expected));
}

#[test]
fn node_edit_replaces_only_the_node_and_recompiles() {
    let projection = valid(MATRIX);
    let mut field = projection.ir.expect("IR").steps[0].fields[1].clone();
    field.label = "Points".to_owned();
    let lowered = set(
        MATRIX,
        "steps[0].fields[1]",
        serde_json::to_value(&field).expect("field JSON"),
    );
    assert_valid(&lowered);
    assert!(lowered.source.contains("Points"));
    assert!(lowered.source.contains("# Opaque body comment."));
}

#[test]
fn shared_end_edit_rewrites_every_incoming_edge() {
    let projection = valid(MATRIX);
    let before = projection.ir.expect("IR");
    let old = before.ends[0].clone();
    assert_eq!(old.id, "closed");
    let lowered = set(MATRIX, "ends[0].result", json!("Closed by the agent"));
    assert_valid(&lowered);
    let expected = lowered.ir.as_ref().expect("IR");
    assert_eq!(expected.ends.len(), 1);
    assert_eq!(
        expected.ends[0].result.as_deref(),
        Some("Closed by the agent")
    );
    let occurrences = lowered.source.matches("\"closed\"").count();
    assert_eq!(occurrences, 3, "every incoming edge keeps its own end call");
    assert!(!lowered.source.contains("result = \"Skipped\""));
}

#[test]
fn rename_step_rewrites_start_destinations_rules_and_interpolations() {
    let lowered = rename(MATRIX, "steps[0]", "gather");
    assert_valid(&lowered);
    let ir = lowered.ir.as_ref().expect("IR");
    assert_eq!(ir.steps[0].id, "gather");
    assert_eq!(ir.start, "gather");
    assert!(matches!(
        ir.steps[0].actions[0].goes_to,
        poph_flows::ir::Destination::Decision { .. }
    ));
    assert!(!lowered.source.contains("\"collect"));
    assert!(!lowered.source.contains("collect."));
    assert!(lowered.source.contains("\"score\""));
    assert!(lowered.source.contains("{gather.name}"));
    assert!(lowered.source.contains("equal(\"gather.plan\""));
    assert!(lowered.source.contains("# Header comment kept"));
}

#[test]
fn rename_field_rewrites_requirements_rules_and_interpolations() {
    let lowered = rename(MATRIX, "steps[0].fields[0]", "full_name");
    assert_valid(&lowered);
    assert!(lowered.source.contains("\"full_name\""));
    assert!(
        lowered
            .source
            .contains("requires = [\"full_name\", \"plan\"]")
    );
    assert!(lowered.source.contains("empty(\"collect.full_name\")"));
    assert!(lowered.source.contains("{collect.full_name}"));
    assert!(!lowered.source.contains("{collect.name}"));
}

#[test]
fn rename_def_rewrites_call_sites_but_keeps_the_body() {
    let lowered = rename(MATRIX, "defs[0]", "classify_priority");
    assert_valid(&lowered);
    assert!(lowered.source.contains("def classify_priority(data):"));
    assert!(lowered.source.contains("function(\"classify_priority\")"));
    assert!(lowered.source.contains("# Opaque body comment."));
    assert!(!lowered.source.contains("def classify(data):"));
}

#[test]
fn rename_def_with_opaque_body_reference_is_rejected() {
    let source = MATRIX.replace(
        "    score = int(data.get(\"score\", 0))\n    return score > 10",
        "    score = int(data.get(\"score\", 0))\n    marker = data.get(\"classify\", \"\")\n    return marker == \"\" and score > 10",
    );
    assert_ne!(source, MATRIX, "the fixture body changed");
    let lowered = rename(&source, "defs[0]", "classify_priority");
    assert_eq!(lowered.status, LowerStatus::Rejected);
    assert_eq!(lowered.source, source);
    assert!(
        lowered
            .issues
            .iter()
            .any(|issue| issue.code == "opaque_rename"),
        "issues: {:?}",
        lowered.issues
    );
}

#[test]
fn rename_step_with_an_opaque_body_reference_is_rejected() {
    let source = MATRIX.replace(
        "    score = int(data.get(\"score\", 0))\n    return score > 10",
        "    score = int(data.get(\"collect.score\", 0))\n    return score > 10",
    );
    assert_ne!(source, MATRIX, "the fixture body changed");
    let lowered = rename(&source, "steps[0]", "gather");
    assert_eq!(lowered.status, LowerStatus::Rejected);
    assert_eq!(lowered.source, source);
    assert!(
        lowered
            .issues
            .iter()
            .any(|issue| issue.code == "opaque_rename"),
        "issues: {:?}",
        lowered.issues
    );
}

#[test]
fn rename_collision_is_rejected_without_changing_source() {
    let lowered = rename(MATRIX, "steps[0]", "route");
    assert_eq!(lowered.status, LowerStatus::Rejected);
    assert_eq!(lowered.source, MATRIX);
    assert!(
        lowered
            .issues
            .iter()
            .any(|issue| issue.code == "duplicate_id")
    );
}

#[test]
fn insert_and_remove_field_list_items_keep_other_bytes() {
    let field = json!({
        "id": "extra",
        "label": "Extra",
        "kind": "text",
        "required": false,
        "options": [],
        "help": null
    });
    let inserted = lower(
        &LowerRequest {
            source: Some(MATRIX.to_owned()),
            digest: Some(sha256_of_source(MATRIX)),
            document: None,
            edits: vec![LowerEdit {
                op: EditOp::Insert,
                path: "steps[0].fields".to_owned(),
                value: Some(field),
                index: Some(2),
                to: None,
                id: None,
            }],
        },
        &limits(),
    );
    assert_valid(&inserted);
    assert!(inserted.source.contains("\"extra\""));
    assert!(inserted.source.contains("\"Extra\""));
    assert_eq!(
        inserted.ir.as_ref().expect("IR").steps[0].fields.len(),
        7,
        "the inserted field is in the typed result"
    );
    let removed = lower(
        &LowerRequest {
            source: Some(inserted.source.clone()),
            digest: Some(sha256_of_source(&inserted.source)),
            document: None,
            edits: vec![LowerEdit {
                op: EditOp::Remove,
                path: "steps[0].fields[2]".to_owned(),
                value: None,
                index: None,
                to: None,
                id: None,
            }],
        },
        &limits(),
    );
    assert_valid(&removed);
    assert_eq!(removed.ir, valid(MATRIX).ir);
}

#[test]
fn insert_and_remove_top_level_declarations() {
    let projection = valid(MATRIX);
    let mut extra = projection.ir.expect("IR").steps[0].clone();
    extra.id = "extra".to_owned();
    extra.name = "Extra".to_owned();
    extra.fields.clear();
    extra.on_enter.clear();
    extra.actions[0].id = "extra_done".to_owned();
    extra.actions[0].goes_to = poph_flows::ir::Destination::End {
        id: "closed".to_owned(),
        result: Some("Skipped".to_owned()),
        ends_service: true,
    };
    extra.actions[0].effects.clear();
    extra.actions[0].requires.clear();
    extra.actions[0].actor = None;
    extra.actions.truncate(1);
    let inserted = lower(
        &LowerRequest {
            source: Some(MATRIX.to_owned()),
            digest: Some(sha256_of_source(MATRIX)),
            document: None,
            edits: vec![LowerEdit {
                op: EditOp::Insert,
                path: "steps".to_owned(),
                value: Some(serde_json::to_value(&extra).expect("step JSON")),
                index: Some(2),
                to: None,
                id: None,
            }],
        },
        &limits(),
    );
    assert_valid(&inserted);
    assert!(
        inserted
            .ir
            .as_ref()
            .expect("IR")
            .steps
            .iter()
            .any(|step| step.id == "extra")
    );
    assert!(inserted.source.contains("# Header comment kept"));
    let removed = lower(
        &LowerRequest {
            source: Some(inserted.source.clone()),
            digest: Some(sha256_of_source(&inserted.source)),
            document: None,
            edits: vec![LowerEdit {
                op: EditOp::Remove,
                path: "steps[2]".to_owned(),
                value: None,
                index: None,
                to: None,
                id: None,
            }],
        },
        &limits(),
    );
    assert_valid(&removed);
    assert_eq!(removed.ir, valid(MATRIX).ir);
}

#[test]
fn setting_a_missing_optional_argument_adds_it() {
    let source = MATRIX.replace("    instruction = \"Ask for the details.\",\n", "");
    let lowered = set(&source, "steps[0].instruction", json!("Ask everything."));
    assert_valid(&lowered);
    assert!(lowered.source.contains("instruction = \"Ask everything.\""));
}

#[test]
fn clearing_an_optional_argument_removes_it() {
    let lowered = set(MATRIX, "flow.description", Value::Null);
    assert_valid(&lowered);
    assert!(!lowered.source.contains("description ="));
}

#[test]
fn stale_digest_is_rejected_before_any_patch() {
    let lowered = lower(
        &LowerRequest {
            source: Some(MATRIX.to_owned()),
            digest: Some("0".repeat(64)),
            document: None,
            edits: vec![LowerEdit {
                op: EditOp::Set,
                path: "steps[0].name".to_owned(),
                value: Some(json!("Changed")),
                index: None,
                to: None,
                id: None,
            }],
        },
        &limits(),
    );
    assert_eq!(lowered.status, LowerStatus::Rejected);
    assert_eq!(lowered.source, MATRIX);
    assert!(
        lowered
            .issues
            .iter()
            .any(|issue| issue.code == "base_digest_mismatch")
    );
}

#[test]
fn unknown_path_and_wrong_value_are_rejected() {
    let unknown = set(MATRIX, "steps[0].nonsense", json!("x"));
    assert_eq!(unknown.status, LowerStatus::Rejected);
    assert!(
        unknown
            .issues
            .iter()
            .any(|issue| issue.code == "unknown_path")
    );
    let wrong = set(MATRIX, "steps[0].name", json!(42));
    assert_eq!(wrong.status, LowerStatus::Rejected);
    assert!(
        wrong
            .issues
            .iter()
            .any(|issue| issue.code == "unknown_value")
    );
}

#[test]
fn ambiguous_overlapping_edits_are_rejected() {
    let request = LowerRequest {
        source: Some(MATRIX.to_owned()),
        digest: Some(sha256_of_source(MATRIX)),
        document: None,
        edits: vec![
            LowerEdit {
                op: EditOp::Set,
                path: "steps[0].name".to_owned(),
                value: Some(json!("First")),
                index: None,
                to: None,
                id: None,
            },
            LowerEdit {
                op: EditOp::Set,
                path: "steps[0].name".to_owned(),
                value: Some(json!("Second")),
                index: None,
                to: None,
                id: None,
            },
        ],
    };
    let lowered = lower(&request, &limits());
    assert_eq!(lowered.status, LowerStatus::Rejected);
    assert!(
        lowered
            .issues
            .iter()
            .any(|issue| issue.code == "duplicate_target")
    );
}

#[test]
fn invalid_edit_returns_the_working_source_and_diagnostic_paths() {
    let lowered = lower(
        &LowerRequest {
            source: Some(MATRIX.to_owned()),
            digest: Some(sha256_of_source(MATRIX)),
            document: None,
            edits: vec![LowerEdit {
                op: EditOp::Remove,
                path: "steps[0]".to_owned(),
                value: None,
                index: None,
                to: None,
                id: None,
            }],
        },
        &limits(),
    );
    assert_eq!(lowered.status, LowerStatus::Invalid);
    assert_ne!(lowered.source, MATRIX);
    assert!(lowered.ir.is_none());
    let unknown = lowered
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code.as_text() == "FLX15")
        .expect("unknown destination");
    assert_eq!(unknown.path.as_deref(), Some("flow.start"));
}

#[test]
fn unknown_fresh_schema_is_rejected() {
    let projection = valid(MATRIX);
    let mut document = serde_json::to_value(projection.ir.expect("IR")).expect("JSON");
    document["schema_version"] = json!(99);
    let lowered = lower(
        &LowerRequest {
            source: None,
            digest: None,
            document: Some(document),
            edits: Vec::new(),
        },
        &limits(),
    );
    assert_eq!(lowered.status, LowerStatus::Rejected);
    assert!(
        lowered
            .issues
            .iter()
            .any(|issue| issue.code == "unsupported_schema")
    );
}

#[test]
fn diagnostics_fall_back_to_the_global_scope_outside_spans() {
    let source = format!("{MATRIX}\nloose_expression = 1\n");
    let projection = project(&source, &limits());
    assert!(projection.ir.is_none());
    let loose = projection
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code.as_text() == "FLX05")
        .expect("top-level error");
    assert_eq!(loose.path, None);
}

#[test]
fn move_reorders_effects_without_touching_other_text() {
    let lowered = lower(
        &LowerRequest {
            source: Some(MATRIX.to_owned()),
            digest: Some(sha256_of_source(MATRIX)),
            document: None,
            edits: vec![LowerEdit {
                op: EditOp::Move,
                path: "steps[0].actions[0].effects".to_owned(),
                value: None,
                index: Some(0),
                to: Some(1),
                id: None,
            }],
        },
        &limits(),
    );
    assert_valid(&lowered);
    let ir = lowered.ir.as_ref().expect("IR");
    assert_eq!(ir.steps[0].actions[0].effects[0].kind(), "sync_calendar");
    assert_eq!(ir.steps[0].actions[0].effects[1].kind(), "forward");
    assert!(lowered.source.contains("# Header comment kept"));
}

#[test]
fn span_kinds_cover_the_authoring_surface() {
    let projection = valid(MATRIX);
    for kind in [
        SpanKind::Flow,
        SpanKind::Trigger,
        SpanKind::Step,
        SpanKind::Field,
        SpanKind::Action,
        SpanKind::Effect,
        SpanKind::Rule,
        SpanKind::Decision,
        SpanKind::Destination,
        SpanKind::End,
        SpanKind::Def,
        SpanKind::Text,
        SpanKind::List,
    ] {
        assert!(
            projection.spans.iter().any(|span| span.kind == kind),
            "no span of kind {kind:?}"
        );
    }
}

const DOCUMENTS: &str = r#"# Header comment kept across component edits.
# Second header line.
flow(
    id = "proposal",
    name = "Proposal",
    start = "collect",
    trigger = trigger(
        when = "The customer asks for the proposal.",
        examples = ["proposal"],
    ),
)

step(
    id = "collect",
    name = "Collect",
    instruction = "Ask for the name and choose the plan.",
    fields = [
        field("name", "Name", kind = "text", required = True),
        field("plan", "Plan", kind = "option", options = ["annual", "monthly"], required = True),
    ],
    actions = [
        action("next", "Next", requires = ["name", "plan"], goes_to = "send_proposal"),
    ],
)

step(
    id = "confirm",
    name = "Confirm",
    actions = [
        action("done", "Done", goes_to = "send_receipt"),
    ],
)

# Proposal document block.
send_document(
    id = "send_proposal",
    name = "Send proposal",
    document = "file_proposal",
    message = "Here is your proposal.",
    values = [
        # Name value comment.
        document_value("name", source = "collect.name"),
        document_value("plan", source = "collect.plan", equals = "annual"),
        document_value("validity", fixed = "30 days"),
        document_value("accepted", fixed = True),
        document_value("notes", blank = True),
    ],
    goes_to = "confirm",
)

send_document(
    id = "send_receipt",
    name = "Send receipt",
    document = "file_receipt",
    values = [
        document_value("name", source = "collect.name"),
    ],
    goes_to = end("sent", result = "Proposal sent"),
)
"#;

fn edit(
    source: &str,
    op: EditOp,
    path: &str,
    value: Option<Value>,
    index: Option<u32>,
    to: Option<u32>,
) -> poph_flows::authoring::Lowered {
    lower(
        &LowerRequest {
            source: Some(source.to_owned()),
            digest: Some(sha256_of_source(source)),
            document: None,
            edits: vec![LowerEdit {
                op,
                path: path.to_owned(),
                value,
                index,
                to,
                id: None,
            }],
        },
        &limits(),
    )
}

fn insert_at(source: &str, path: &str, index: u32, value: Value) -> poph_flows::authoring::Lowered {
    edit(source, EditOp::Insert, path, Some(value), Some(index), None)
}

fn remove_at(source: &str, path: &str) -> poph_flows::authoring::Lowered {
    edit(source, EditOp::Remove, path, None, None, None)
}

fn move_to(source: &str, path: &str, from: u32, to: u32) -> poph_flows::authoring::Lowered {
    edit(source, EditOp::Move, path, None, Some(from), Some(to))
}

fn send_document<'a>(ir: &'a Ir, id: &str) -> &'a poph_flows::ir::Component {
    ir.components
        .iter()
        .find(|component| component.id() == id)
        .unwrap_or_else(|| panic!("no component `{id}`"))
}

fn values_of<'a>(ir: &'a Ir, id: &str) -> &'a [poph_flows::ir::DocumentValue] {
    match send_document(ir, id) {
        poph_flows::ir::Component::SendDocument { values, .. } => values,
    }
}

fn send_fields<'a>(
    ir: &'a Ir,
    id: &str,
) -> (&'a str, Option<&'a str>, &'a poph_flows::ir::Destination) {
    match send_document(ir, id) {
        poph_flows::ir::Component::SendDocument {
            document,
            message,
            goes_to,
            ..
        } => (document.as_str(), message.as_deref(), goes_to),
    }
}

#[test]
fn component_projection_exposes_component_anchor_and_spans() {
    let projection = valid(DOCUMENTS);
    let anchor = projection
        .anchor("components[send_proposal]")
        .expect("component anchor");
    assert_eq!(anchor.kind, poph_flows::authoring::AnchorKind::Component);
    assert_eq!(anchor.id, "send_proposal");
    for path in [
        "components[send_proposal]",
        "components[send_proposal].id",
        "components[send_proposal].name",
        "components[send_proposal].document",
        "components[send_proposal].message",
        "components[send_proposal].values",
        "components[send_proposal].values[0]",
        "components[send_proposal].values[0].field",
        "components[send_proposal].values[0].source",
        "components[send_proposal].values[1].source.value",
        "components[send_proposal].goes_to",
        "components[send_receipt]",
        "components[send_receipt].goes_to",
    ] {
        assert!(path_exists(&projection, path), "no span for `{path}`");
    }
    assert!(
        projection
            .spans
            .iter()
            .any(|span| span.kind == SpanKind::Component)
    );
    assert!(
        projection
            .spans
            .iter()
            .any(|span| span.kind == SpanKind::DocumentValue)
    );
    assert!(path_exists(&projection, "ends[0]"));
}

#[test]
fn set_component_fields_touch_only_their_spans() {
    let projection = valid(DOCUMENTS);
    let span = projection
        .spans
        .iter()
        .find(|span| span.path == "components[send_proposal].document")
        .expect("document span")
        .clone();
    let lowered = set(
        DOCUMENTS,
        "components[send_proposal].document",
        json!("file_contract_v2"),
    );
    assert_valid(&lowered);
    assert_eq!(
        &lowered.source[..span.start as usize],
        &DOCUMENTS[..span.start as usize]
    );
    let replacement = "\"file_contract_v2\"";
    assert_eq!(
        &lowered.source[span.start as usize + replacement.len()..],
        &DOCUMENTS[span.end as usize..]
    );
    let ir = lowered.ir.as_ref().expect("IR");
    assert_eq!(send_fields(ir, "send_proposal").0, "file_contract_v2");

    let renamed = set(
        DOCUMENTS,
        "components[send_proposal].name",
        json!("Send the contract"),
    );
    assert_valid(&renamed);
    assert!(renamed.source.contains("\"Send the contract\""));
    assert!(renamed.source.contains("# Proposal document block."));

    let messaged = set(
        DOCUMENTS,
        "components[send_receipt].message",
        json!("Thanks for signing."),
    );
    assert_valid(&messaged);
    let ir = messaged.ir.as_ref().expect("IR");
    assert_eq!(
        send_fields(ir, "send_receipt").1,
        Some("Thanks for signing.")
    );

    let rerouted = set(
        DOCUMENTS,
        "components[send_receipt].goes_to",
        json!({"kind": "end", "id": "closed", "result": "Closed", "ends_service": true}),
    );
    assert_valid(&rerouted);
    let ir = rerouted.ir.as_ref().expect("IR");
    assert_eq!(
        send_fields(ir, "send_receipt").2,
        &poph_flows::ir::Destination::End {
            id: "closed".to_owned(),
            result: Some("Closed".to_owned()),
            ends_service: true,
        }
    );
    assert!(rerouted.source.contains("# Name value comment."));
}

#[test]
fn set_document_value_sources_of_every_kind() {
    use poph_flows::ir::DocumentSource;

    let equals = set(
        DOCUMENTS,
        "components[send_proposal].values[0].source",
        json!({"kind": "collected_equals", "path": "collect.plan", "value": "monthly"}),
    );
    assert_valid(&equals);
    let ir = equals.ir.as_ref().expect("IR");
    assert_eq!(
        values_of(ir, "send_proposal")[0].source,
        DocumentSource::CollectedEquals {
            path: "collect.plan".to_owned(),
            value: "monthly".to_owned(),
        }
    );
    assert!(equals.source.contains("# Name value comment."));
    assert!(equals.source.contains("equals = \"monthly\""));

    let path_only = set(
        DOCUMENTS,
        "components[send_proposal].values[0].source.path",
        json!("collect.plan"),
    );
    assert_valid(&path_only);
    let ir = path_only.ir.as_ref().expect("IR");
    assert_eq!(
        values_of(ir, "send_proposal")[0].source,
        DocumentSource::Collected {
            path: "collect.plan".to_owned()
        }
    );

    let equals_value = set(
        DOCUMENTS,
        "components[send_proposal].values[1].source.value",
        json!("monthly"),
    );
    assert_valid(&equals_value);
    let ir = equals_value.ir.as_ref().expect("IR");
    assert_eq!(
        values_of(ir, "send_proposal")[1].source,
        DocumentSource::CollectedEquals {
            path: "collect.plan".to_owned(),
            value: "monthly".to_owned(),
        }
    );

    let fixed = set(
        DOCUMENTS,
        "components[send_proposal].values[4].source",
        json!({"kind": "fixed", "value": "Call first"}),
    );
    assert_valid(&fixed);
    let ir = fixed.ir.as_ref().expect("IR");
    assert_eq!(
        values_of(ir, "send_proposal")[4].source,
        DocumentSource::Fixed {
            value: "Call first".to_owned()
        }
    );
    assert!(fixed.source.contains("# Proposal document block."));

    let unmarked = set(
        DOCUMENTS,
        "components[send_proposal].values[3].source.value",
        json!(false),
    );
    assert_valid(&unmarked);
    let ir = unmarked.ir.as_ref().expect("IR");
    assert_eq!(
        values_of(ir, "send_proposal")[3].source,
        DocumentSource::FixedMark { value: false }
    );
    assert!(unmarked.source.contains("fixed = False"));

    let whole = set(
        DOCUMENTS,
        "components[send_proposal].values[2]",
        json!({"field": "validity", "source": {"kind": "blank"}}),
    );
    assert_valid(&whole);
    let ir = whole.ir.as_ref().expect("IR");
    assert_eq!(
        values_of(ir, "send_proposal")[2].source,
        DocumentSource::Blank
    );

    let field_key = set(
        DOCUMENTS,
        "components[send_proposal].values[0].field",
        json!("customer_name"),
    );
    assert_valid(&field_key);
    let ir = field_key.ir.as_ref().expect("IR");
    assert_eq!(values_of(ir, "send_proposal")[0].field, "customer_name");
    assert!(field_key.source.contains("# Name value comment."));
}

#[test]
fn insert_and_remove_document_values_keep_other_bytes() {
    let inserted = insert_at(
        DOCUMENTS,
        "components[send_proposal].values",
        2,
        json!({"field": "city", "source": {"kind": "blank"}}),
    );
    assert_valid(&inserted);
    let ir = inserted.ir.as_ref().expect("IR");
    assert_eq!(values_of(ir, "send_proposal").len(), 6);
    assert_eq!(values_of(ir, "send_proposal")[2].field, "city");
    assert!(inserted.source.contains("# Name value comment."));
    assert!(inserted.source.contains("# Proposal document block."));

    let removed = remove_at(&inserted.source, "components[send_proposal].values[2]");
    assert_valid(&removed);
    assert_eq!(removed.ir, valid(DOCUMENTS).ir);

    let cleared = remove_at(DOCUMENTS, "components[send_receipt].values");
    assert_valid(&cleared);
    let ir = cleared.ir.as_ref().expect("IR");
    assert!(values_of(ir, "send_receipt").is_empty());
    assert!(cleared.source.contains("# Proposal document block."));

    let seeded = insert_at(
        &cleared.source,
        "components[send_receipt].values",
        0,
        json!({"field": "holder", "source": {"kind": "collected", "path": "collect.name"}}),
    );
    assert_valid(&seeded);
    let ir = seeded.ir.as_ref().expect("IR");
    assert_eq!(values_of(ir, "send_receipt")[0].field, "holder");
    assert!(seeded.source.contains("values = ["));
}

#[test]
fn move_reorders_document_values_and_components() {
    let moved_values = move_to(DOCUMENTS, "components[send_proposal].values", 0, 2);
    assert_valid(&moved_values);
    let ir = moved_values.ir.as_ref().expect("IR");
    let fields: Vec<&str> = values_of(ir, "send_proposal")
        .iter()
        .map(|value| value.field.as_str())
        .collect();
    assert_eq!(
        fields,
        vec!["plan", "validity", "name", "accepted", "notes"]
    );
    assert!(moved_values.source.contains("# Header comment"));

    let moved = move_to(DOCUMENTS, "components", 0, 1);
    assert_valid(&moved);
    let ir = moved.ir.as_ref().expect("IR");
    let ids: Vec<&str> = ir
        .components
        .iter()
        .map(|component| component.id())
        .collect();
    assert_eq!(ids, vec!["send_receipt", "send_proposal"]);
    let receipt_at = moved
        .source
        .find("id = \"send_receipt\"")
        .expect("receipt block");
    let comment_at = moved
        .source
        .find("# Proposal document block.")
        .expect("proposal comment");
    assert!(
        receipt_at < comment_at,
        "the proposal block kept its comment below:\n{}",
        moved.source
    );
    let prefix_end = DOCUMENTS
        .find("# Proposal document block.")
        .expect("prefix");
    assert_eq!(&moved.source[..prefix_end], &DOCUMENTS[..prefix_end]);
}

#[test]
fn insert_and_remove_component_keep_other_bytes() {
    let request = LowerRequest {
        source: Some(DOCUMENTS.to_owned()),
        digest: Some(sha256_of_source(DOCUMENTS)),
        document: None,
        edits: vec![
            LowerEdit {
                op: EditOp::Insert,
                path: "components".to_owned(),
                value: Some(json!({
                    "kind": "send_document",
                    "id": "send_copy",
                    "name": "Send copy",
                    "document": "file_copy",
                    "message": null,
                    "values": [
                        {"field": "name", "source": {"kind": "collected", "path": "collect.name"}}
                    ],
                    "goes_to": {"kind": "component", "id": "send_receipt"}
                })),
                index: Some(1),
                to: None,
                id: None,
            },
            LowerEdit {
                op: EditOp::Set,
                path: "steps[1].actions[0].goes_to".to_owned(),
                value: Some(json!({"kind": "component", "id": "send_copy"})),
                index: None,
                to: None,
                id: None,
            },
        ],
    };
    let inserted = lower(&request, &limits());
    assert_valid(&inserted);
    let ir = inserted.ir.as_ref().expect("IR");
    let ids: Vec<&str> = ir
        .components
        .iter()
        .map(|component| component.id())
        .collect();
    assert_eq!(ids, vec!["send_proposal", "send_copy", "send_receipt"]);
    assert!(inserted.source.contains("file_copy"));
    assert!(inserted.source.contains("# Proposal document block."));
    assert!(inserted.source.contains("# Name value comment."));

    let request = LowerRequest {
        source: Some(DOCUMENTS.to_owned()),
        digest: Some(sha256_of_source(DOCUMENTS)),
        document: None,
        edits: vec![
            LowerEdit {
                op: EditOp::Remove,
                path: "components[send_receipt]".to_owned(),
                value: None,
                index: None,
                to: None,
                id: None,
            },
            LowerEdit {
                op: EditOp::Set,
                path: "steps[1].actions[0].goes_to".to_owned(),
                value: Some(json!({
                    "kind": "end",
                    "id": "sent",
                    "result": "Proposal sent",
                    "ends_service": false
                })),
                index: None,
                to: None,
                id: None,
            },
        ],
    };
    let removed = lower(&request, &limits());
    assert_valid(&removed);
    let ir = removed.ir.as_ref().expect("IR");
    assert_eq!(ir.components.len(), 1);
    assert_eq!(ir.components[0].id(), "send_proposal");
    assert!(!removed.source.contains("send_receipt"));
    assert!(removed.source.contains("# Proposal document block."));
}

#[test]
fn remove_component_message_clears_only_that_argument() {
    let lowered = remove_at(DOCUMENTS, "components[send_proposal].message");
    assert_valid(&lowered);
    let ir = lowered.ir.as_ref().expect("IR");
    assert_eq!(send_fields(ir, "send_proposal").1, None);
    assert!(!lowered.source.contains("Here is your proposal."));
    assert!(lowered.source.contains("# Name value comment."));
    let prefix_end = DOCUMENTS.find("    message =").expect("message line");
    assert_eq!(&lowered.source[..prefix_end], &DOCUMENTS[..prefix_end]);
}

#[test]
fn rename_component_rewrites_destinations() {
    let lowered = rename(DOCUMENTS, "components[send_proposal]", "send_contract");
    assert_valid(&lowered);
    let ir = lowered.ir.as_ref().expect("IR");
    assert_eq!(ir.components[0].id(), "send_contract");
    assert_eq!(
        ir.steps[0].actions[0].goes_to,
        poph_flows::ir::Destination::Component {
            id: "send_contract".to_owned()
        }
    );
    assert!(lowered.source.contains("id = \"send_contract\""));
    assert!(!lowered.source.contains("\"send_proposal\""));
    assert!(lowered.source.contains("# Proposal document block."));
    assert!(lowered.source.contains("# Name value comment."));
}

#[test]
fn rename_step_and_field_rewrite_document_sources() {
    let lowered = rename(DOCUMENTS, "steps[0]", "gather");
    assert_valid(&lowered);
    let ir = lowered.ir.as_ref().expect("IR");
    assert_eq!(
        values_of(ir, "send_proposal")[0].source,
        poph_flows::ir::DocumentSource::Collected {
            path: "gather.name".to_owned()
        }
    );
    assert_eq!(
        values_of(ir, "send_proposal")[1].source,
        poph_flows::ir::DocumentSource::CollectedEquals {
            path: "gather.plan".to_owned(),
            value: "annual".to_owned(),
        }
    );
    assert_eq!(
        values_of(ir, "send_receipt")[0].source,
        poph_flows::ir::DocumentSource::Collected {
            path: "gather.name".to_owned()
        }
    );
    assert!(!lowered.source.contains("collect."));
    assert!(lowered.source.contains("# Name value comment."));

    let lowered = rename(DOCUMENTS, "steps[0].fields[0]", "full_name");
    assert_valid(&lowered);
    let ir = lowered.ir.as_ref().expect("IR");
    assert_eq!(
        values_of(ir, "send_proposal")[0].source,
        poph_flows::ir::DocumentSource::Collected {
            path: "collect.full_name".to_owned()
        }
    );
    assert_eq!(
        values_of(ir, "send_receipt")[0].source,
        poph_flows::ir::DocumentSource::Collected {
            path: "collect.full_name".to_owned()
        }
    );
    assert!(lowered.source.contains("source = \"collect.full_name\""));
    assert!(lowered.source.contains("# Proposal document block."));
}

#[test]
fn unknown_component_edits_are_rejected_with_original_source() {
    let unknown = set(DOCUMENTS, "components[missing].name", json!("Nope"));
    assert_eq!(unknown.status, LowerStatus::Rejected);
    assert_eq!(unknown.source, DOCUMENTS);

    let wrong = set(DOCUMENTS, "components[send_proposal].document", json!(42));
    assert_eq!(wrong.status, LowerStatus::Rejected);
    assert_eq!(wrong.source, DOCUMENTS);

    let collision = rename(DOCUMENTS, "components[send_proposal]", "confirm");
    assert_eq!(collision.status, LowerStatus::Rejected);
    assert_eq!(collision.source, DOCUMENTS);
    assert!(
        collision
            .issues
            .iter()
            .any(|issue| issue.code == "duplicate_id"),
        "issues: {:?}",
        collision.issues
    );

    let step_collision = rename(DOCUMENTS, "steps[0]", "send_proposal");
    assert_eq!(step_collision.status, LowerStatus::Rejected);
    assert_eq!(step_collision.source, DOCUMENTS);
}

#[test]
fn fresh_typed_document_with_components_round_trips() {
    let source = example("send_document.star");
    let projection = valid(&source);
    let ir = projection.ir.clone().expect("IR");
    assert_eq!(ir.components.len(), 1);
    let lowered = lower(
        &LowerRequest {
            source: None,
            digest: None,
            document: Some(serde_json::to_value(&ir).expect("JSON")),
            edits: Vec::new(),
        },
        &limits(),
    );
    assert_valid(&lowered);
    assert_eq!(lowered.ir.as_ref(), Some(&ir));

    let own = valid(DOCUMENTS);
    let own_ir = own.ir.clone().expect("IR");
    let lowered = lower(
        &LowerRequest {
            source: None,
            digest: None,
            document: Some(serde_json::to_value(&own_ir).expect("JSON")),
            edits: Vec::new(),
        },
        &limits(),
    );
    assert_valid(&lowered);
    assert_eq!(lowered.ir.as_ref(), Some(&own_ir));
}
