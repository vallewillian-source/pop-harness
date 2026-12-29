use std::collections::BTreeSet;

use poph_flows::authoring::{AnchorKind, Projection, ProjectionStatus, project};
use poph_flows::{Limits, compile, sha256_of_source};

const EXAMPLES: [&str; 3] = [
    "schedule_visit.star",
    "triage_support.star",
    "confirm_delivery.star",
];

const UNICODE_FIXTURE: &str = r#"# Unicode fixture: “typographic quotes”, an em dash —, an ellipsis…
# and an emoji 🙂. Comments keep their bytes.
flow(
    id = "unicode_fixture",
    name = "Unicode fixture — symbols",
    description = "Preserves accents, curly quotes and comments byte for byte.",
    start = "reception",
    trigger = trigger(
        when = "The customer greets the team with “hello”.",
        not_when = "The customer only wants the price list.",
        examples = ["hello 🙂", "is anyone there…"],
    ),
)

step(
    id = "reception",
    name = "Reception",
    instruction = "Greet the customer with “hello”, keep the 🙂 emoji and do not rewrite the comment.",
    fields = [
        field("name", "Name", kind = "text", required = True),
    ],
    actions = [
        action("continue", "Continue", requires = ["name"], goes_to = "advanced"),
    ],
)

decision(
    id = "advanced",
    condition = function("is_priority"),
    then = "closed",
    otherwise = end("standard", result = "Standard"),
)

step(
    id = "closed",
    name = "Closed",
    instruction = "Tell the customer the case is closed — the em dash stays.",
    actions = [
        action("finish", "Finish", goes_to = end("standard", result = "Standard")),
    ],
)

def is_priority(data):
    score = int(data.get("score", 0))
    tags = data.get("tags", [])
    if "vip" in tags:
        return True
    return score > 10
"#;

fn limits() -> Limits {
    Limits::default()
}

fn example(name: &str) -> String {
    let path = format!(
        "{}/../../tests/flows/examples/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn valid(source: &str) -> Projection {
    let projection = project(source, &limits());
    let errors: Vec<String> = projection
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.is_error())
        .map(|diagnostic| format!("{:?}: {}", diagnostic.code, diagnostic.message))
        .collect();
    assert!(
        errors.is_empty(),
        "the projection found errors: {errors:?}\n{source}"
    );
    assert_eq!(projection.status, ProjectionStatus::Valid, "{source}");
    assert!(projection.ir.is_some(), "{source}");
    projection
}

#[test]
fn three_canonical_scripts_open_byte_identical() {
    for name in EXAMPLES {
        let source = example(name);
        let projection = valid(&source);
        assert_eq!(projection.version, 1, "{name}");
        assert_eq!(projection.source.as_bytes(), source.as_bytes(), "{name}");
        assert_eq!(projection.digest, sha256_of_source(&source), "{name}");
        assert_eq!(projection.source.len(), source.len(), "{name}");
        let compiled = compile(&source, &limits()).ir.expect("compiles");
        assert_eq!(projection.ir.as_ref(), Some(&compiled), "{name}");
        assert!(
            projection.anchor("flow").is_some(),
            "{name} has no flow anchor"
        );
    }
}

#[test]
fn targeted_stage_edit_preserves_surrounding_source_and_rebuilds_ir() {
    let source = example("schedule_visit.star");
    let projection = valid(&source);
    let anchor = projection.anchor("steps[1]").expect("step anchor");
    let stage = projection.slice("steps[1]").expect("step source");
    assert!(stage.starts_with("step("), "{stage}");
    let replacement = stage.replacen(
        "name = \"Confirm the visit\"",
        "name = \"Confirm the appointment\"",
        1,
    );
    assert_ne!(replacement, stage, "the fixture text changed");
    let edited = projection
        .replace_anchor("steps[1]", &replacement)
        .expect("targeted edit");
    let start = anchor.start as usize;
    let end = anchor.end as usize;
    assert_eq!(&edited[..start], &source[..start], "the prefix changed");
    assert_eq!(
        &edited[start + replacement.len()..],
        &source[end..],
        "the suffix changed"
    );
    assert_eq!(
        edited.len(),
        source.len() - (end - start) + replacement.len()
    );

    let rebuilt = valid(&edited);
    assert_eq!(rebuilt.source.as_bytes(), edited.as_bytes());
    assert_eq!(rebuilt.digest, sha256_of_source(&edited));
    let mut expected = projection.ir.clone().expect("typed IR");
    expected.steps[1].name = "Confirm the appointment".to_owned();
    assert_eq!(rebuilt.ir.as_ref(), Some(&expected));
}

#[test]
fn targeted_action_edit_preserves_surrounding_source_and_rebuilds_ir() {
    let source = example("confirm_delivery.star");
    let projection = valid(&source);
    let anchor = projection
        .anchor("steps[0].actions[0]")
        .expect("action anchor");
    let action = projection
        .slice("steps[0].actions[0]")
        .expect("action source");
    let replacement = action.replacen("\"Order located\"", "\"Order identified\"", 1);
    assert_ne!(replacement, action, "the fixture text changed");
    let edited = projection
        .replace_anchor("steps[0].actions[0]", &replacement)
        .expect("targeted edit");
    assert_eq!(
        &edited[..anchor.start as usize],
        &source[..anchor.start as usize]
    );
    assert_eq!(
        &edited[anchor.start as usize + replacement.len()..],
        &source[anchor.end as usize..]
    );

    let rebuilt = valid(&edited);
    let mut expected = projection.ir.clone().expect("typed IR");
    expected.steps[0].actions[0].label = "Order identified".to_owned();
    assert_eq!(rebuilt.ir.as_ref(), Some(&expected));
    assert_eq!(rebuilt.anchors.len(), projection.anchors.len());
}

#[test]
fn unicode_comments_and_advanced_def_survive_projection_and_edit() {
    let projection = valid(UNICODE_FIXTURE);
    assert_eq!(projection.source.as_bytes(), UNICODE_FIXTURE.as_bytes());
    assert_eq!(projection.digest, sha256_of_source(UNICODE_FIXTURE));
    assert!(
        projection
            .source
            .contains("# and an emoji 🙂. Comments keep their bytes."),
        "the comment lost bytes"
    );
    let def = projection.slice("defs[0]").expect("def anchor");
    assert!(def.starts_with("def is_priority(data):"), "{def}");
    assert!(def.contains("if \"vip\" in tags:"), "{def}");

    let anchor = projection.anchor("steps[0]").expect("step anchor");
    let stage = projection.slice("steps[0]").expect("step source");
    let replacement = stage.replacen(
        "Greet the customer with “hello”, keep the 🙂 emoji and do not rewrite the comment.",
        "Greet the customer with “hello 🙂” and keep the em dash — exactly.",
        1,
    );
    assert_ne!(replacement, stage, "the fixture text changed");
    let edited = projection
        .replace_anchor("steps[0]", &replacement)
        .expect("targeted edit");
    assert_eq!(
        &edited[..anchor.start as usize],
        &UNICODE_FIXTURE[..anchor.start as usize]
    );
    assert_eq!(
        &edited[anchor.start as usize + replacement.len()..],
        &UNICODE_FIXTURE[anchor.end as usize..]
    );

    let rebuilt = valid(&edited);
    let mut expected = projection.ir.clone().expect("typed IR");
    expected.steps[0].instruction =
        Some("Greet the customer with “hello 🙂” and keep the em dash — exactly.".to_owned());
    assert_eq!(rebuilt.ir.as_ref(), Some(&expected));
    assert!(
        rebuilt
            .source
            .contains("an emoji 🙂. Comments keep their bytes."),
        "the comment changed"
    );

    let restored = projection
        .replace_anchor("steps[0]", stage)
        .expect("identity edit");
    assert_eq!(restored.as_bytes(), UNICODE_FIXTURE.as_bytes());
}

#[test]
fn anchors_are_char_boundaries_with_unique_paths() {
    for name in EXAMPLES {
        let source = example(name);
        let projection = valid(&source);
        let mut paths = BTreeSet::new();
        for anchor in &projection.anchors {
            assert!(
                projection.source.is_char_boundary(anchor.start as usize),
                "{name}: {} start is not a char boundary",
                anchor.path
            );
            assert!(
                projection.source.is_char_boundary(anchor.end as usize),
                "{name}: {} end is not a char boundary",
                anchor.path
            );
            assert!(anchor.start < anchor.end, "{name}: empty anchor");
            assert!(paths.insert(anchor.path.clone()), "{name}: repeated path");
            let text = projection.slice(&anchor.path).expect("slice");
            let token = match anchor.kind {
                AnchorKind::Flow => "flow(",
                AnchorKind::Trigger => "trigger(",
                AnchorKind::Step => "step(",
                AnchorKind::Field => "field(",
                AnchorKind::Action => "action(",
                AnchorKind::Decision => "decision(",
                AnchorKind::Component => "send_document(",
                AnchorKind::End => "end(",
                AnchorKind::Def => "def ",
                AnchorKind::Destination => continue,
            };
            assert!(
                text.starts_with(token),
                "{name}: {} starts with {text:?}",
                anchor.path
            );
        }
        for kind in [
            AnchorKind::Flow,
            AnchorKind::Trigger,
            AnchorKind::Step,
            AnchorKind::End,
        ] {
            assert!(
                projection.anchors.iter().any(|anchor| anchor.kind == kind),
                "{name} has no {kind:?} anchor"
            );
        }
        let decisions = projection.ir.as_ref().expect("IR").decisions.len();
        assert_eq!(
            projection
                .anchors
                .iter()
                .filter(|anchor| anchor.kind == AnchorKind::Decision)
                .count(),
            decisions,
            "{name}: decision anchors"
        );
        let defs = projection.ir.as_ref().expect("IR").defs.len();
        assert_eq!(
            projection
                .anchors
                .iter()
                .filter(|anchor| anchor.kind == AnchorKind::Def)
                .count(),
            defs,
            "{name}: def anchors"
        );
    }
}

#[test]
fn diagnostics_carry_code_severity_position_and_editor_path() {
    let source = r#"flow(
    id = "broken",
    name = "Broken",
    start = "opening",
    trigger = trigger(
        when = "The customer wants help.",
        not_when = "The customer does not want help.",
        examples = ["help"],
    ),
)

step(
    id = "opening",
    name = "Opening",
    actions = [action("next", "Next", goes_to = "missing")],
)
"#;
    let projection = project(source, &limits());
    assert_eq!(projection.status, ProjectionStatus::Invalid);
    assert!(projection.ir.is_none());
    assert_eq!(projection.source.as_bytes(), source.as_bytes());
    assert_eq!(projection.digest, sha256_of_source(source));
    let destination = projection
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.code.as_text() == "FLX15")
        .expect("unknown destination diagnostic");
    assert_eq!(destination.severity.as_text(), "error");
    assert!(destination.line.is_some(), "{destination:?}");
    assert!(destination.column.is_some(), "{destination:?}");
    assert_eq!(
        destination.path.as_deref(),
        Some("steps[0].actions[0].goes_to"),
        "{destination:?}"
    );
    for diagnostic in &projection.diagnostics {
        assert!(!diagnostic.code.as_text().is_empty());
        assert!(
            diagnostic.line.is_some() && diagnostic.column.is_some(),
            "{diagnostic:?}"
        );
    }
}

#[test]
fn boundary_oversize_source_is_an_explicit_stop() {
    let source = "a".repeat(limits().max_source_bytes + 1);
    let projection = project(&source, &limits());
    assert_eq!(projection.status, ProjectionStatus::Stopped);
    assert!(projection.ir.is_none());
    assert_eq!(projection.source.as_bytes(), source.as_bytes());
    assert_eq!(projection.digest, sha256_of_source(&source));
    let stop = projection.stop.as_ref().expect("explicit stop");
    assert_eq!(stop.code, "FLX02");
    assert_eq!(stop.actual, source.len() as u64);
    assert_eq!(stop.limit, limits().max_source_bytes as u64);
    assert!(
        projection
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code.as_text() == "FLX02")
    );
    assert!(
        projection.replace_anchor("flow", "").is_none(),
        "a stopped document has no recoverable anchor"
    );
}

#[test]
fn empty_source_projects_as_invalid_without_panicking() {
    let projection = project("", &limits());
    assert_eq!(projection.status, ProjectionStatus::Invalid);
    assert!(projection.ir.is_none());
    assert!(projection.source.is_empty());
    assert_eq!(projection.digest, sha256_of_source(""));
    assert!(projection.stop.is_none());
    assert!(
        projection
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code.as_text() == "FLX10")
    );
}

#[test]
fn projection_is_deterministic_and_digest_is_sha256() {
    let source = example("triage_support.star");
    let first = project(&source, &limits());
    let second = project(&source, &limits());
    assert_eq!(first, second);
    assert_eq!(first.digest.len(), 64);
    assert!(
        first
            .digest
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    );
    assert_ne!(
        first.digest,
        sha256_of_source(&example("schedule_visit.star"))
    );
    assert_eq!(
        sha256_of_source("abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}
