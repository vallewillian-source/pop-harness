use std::time::{Duration, Instant};

use poph_flows::authoring::{AnchorKind, project};
use poph_flows::compiler::MAX_SOURCE_BYTES;
use poph_flows::{Code, Compiled, Limits, LoadFailure, compile, load};

const BASE: &str = r#"flow(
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
    fields = [field("name", "Name", required = True)],
    actions = [action("next", "Next", requires = ["name"], goes_to = end("ready", result = "Done"))],
)
"#;

fn limits() -> Limits {
    Limits::default()
}

fn compiles(source: &str) -> Compiled {
    compile(source, &limits())
}

fn example(name: &str) -> String {
    let path = format!(
        "{}/../../tests/flows/examples/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn with_rule(rule: &str) -> String {
    format!(
        "{BASE}\ndecision(\n    id = \"choice\",\n    condition = {rule},\n    then = \"entry\",\n    otherwise = \"entry\",\n)\n"
    )
}

struct Case {
    code: Code,
    source: String,
    limits: Limits,
    line: u32,
    column: u32,
}

fn positions() -> Vec<(Code, u32, u32)> {
    vec![
        (Code::Syntax, 3, 1),
        (Code::SourceTooLarge, 1, 1),
        (Code::Dialect, 1, 1),
        (Code::LoadLimit, 1, 1),
        (Code::InvalidTopLevel, 1, 1),
        (Code::WrongType, 15, 48),
        (Code::UnknownName, 20, 14),
        (Code::MissingFlow, 1, 1),
        (Code::MissingArgument, 1, 1),
        (Code::UnknownArgument, 15, 52),
        (Code::InvalidId, 2, 10),
        (Code::DuplicateId, 20, 10),
        (Code::UnknownDestination, 16, 70),
        (Code::DivergentEnd, 22, 51),
        (Code::UnknownRequirement, 16, 50),
        (Code::InvalidOptions, 15, 21),
        (Code::InvalidRuleOrActor, 15, 14),
        (Code::UnknownType, 15, 44),
        (Code::MalformedCombinator, 21, 23),
        (Code::UnknownField, 21, 23),
        (Code::DecisionCycle, 19, 1),
        (Code::InvalidDef, 19, 1),
        (Code::InvalidVariable, 15, 37),
        (Code::ForbiddenInterpolation, 15, 19),
        (Code::NodeLimit, 1, 1),
        (Code::InvalidNumber, 16, 92),
        (Code::StageWithoutAction, 12, 1),
        (Code::Unreachable, 19, 1),
        (Code::UnusedField, 15, 21),
        (Code::OutsideOptions, 21, 23),
        (Code::ContradictoryCondition, 21, 17),
        (Code::TriggerWithoutExamples, 5, 15),
        (Code::TriggerWithoutNegative, 5, 15),
        (Code::NotificationWithoutVariable, 16, 119),
        (Code::VariableWithoutField, 15, 37),
        (Code::TextComparison, 21, 25),
        (Code::UnusedDef, 19, 1),
        (Code::ActorWithoutAction, 15, 14),
        (Code::VariableFromOwnStep, 15, 37),
        (Code::LongText, 15, 19),
        (Code::InvalidEffect, 16, 49),
        (Code::DocumentDeclaration, 19, 1),
        (Code::UnknownSource, 23, 15),
        (Code::IncompatibleSource, 23, 15),
        (Code::ComponentRoute, 4, 13),
        (Code::OptionalSource, 23, 15),
    ]
}

fn position_expected(code: Code) -> (u32, u32) {
    positions()
        .into_iter()
        .find(|(c, _, _)| *c == code)
        .map(|(_, line, column)| (line, column))
        .unwrap_or_else(|| panic!("{code} without the expected position"))
}

fn case(code: Code, source: impl Into<String>) -> Case {
    let (line, column) = position_expected(code);
    Case {
        code,
        source: source.into(),
        limits: limits(),
        line,
        column,
    }
}

fn cases() -> Vec<Case> {
    let (line_load, column_load) = position_expected(Code::LoadLimit);
    vec![
        case(Code::Syntax, "flow(\n    id = \"test\",\n"),
        case(Code::SourceTooLarge, "#".repeat(MAX_SOURCE_BYTES + 1)),
        case(
            Code::Dialect,
            format!("load(\"other.star\", \"help\")\n{BASE}"),
        ),
        Case {
            code: Code::LoadLimit,
            source: BASE.to_owned(),
            limits: Limits {
                max_heap_bytes: 1,
                ..limits()
            },
            line: line_load,
            column: column_load,
        },
        case(Code::InvalidTopLevel, format!("counter = 0\n{BASE}")),
        case(
            Code::WrongType,
            BASE.replace("required = True", "required = \"yes\""),
        ),
        case(
            Code::UnknownName,
            format!("{BASE}\ndef mine(data):\n    opened = open(\"x.txt\")\n    return len(opened) > 0\n"),
        ),
        case(
            Code::MissingFlow,
            "step(\n    id = \"entry\",\n    name = \"Entry\",\n)\n",
        ),
        case(
            Code::MissingArgument,
            BASE.replace("    start = \"entry\",\n", ""),
        ),
        case(
            Code::UnknownArgument,
            BASE.replace("required = True", "obrigatorioo = True"),
        ),
        case(
            Code::InvalidId,
            BASE.replace("id = \"test\"", "id = \"Bad Test\""),
        ),
        case(
            Code::DuplicateId,
            format!("{BASE}\nstep(\n    id = \"entry\",\n    name = \"Repeated\",\n    actions = [action(\"other\", \"Other\", goes_to = end(\"repeated\"))],\n)\n"),
        ),
        case(
            Code::UnknownDestination,
            BASE.replace(
                "goes_to = end(\"ready\", result = \"Done\")",
                "goes_to = \"does_not_exist\"",
            ),
        ),
        case(
            Code::DivergentEnd,
            format!("{BASE}\nstep(\n    id = \"other\",\n    name = \"Other\",\n    actions = [action(\"leave\", \"Leave\", goes_to = end(\"ready\", result = \"Other\"))],\n)\n"),
        ),
        case(
            Code::UnknownRequirement,
            BASE.replace("requires = [\"name\"]", "requires = [\"cep\"]"),
        ),
        case(
            Code::InvalidOptions,
            BASE.replace(
                "field(\"name\", \"Name\", required = True)",
                "field(\"name\", \"Name\", kind = \"option\", required = True)",
            ),
        ),
        case(
            Code::InvalidRuleOrActor,
            BASE.replace(
                "    name = \"Entry\",\n",
                "    name = \"Entry\",\n    actors = [\"client\"],\n",
            ),
        ),
        case(
            Code::UnknownType,
            BASE.replace(
                "field(\"name\", \"Name\", required = True)",
                "field(\"name\", \"Name\", kind = \"phone\", required = True)",
            ),
        ),
        case(Code::MalformedCombinator, with_rule("equal(\"name\", \"x\")")),
        case(Code::UnknownField, with_rule("equal(\"entry.cep\", \"x\")")),
        case(
            Code::DecisionCycle,
            format!(
                "{BASE}\ndecision(\n    id = \"a\",\n    condition = equal(\"entry.name\", \"x\"),\n    then = \"b\",\n    otherwise = \"b\",\n)\n\ndecision(\n    id = \"b\",\n    condition = equal(\"entry.name\", \"x\"),\n    then = \"a\",\n    otherwise = \"a\",\n)\n"
            ),
        ),
        case(
            Code::InvalidDef,
            format!("{BASE}\ndef mine(data, extra):\n    return True\n"),
        ),
        case(
            Code::InvalidVariable,
            BASE.replace(
                "    name = \"Entry\",\n",
                "    name = \"Entry\",\n    on_enter = [message_to_customer(\"Hello {client.name}\")],\n",
            ),
        ),
        case(
            Code::ForbiddenInterpolation,
            BASE.replace(
                "    name = \"Entry\",\n",
                "    name = \"Entry\",\n    instruction = \"See {entry.name}\",\n",
            ),
        ),
        case(Code::NodeLimit, flow_with_61_nodes()),
        case(
            Code::InvalidNumber,
            BASE.replace(
                "requires = [\"name\"], ",
                "requires = [\"name\"], effects = [notify_whatsapp(to = \"123\", message = \"Order {entry.name}\")], ",
            ),
        ),
        case(
            Code::StageWithoutAction,
            BASE.replace(
                "    actions = [action(\"next\", \"Next\", requires = [\"name\"], goes_to = end(\"ready\", result = \"Done\"))],\n",
                "",
            ),
        ),
        case(
            Code::Unreachable,
            format!("{BASE}\nstep(\n    id = \"island\",\n    name = \"Island\",\n    actions = [action(\"leave\", \"Leave\", goes_to = end(\"island_end\"))],\n)\n"),
        ),
        case(Code::UnusedField, BASE.replace("requires = [\"name\"], ", "")),
        case(
            Code::OutsideOptions,
            format!(
                "{}\ndecision(\n    id = \"choice\",\n    condition = equal(\"entry.name\", \"maybe\"),\n    then = \"entry\",\n    otherwise = \"entry\",\n)\n",
                BASE.replace(
                    "field(\"name\", \"Name\", required = True)",
                    "field(\"name\", \"Name\", kind = \"option\", options = [\"yes\", \"no\"], required = True)",
                )
            ),
        ),
        case(
            Code::ContradictoryCondition,
            with_rule("all_of(equal(\"entry.name\", \"x\"), different(\"entry.name\", \"x\"))"),
        ),
        case(
            Code::TriggerWithoutExamples,
            BASE.replace("        examples = [\"I want to test\"],\n", ""),
        ),
        case(
            Code::TriggerWithoutNegative,
            BASE.replace("        not_when = \"The customer does not want to test.\",\n", ""),
        ),
        case(
            Code::NotificationWithoutVariable,
            BASE.replace(
                "requires = [\"name\"], ",
                "requires = [\"name\"], effects = [notify_whatsapp(to = \"5521999990000\", message = \"Order delivered\")], ",
            ),
        ),
        case(
            Code::VariableWithoutField,
            BASE.replace(
                "    name = \"Entry\",\n",
                "    name = \"Entry\",\n    on_enter = [message_to_customer(\"Hello {entry.zip}\")],\n",
            ),
        ),
        case(Code::TextComparison, with_rule("greater(\"entry.name\", \"10\")")),
        case(
            Code::UnusedDef,
            format!("{BASE}\ndef mine(data):\n    return True\n"),
        ),
        case(
            Code::ActorWithoutAction,
            BASE.replace(
                "    name = \"Entry\",\n",
                "    name = \"Entry\",\n    actors = [\"agent\", \"attendant\"],\n",
            )
            .replace(
                "action(\"next\", \"Next\",",
                "action(\"next\", \"Next\", actor = \"agent\",",
            ),
        ),
        case(
            Code::VariableFromOwnStep,
            BASE.replace(
                "    name = \"Entry\",\n",
                "    name = \"Entry\",\n    on_enter = [message_to_customer(\"Hello {entry.name}\")],\n",
            ),
        ),
        case(
            Code::LongText,
            BASE.replace(
                "    name = \"Entry\",\n",
                &format!("    name = \"Entry\",\n    instruction = \"{}\",\n", "a".repeat(1200)),
            ),
        ),
        case(Code::InvalidEffect, invalid_calendar_flow()),
        case(Code::DocumentDeclaration, component_missing_document()),
        case(Code::UnknownSource, component_unknown_source()),
        case(Code::IncompatibleSource, component_attachment_source()),
        case(Code::ComponentRoute, component_as_start()),
        case(Code::OptionalSource, component_optional_source()),
    ]
}

fn component_missing_document() -> String {
    format!(
        "{BASE}\nsend_document(\n    id = \"send\",\n    name = \"Send\",\n    goes_to = end(\"ready\", result = \"Done\"),\n)\n"
    )
}

fn component_unknown_source() -> String {
    format!(
        "{BASE}\nsend_document(\n    id = \"send\",\n    name = \"Send\",\n    document = \"file_1\",\n    values = [document_value(\"name\", source = \"entry.zip\")],\n    goes_to = end(\"ready\", result = \"Done\"),\n)\n"
    )
}

fn component_attachment_source() -> String {
    let base = BASE.replace(
        "field(\"name\", \"Name\", required = True)",
        "field(\"name\", \"Name\", kind = \"attachment\", required = True)",
    );
    format!(
        "{base}\nsend_document(\n    id = \"send\",\n    name = \"Send\",\n    document = \"file_1\",\n    values = [document_value(\"name\", source = \"entry.name\")],\n    goes_to = end(\"ready\", result = \"Done\"),\n)\n"
    )
}

fn component_as_start() -> String {
    let base = BASE.replace("start = \"entry\"", "start = \"send\"");
    format!(
        "{base}\nsend_document(\n    id = \"send\",\n    name = \"Send\",\n    document = \"file_1\",\n    goes_to = end(\"ready\", result = \"Done\"),\n)\n"
    )
}

fn component_optional_source() -> String {
    let base = BASE.replace(
        "    actions = [action(\"next\", \"Next\", requires = [\"name\"], goes_to = end(\"ready\", result = \"Done\"))],",
        "    actions = [action(\"next\", \"Next\", requires = [\"name\"], goes_to = \"send\"), action(\"skip\", \"Skip\", goes_to = \"send\")],",
    );
    format!(
        "{base}\nsend_document(\n    id = \"send\",\n    name = \"Send\",\n    document = \"file_1\",\n    values = [document_value(\"name\", source = \"entry.name\")],\n    goes_to = end(\"ready\", result = \"Done\"),\n)\n"
    )
}

fn invalid_calendar_flow() -> String {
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
    fields = [field("data", "Data", required = True)],
    on_enter = [sync_calendar("create", start = "22/11/2026 14:42")],
    actions = [action("next", "Next", requires = ["data"], goes_to = end("ready"))],
)
"#
    .to_owned()
}

fn flow_with_61_nodes() -> String {
    let mut source = String::from(
        "flow(\n    id = \"large\",\n    name = \"Large\",\n    start = \"e0\",\n    trigger = trigger(\n        when = \"The customer wants to test.\",\n        not_when = \"The customer does not want to test.\",\n        examples = [\"I want to test\"],\n    ),\n)\n\n",
    );
    for index in 0..31 {
        source.push_str(&format!(
            "step(\n    id = \"e{index}\",\n    name = \"Step {index}\",\n    actions = [action(\"next\", \"Next\", goes_to = end(\"f{index}\"))],\n)\n\n"
        ));
    }
    source
}

#[test]
fn def_with_name_declaration_and_refused_with_position() {
    for name in ["step", "flow", "send_document", "document_value"] {
        let source = format!("{BASE}\ndef {name}(data):\n    return True\n");
        let compiled = compiles(&source);
        let diagnostic = compiled
            .diagnostics
            .iter()
            .find(|d| d.code == Code::InvalidDef)
            .unwrap_or_else(|| {
                panic!(
                    "`def {name}(data)` should give FLX24; diagnostics: {:?}",
                    compiled.diagnostics
                )
            });
        assert_eq!(
            (diagnostic.line, diagnostic.column),
            (Some(19), Some(1)),
            "`def {name}` has to point at the start of the declaration: {diagnostic}"
        );
        assert!(
            diagnostic.message.contains(name),
            "the message has to say which name is reserved: {}",
            diagnostic.message
        );
        assert!(compiled.ir.is_none(), "a form error does not generate IR");
    }
}

#[test]
fn base_flow_has_no_diagnostic() {
    let compiled = compiles(BASE);
    assert!(
        compiled.diagnostics.is_empty(),
        "the base flow has to pass clean: {:?}",
        compiled.diagnostics
    );
    assert!(compiled.ir.is_some(), "the base flow has to generate IR");
}

#[test]
fn each_code_list_closed_has_case() {
    let mut seen: Vec<Code> = cases().iter().map(|case| case.code).collect();
    let total = seen.len();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), total, "two cases for the same code");
    assert_eq!(seen.len(), 46, "the closed list has 46 compiler codes");
    for code in Code::from_compiler() {
        assert!(
            seen.contains(&code),
            "{code} without a case that triggers it"
        );
    }
}

#[test]
fn each_diagnostic_points_line_and_column_passage() {
    let mut failures: Vec<String> = Vec::new();
    for case in cases() {
        let compiled = compile(&case.source, &case.limits);
        let Some(diagnostic) = compiled.diagnostics.iter().find(|d| d.code == case.code) else {
            failures.push(format!(
                "{} did not appear (diagnostics: {:?})",
                case.code, compiled.diagnostics
            ));
            continue;
        };
        if (diagnostic.line, diagnostic.column) != (Some(case.line), Some(case.column)) {
            failures.push(format!(
                "{} at {:?}:{:?} (expected {}:{}); excerpt: {}",
                case.code,
                diagnostic.line,
                diagnostic.column,
                case.line,
                case.column,
                diagnostic.message
            ));
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

#[test]
fn base_flow_fires_none_of_41_codes() {
    let compiled = compiles(BASE);
    for code in Code::from_compiler() {
        assert!(
            !compiled.diagnostics.iter().any(|d| d.code == code),
            "{code} should not appear in a correct flow"
        );
    }
}

#[test]
fn error_blocks_ir_and_notice_does_not() {
    for case in cases() {
        let compiled = compile(&case.source, &case.limits);
        let error = !matches!(
            case.code,
            Code::StageWithoutAction
                | Code::Unreachable
                | Code::UnusedField
                | Code::OutsideOptions
                | Code::ContradictoryCondition
                | Code::TriggerWithoutExamples
                | Code::TriggerWithoutNegative
                | Code::NotificationWithoutVariable
                | Code::VariableWithoutField
                | Code::TextComparison
                | Code::UnusedDef
                | Code::ActorWithoutAction
                | Code::VariableFromOwnStep
                | Code::LongText
                | Code::OptionalSource
        );
        assert_eq!(
            compiled.has_error(),
            error,
            "{} should {}block the publication",
            case.code,
            if error { "" } else { "not " }
        );
        if error {
            assert!(
                compiled.ir.is_none(),
                "{} is an error, so no IR can come out",
                case.code
            );
        }
    }
}

#[test]
#[ignore]
fn inventario() {
    for case in cases() {
        let compiled = compile(&case.source, &case.limits);
        match compiled.diagnostics.iter().find(|d| d.code == case.code) {
            Some(d) => {
                let line = case
                    .source
                    .lines()
                    .nth(d.line.unwrap_or(1) as usize - 1)
                    .unwrap_or("<outside the text>");
                println!(
                    "{} => {:?}:{:?} | {}\n    {}",
                    case.code, d.line, d.column, d.message, line
                );
            }
            None => println!(
                "{} => MISSING (has {:?})",
                case.code,
                compiled
                    .diagnostics
                    .iter()
                    .map(|d| d.code)
                    .collect::<Vec<_>>()
            ),
        }
    }
}

#[test]
fn three_examples_compile_to_golden_ir() {
    for name in [
        "schedule_visit.star",
        "triage_support.star",
        "confirm_delivery.star",
    ] {
        let source = example(name);
        let compiled = compiles(&source);
        assert!(
            compiled.diagnostics.is_empty(),
            "{name} has a diagnostic: {:?}",
            compiled.diagnostics
        );
        let ir = compiled.ir.expect("the example has to generate IR");
        let path = format!(
            "{}/../../tests/flows/ir/{}.json",
            env!("CARGO_MANIFEST_DIR"),
            name.trim_end_matches(".star")
        );
        let golden = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!("{path}: {error} — rode `cargo test -p poph-flows -- --ignored generate_golden`")
        });
        let expected_ir = serde_json::from_str(&golden).expect("the golden file is IR JSON");
        assert_eq!(
            ir, expected_ir,
            "the IR of {name} does not match the golden file"
        );
        assert_eq!(
            ir.to_json(),
            expected_json(&path),
            "the compact form of {name} is not the stored one"
        );
    }
}

fn expected_json(path: &str) -> String {
    let text = std::fs::read_to_string(path).expect("readable golden file");
    let ir: poph_flows::Ir = serde_json::from_str(&text).expect("the golden file is IR");
    ir.to_json()
}

#[test]
#[ignore]
fn generates_golden() {
    for name in [
        "schedule_visit.star",
        "triage_support.star",
        "confirm_delivery.star",
    ] {
        let source = example(name);
        let compiled = compiles(&source);
        assert!(
            compiled.diagnostics.is_empty(),
            "{name} has a diagnostic: {:?}",
            compiled.diagnostics
        );
        let ir = compiled.ir.expect("the example has to generate IR");
        let path = format!(
            "{}/../../tests/flows/ir/{}.json",
            env!("CARGO_MANIFEST_DIR"),
            name.trim_end_matches(".star")
        );
        std::fs::create_dir_all(
            std::path::Path::new(&path)
                .parent()
                .expect("the golden folder exists"),
        )
        .expect("create the golden folder");
        std::fs::write(&path, serde_json::to_string_pretty(&ir).unwrap() + "\n")
            .unwrap_or_else(|error| panic!("{path}: {error}"));
        println!("stored {path}");
    }
}

#[test]
fn two_compilations_produce_same_ir_byte_for_byte() {
    for name in ["triage_support.star", "confirm_delivery.star"] {
        let source = example(name);
        let first_pass = compiles(&source).ir.expect("IR").to_json();
        let second_pass = compiles(&source).ir.expect("IR").to_json();
        assert_eq!(first_pass, second_pass, "{name} is not deterministic");
    }
}

#[test]
fn two_threads_compile_same_text_with_same_ir() {
    let source = example("triage_support.star");
    let expected_json = compiles(&source).ir.expect("IR").to_json();
    let results: Vec<String> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let source = source.clone();
                scope.spawn(move || compiles(&source).ir.expect("IR").to_json())
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("thread without panic"))
            .collect()
    });
    for result in results {
        assert_eq!(result, expected_json, "the IR changed between threads");
    }
}

#[test]
fn pathological_script_ends_with_error_without_hanging() {
    let cases: Vec<(&str, String)> = vec![
        ("load", format!("load(\"other.star\", \"x\")\n{BASE}")),
        (
            "while",
            format!(
                "{BASE}\ndef spins_forever(data):\n    while True:\n        pass\n    return True\n"
            ),
        ),
        (
            "recursion",
            format!("{BASE}\ndef spins(data):\n    return spins(data)\n"),
        ),
        (
            "monster allocation",
            BASE.replace(
                "    name = \"Entry\",\n",
                "    name = \"Entry\",\n    instruction = \"x\" * 1000000000,\n",
            ),
        ),
        (
            "clock",
            format!("{BASE}\ndef now(data):\n    return time.time() > 0\n"),
        ),
        (
            "file",
            format!(
                "{BASE}\ndef read_file(data):\n    return open(\"/etc/passwd\").read() != \"\"\n"
            ),
        ),
        (
            "network",
            format!("{BASE}\ndef download(data):\n    return socket.gethostname() != \"\"\n"),
        ),
        (
            "random_value",
            format!("{BASE}\ndef lucky(data):\n    return random.random() > 0.5\n"),
        ),
    ];
    for (name, source) in cases {
        let beginning = Instant::now();
        let compiled = compiles(&source);
        let elapsed = beginning.elapsed();
        assert!(
            compiled.has_error(),
            "case `{name}` had to end with an error, and it passed"
        );
        assert!(
            elapsed < Duration::from_secs(2),
            "case `{name}` took {elapsed:?}"
        );
    }
}

#[test]
fn foreign_input_does_not_crash_compiler() {
    let cases = [
        "",
        "   \n\n\t\n",
        "# comment only\n",
        "def mine(data):\n    return True\n",
        "flow()\n",
        "flow(trigger = \"x\")\n",
        "step()\n",
        "decision()\n",
        "\\u{feff}flow(\n",
        "flow(\n    id = \"abc\",\n    name = \"A\",\n    start = \"et\",\n    trigger = trigger(when = \"q\"),\n)\nstep(\n    id = \"et\",\n    name = \"E\",\n    actions = [action(\"ir\", \"Ir\", goes_to = end(\"end_ok\"))],\n)\n",
    ];
    for source in cases {
        let compiled = compiles(source);
        let _ = compiled.ir();
        if let Some(ir) = &compiled.ir {
            let read = poph_flows::Ir::from_json(&ir.to_json()).expect("the IR returns from JSON");
            assert_eq!(&read, ir, "IR round trip at {source:?}");
        }
    }
    assert!(compiles(cases[cases.len() - 1]).ir.is_some());
    assert!(
        compiles("")
            .diagnostics
            .iter()
            .any(|d| d.code == Code::MissingFlow)
    );
}

#[test]
fn source_large_and_refused_before_compile() {
    let source = format!("{BASE}\n{}", "#".repeat(MAX_SOURCE_BYTES));
    let compiled = compiles(&source);
    assert!(compiled.has_error());
    assert_eq!(compiled.diagnostics[0].code, Code::SourceTooLarge);
    assert!(compiled.ir.is_none());
}

#[test]
fn load_limits_are_really_enabled() {
    let tight = Limits {
        load_deadline: Duration::ZERO,
        ..Limits::default()
    };
    let compiled = compile(BASE, &tight);
    assert!(
        compiled
            .diagnostics
            .iter()
            .any(|d| d.code == Code::LoadLimit),
        "a zero deadline had to blow the load limit: {:?}",
        compiled.diagnostics
    );
    assert!(compiles(BASE).ir.is_some());
}

#[test]
fn load_accepts_ir_that_came_from_own_text() {
    let source = example("schedule_visit.star");
    let ir = compiles(&source).ir.expect("IR");
    let loaded = load(&ir, &source, &limits()).expect("the IR of the text has to load");
    assert_eq!(loaded, ir);
}

#[test]
fn load_refuses_tampered_ir_with_divergent_ir() {
    let source = example("schedule_visit.star");
    let mut ir = compiles(&source).ir.expect("IR");
    ir.steps[1].actions[0].label = "Visit agreed (adulterado)".to_owned();
    match load(&ir, &source, &limits()) {
        Err(LoadFailure::Divergent { flow, reason }) => {
            assert_eq!(flow, "schedule_visit");
            assert!(
                reason.contains("the steps"),
                "the reason has to say what diverged: {reason}"
            );
        }
        other => panic!("should fail with ir_divergent, and returned {other:?}"),
    }
}

#[test]
fn load_refuses_text_that_does_not_compile() {
    let source = example("schedule_visit.star");
    let ir = compiles(&source).ir.expect("IR");
    let quebrado = source.replace("start = \"collect\",", "");
    match load(&ir, &quebrado, &limits()) {
        Err(LoadFailure::Form(diagnostics)) => {
            assert!(
                diagnostics.iter().any(|d| d.code == Code::MissingArgument),
                "expected FLX11: {diagnostics:?}"
            );
            assert_eq!(LoadFailure::Form(diagnostics).code(), "invalid_flow");
        }
        other => panic!("should fail on form, and returned {other:?}"),
    }
}

#[test]
fn ir_ignores_unknown_field_on_read() {
    let source = example("schedule_visit.star");
    let ir = compiles(&source).ir.expect("IR");
    let mut json: serde_json::Value = serde_json::from_str(&ir.to_json()).expect("JSON");
    json["future_field"] = serde_json::json!({"anything": "coisa"});
    let read = poph_flows::Ir::from_json(&json.to_string()).expect("an unknown field is ignored");
    assert_eq!(read, ir);
}

fn schedule_flow() -> String {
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
    actions = [action(
        "close",
        "Close",
        effects = [sync_calendar("remove")],
        goes_to = end("ready"),
    )],
)
"#
    .to_owned()
}

#[test]
fn calendar_effect_compiles_create_update_and_remove() {
    let compiled = compiles(&schedule_flow());
    assert!(
        compiled.diagnostics.is_empty(),
        "the schedule flow has to pass clean: {:?}",
        compiled.diagnostics
    );
    let ir = compiled.ir.expect("Schedule IR");
    let value: serde_json::Value = serde_json::from_str(&ir.to_json()).expect("IR JSON");
    assert_eq!(
        value["steps"][0]["actions"][0]["effects"][0],
        serde_json::json!({
            "kind": "sync_calendar",
            "operation": "create",
            "start": "{entry.data}",
            "end": "{entry.end}",
            "title": "Visit {case.id}",
            "location": "{entry.address}",
            "executor": "{entry.executor}",
        })
    );
    assert_eq!(
        value["steps"][1]["on_enter"][0],
        serde_json::json!({
            "kind": "sync_calendar",
            "operation": "update",
            "start": "{entry.data}",
            "end": null,
            "title": null,
            "location": null,
            "executor": null,
        }),
        "missing optional arguments come out as null in schema version 1"
    );
    assert_eq!(
        value["steps"][1]["actions"][0]["effects"][0],
        serde_json::json!({
            "kind": "sync_calendar",
            "operation": "remove",
            "start": null,
            "end": null,
            "title": null,
            "location": null,
            "executor": null,
        })
    );
}

fn schedule_with_effect(effect: &str) -> String {
    format!(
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
    fields = [field("data", "Data", required = True)],
    actions = [action("next", "Next", requires = ["data"], effects = [{effect}], goes_to = end("ready"))],
)
"#
    )
}

#[test]
fn calendar_effect_refuses_every_invalid_form() {
    for (effect, code) in [
        (
            "sync_calendar(\"delete\", start = \"2027-01-10T18:00:00-03:00\")",
            Code::InvalidEffect,
        ),
        ("sync_calendar()", Code::MissingArgument),
        (
            "sync_calendar(\"remove\", start = \"2027-01-10T18:00:00-03:00\")",
            Code::UnknownArgument,
        ),
        ("sync_calendar(\"create\")", Code::MissingArgument),
        (
            "sync_calendar(\"create\", start = \"2027-01-10 18:00\")",
            Code::InvalidEffect,
        ),
        (
            "sync_calendar(\"update\", start = \"2027-01-10T18:00:00-03:00\", end = \"2027-01-10T17:00:00-03:00\")",
            Code::InvalidEffect,
        ),
        (
            "sync_calendar(\"create\", start = \"2027-01-10T18:00:00-03:00\", when = \"x\")",
            Code::UnknownArgument,
        ),
        (
            "sync_calendar(\"create\", start = \"{client.name}\")",
            Code::InvalidVariable,
        ),
    ] {
        let compiled = compiles(&schedule_with_effect(effect));
        assert!(
            compiled
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == code && diagnostic.is_error()),
            "`{effect}` devia dar {code}: {:?}",
            compiled.diagnostics
        );
    }
}

#[test]
fn calendar_effect_warns_but_compiles_with_unknown_field_variable() {
    let compiled = compiles(&schedule_with_effect(
        "sync_calendar(\"create\", start = \"{entry.does_not_exist}\")",
    ));
    assert!(
        compiled.ir.is_some(),
        "an unknown variable is a warning, not an error: {:?}",
        compiled.diagnostics
    );
    assert!(
        compiled
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.code == Code::VariableWithoutField),
        "{:?}",
        compiled.diagnostics
    );
}

#[test]
fn components_are_absent_from_json_when_empty() {
    let compiled = compiles(BASE);
    let ir = compiled.ir.expect("base IR");
    assert!(ir.components.is_empty());
    let value = serde_json::to_value(&ir).expect("IR JSON");
    assert!(
        value.get("components").is_none(),
        "components must disappear from JSON when empty: {value}"
    );
}

fn component_source() -> String {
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
        action("done", "Done", goes_to = end("sent", result = "Sent")),
    ],
)

send_document(
    id = "send_doc",
    name = "Send document",
    document = "file_1",
    message = "Here it is.",
    values = [
        document_value("name", source = "collect.name"),
        document_value("plan", source = "collect.plan", equals = "annual"),
        document_value("validity", fixed = "30 days"),
        document_value("accepted", fixed = True),
        document_value("declined", fixed = False),
        document_value("notes", blank = True),
    ],
    goes_to = "confirm",
)
"#
    .to_owned()
}

#[test]
fn send_document_compiles_to_the_component_contract() {
    let compiled = compiles(&component_source());
    let ir = compiled.ir.expect("component IR");
    assert_eq!(ir.schema_version, 1);
    let value = serde_json::to_value(&ir).expect("IR JSON");
    assert_eq!(
        value["components"],
        serde_json::json!([{
            "kind": "send_document",
            "id": "send_doc",
            "name": "Send document",
            "document": "file_1",
            "message": "Here it is.",
            "values": [
                { "field": "name", "source": { "kind": "collected", "path": "collect.name" } },
                { "field": "plan", "source": { "kind": "collected_equals", "path": "collect.plan", "value": "annual" } },
                { "field": "validity", "source": { "kind": "fixed", "value": "30 days" } },
                { "field": "accepted", "source": { "kind": "fixed_mark", "value": true } },
                { "field": "declined", "source": { "kind": "fixed_mark", "value": false } },
                { "field": "notes", "source": { "kind": "blank" } }
            ],
            "goes_to": { "kind": "step", "id": "confirm" }
        }])
    );
    assert_eq!(
        value["steps"][0]["actions"][0]["goes_to"],
        serde_json::json!({ "kind": "component", "id": "send_doc" })
    );
}

#[test]
fn send_document_destination_and_ids_share_the_node_namespace() {
    let source = component_source().replace(
        "    goes_to = \"confirm\",\n)",
        "    goes_to = \"send_other\",\n)\n\nsend_document(\n    id = \"send_other\",\n    name = \"Other\",\n    document = \"file_2\",\n    goes_to = end(\"sent\", result = \"Sent\"),\n)",
    );
    let compiled = compiles(&source);
    let ir = compiled.ir.expect("component IR");
    assert_eq!(ir.components[0].goes_to().id(), "send_other");
    assert_eq!(ir.components[1].id(), "send_other");
    assert_eq!(
        serde_json::to_value(&ir).expect("IR JSON")["components"][0]["goes_to"],
        serde_json::json!({ "kind": "component", "id": "send_other" })
    );

    let to_step = component_source().replace(
        "    goes_to = \"confirm\",\n)",
        "    goes_to = \"collect\",\n)",
    );
    let compiled = compiles(&to_step);
    let ir = compiled.ir.expect("component IR");
    assert_eq!(
        serde_json::to_value(&ir).expect("IR JSON")["components"][0]["goes_to"],
        serde_json::json!({ "kind": "step", "id": "collect" })
    );
    let duplicate_id = source.replace("id = \"collect\"", "id = \"send_doc\"");
    let compiled = compiles(&duplicate_id);
    assert!(
        compiled
            .diagnostics
            .iter()
            .any(|d| d.code == Code::DuplicateId),
        "expected FLX14 when a step and a component share an id: {:?}",
        compiled.diagnostics
    );
}

#[test]
fn document_value_malformed_declarations_give_flx30() {
    for values in [
        "document_value(\"name\")",
        "document_value(\"name\", source = \"collect.name\", fixed = \"x\")",
        "document_value(\"name\", source = \"collect.name\", blank = True)",
        "document_value(\"name\", fixed = \"x\", equals = \"annual\")",
        "document_value(\"name\", blank = False)",
        "document_value(\"name\", source = \"collect.name\"), document_value(\"name\", blank = True)",
    ] {
        let source = component_source().replace(
            "        document_value(\"notes\", blank = True),",
            &format!("        {values},"),
        );
        let compiled = compiles(&source);
        assert!(
            compiled
                .diagnostics
                .iter()
                .any(|d| d.code == Code::DocumentDeclaration),
            "expected FLX30 for {values}: {:?}",
            compiled.diagnostics
        );
    }
}

#[test]
fn origin_available_but_not_guaranteed_gives_flx66_warning() {
    let source =
        component_source().replace("requires = [\"name\", \"plan\"]", "requires = [\"name\"]");
    let compiled = compiles(&source);
    assert!(
        compiled
            .diagnostics
            .iter()
            .any(|d| d.code == Code::OptionalSource
                && !d.is_error()
                && d.message.contains("collect.plan")),
        "expected FLX66 warning when the origin is available but not guaranteed: {:?}",
        compiled.diagnostics
    );
    assert!(
        !compiled
            .diagnostics
            .iter()
            .any(|d| d.code == Code::UnknownSource),
        "the origin is available in the visited step: {:?}",
        compiled.diagnostics
    );
    assert!(
        !compiled
            .diagnostics
            .iter()
            .any(|d| d.code == Code::UnusedField),
        "the mapping reads the field: {:?}",
        compiled.diagnostics
    );
}

#[test]
fn origin_from_step_not_visited_before_component_gives_flx33() {
    let source = component_source()
        .replace(
            "    name = \"Confirm\",\n    actions = [",
            "    name = \"Confirm\",\n    fields = [field(\"signature\", \"Signature\")],\n    actions = [",
        )
        .replace(
            "        document_value(\"notes\", blank = True),",
            "        document_value(\"notes\", blank = True),\n        document_value(\"signature\", source = \"confirm.signature\"),",
        );
    let compiled = compiles(&source);
    assert!(
        compiled
            .diagnostics
            .iter()
            .any(|d| d.code == Code::UnknownSource && d.message.contains("confirm.signature")),
        "expected FLX33 when no path visits the origin step before the component: {:?}",
        compiled.diagnostics
    );
    assert!(
        !compiled
            .diagnostics
            .iter()
            .any(|d| d.code == Code::UnusedField),
        "the mapping reads the field even when the origin is not available: {:?}",
        compiled.diagnostics
    );
}

#[test]
fn send_document_malformed_declarations_give_flx30() {
    let values_block = "    values = [\n        document_value(\"name\", source = \"collect.name\"),\n        document_value(\"plan\", source = \"collect.plan\", equals = \"annual\"),\n        document_value(\"validity\", fixed = \"30 days\"),\n        document_value(\"accepted\", fixed = True),\n        document_value(\"declined\", fixed = False),\n        document_value(\"notes\", blank = True),\n    ],";
    let cases = [
        (
            "values is not a list",
            component_source().replace(values_block, "    values = 42,"),
        ),
        (
            "unknown document_value argument",
            component_source().replace(
                "document_value(\"notes\", blank = True)",
                "document_value(\"notes\", blank = True, typo = True)",
            ),
        ),
        (
            "unknown send_document argument",
            component_source().replace(
                "    name = \"Send document\",",
                "    name = \"Send document\",\n    typo = True,",
            ),
        ),
        (
            "document is not text",
            component_source().replace("document = \"file_1\"", "document = 42"),
        ),
    ];
    for (label, source) in cases {
        let compiled = compiles(&source);
        assert!(
            compiled
                .diagnostics
                .iter()
                .any(|d| d.code == Code::DocumentDeclaration),
            "expected FLX30 for {label}: {:?}",
            compiled.diagnostics
        );
        assert!(
            !compiled
                .diagnostics
                .iter()
                .any(|d| matches!(d.code, Code::WrongType | Code::UnknownArgument)),
            "shape errors of send_document/document_value must be FLX30, not FLX06/FLX12 ({label}): {:?}",
            compiled.diagnostics
        );
        assert!(compiled.ir.is_none(), "{label} blocks the IR");
    }
}

#[test]
fn component_anchors_use_the_component_id_and_follow_reordering() {
    let prefix = component_source()
        .split("send_document(")
        .next()
        .expect("prefix before the component")
        .to_owned();
    let block_doc = "send_document(\n    id = \"send_doc\",\n    name = \"Send document\",\n    document = \"file_1\",\n    values = [\n        document_value(\"name\", source = \"collect.name\"),\n        document_value(\"plan\", source = \"collect.plan\", equals = \"annual\"),\n    ],\n    goes_to = \"confirm\",\n)\n";
    let block_other = "send_document(\n    id = \"send_other\",\n    name = \"Other document\",\n    document = \"file_2\",\n    goes_to = \"send_doc\",\n)\n";
    let doc_first = format!("{prefix}{block_doc}\n{block_other}");
    let other_first = format!("{prefix}{block_other}\n{block_doc}");
    for (source, expects_doc_before_other) in [(doc_first, true), (other_first, false)] {
        let projection = project(&source, &limits());
        let errors: Vec<_> = projection
            .diagnostics
            .iter()
            .filter(|diagnostic| diagnostic.is_error())
            .collect();
        assert!(
            errors.is_empty(),
            "the reordered flow has errors: {errors:?}"
        );
        let doc_anchor = projection
            .anchor("components[send_doc]")
            .expect("component anchor keyed by id");
        let other_anchor = projection
            .anchor("components[send_other]")
            .expect("second component anchor keyed by id");
        assert_eq!(doc_anchor.kind, AnchorKind::Component);
        assert_eq!(other_anchor.kind, AnchorKind::Component);
        let doc_slice = projection
            .slice("components[send_doc]")
            .expect("component slice");
        let other_slice = projection
            .slice("components[send_other]")
            .expect("second component slice");
        assert!(doc_slice.starts_with("send_document("), "{doc_slice}");
        assert!(doc_slice.contains("id = \"send_doc\""), "{doc_slice}");
        assert!(other_slice.starts_with("send_document("), "{other_slice}");
        assert!(other_slice.contains("id = \"send_other\""), "{other_slice}");
        let goes_to = projection
            .anchor("components[send_doc].goes_to")
            .expect("destination anchor keyed by component id");
        assert_eq!(goes_to.kind, AnchorKind::Destination);
        assert_eq!(
            projection.slice("components[send_doc].goes_to"),
            Some("\"confirm\"")
        );
        assert_eq!(
            doc_anchor.start < other_anchor.start,
            expects_doc_before_other,
            "the offsets follow the source order"
        );
        assert!(projection.anchor("components[0]").is_none());
        assert!(projection.anchor("components[1]").is_none());
    }
}

#[test]
fn equals_on_a_non_option_origin_gives_flx34() {
    let source = component_source().replace(
        "kind = \"option\", options = [\"annual\", \"monthly\"], ",
        "",
    );
    let compiled = compiles(&source);
    assert!(
        compiled
            .diagnostics
            .iter()
            .any(|d| d.code == Code::IncompatibleSource),
        "expected FLX34 for equals on a text origin: {:?}",
        compiled.diagnostics
    );
}

#[test]
fn component_cycle_without_a_step_gives_flx35() {
    let source = component_source()
        .replace(
            "    goes_to = \"confirm\",\n)",
            "    goes_to = \"send_second\",\n)\n\nsend_document(\n    id = \"send_second\",\n    name = \"Second\",\n    document = \"file_2\",\n    goes_to = \"send_doc\",\n)",
        );
    let compiled = compiles(&source);
    assert!(
        compiled
            .diagnostics
            .iter()
            .any(|d| d.code == Code::ComponentRoute),
        "expected FLX35 for a component cycle without a step: {:?}",
        compiled.diagnostics
    );
}

#[test]
fn send_document_contract_fixture_matches_golden() {
    let fixture_dir = format!(
        "{}/../../tests/contracts/base/flows",
        env!("CARGO_MANIFEST_DIR")
    );
    let source = std::fs::read_to_string(format!("{fixture_dir}/send_document.star"))
        .expect("send_document.star contract fixture");
    let compiled = compiles(&source);
    assert!(
        compiled.diagnostics.is_empty(),
        "the send_document fixture has diagnostics: {:?}",
        compiled.diagnostics
    );
    let ir = compiled.ir.expect("fixture IR");
    let golden_text = std::fs::read_to_string(format!("{fixture_dir}/send_document.ir.json"))
        .expect("send_document.ir.json contract fixture");
    let golden: poph_flows::Ir =
        serde_json::from_str(&golden_text).expect("the contract golden file is IR JSON");
    assert_eq!(ir, golden);
    assert_eq!(
        serde_json::to_value(&ir).expect("IR JSON"),
        serde_json::from_str::<serde_json::Value>(&golden_text).expect("golden JSON")
    );
}
