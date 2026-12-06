use std::time::{Duration, Instant};

use poph_flows::compiler::Limits;
use poph_flows::ir::Rule;
use poph_flows::rules::{
    DEADLINE_TOLERANCE, Data, MAX_NESTING, RULE_DEADLINE, RuleError, RuleEvaluator, RuleLimits,
    evaluate, snapshot_from_json,
};
use poph_types::DomainError;

const SCRIPT: &str = r#"
flow(
    id = "test_rules",
    name = "Rules test",
    start = "report",
    trigger = trigger(when = "the customer reports a problem", examples = ["it failed"]),
)

step(
    id = "report",
    name = "Report",
    fields = [field("summary", "What happened", kind = "text")],
    actions = [action("ok", "Recorded", goes_to = end("completed"))],
)

def serious(data):
    summary = data.get("report", {}).get("summary", "").lower()
    return "stopped" in summary

def saw_attachment(data):
    return data.get("report", {}).get("attachment") != None

def returns_text(data):
    return "yes"

def returns_nothing(data):
    pass

def blows_ticks(data):
    total = 0
    for i in range(200000):
        total = total + i
    return total > 0

def reads_missing(data):
    return data["report"]["does_not_exist"] == 1

def recursive(data):
    return recursive(data)

def allocates_giant(data):
    # The size comes from the data, not from the script: multiplying **constants** is done at load
    # time (and the Starlark deadline only notices it later); with the value coming from the data, the cost falls
    # on the rule evaluation, which is what the 200 ms deadline protects.
    return len("x" * int(data["report"]["n"])) > 0

def echoes(data):
    return data["report"]["summary"] == "__import__('os').system('ls')"
"#;

fn data(json: &str) -> Data {
    snapshot_from_json(json).expect("valid test data")
}

fn evaluator() -> RuleEvaluator {
    let load = Limits {
        load_deadline: Duration::from_secs(60),
        ..Limits::default()
    };
    RuleEvaluator::new_with(SCRIPT, &load, RuleLimits::default()).expect("the support script loads")
}

fn code(error: &RuleError) -> &'static str {
    error.api_code()
}

#[test]
fn equal_compares_text_number_boolean_and_attachment() {
    let base = data(
        r#"{"report": {"name": "  Maria  ", "age": 42, "accepted": true, "other": false,
                        "period": "afternoon", "attachment": {"name": "photo.jpg", "kind": "image/jpeg"}}}"#,
    );
    let cases = [
        (
            Rule::Equal {
                field: "report.name".into(),
                value: "Maria".into(),
            },
            true,
        ),
        (
            Rule::Equal {
                field: "report.name".into(),
                value: " maria ".into(),
            },
            false,
        ),
        (
            Rule::Equal {
                field: "report.age".into(),
                value: "42".into(),
            },
            true,
        ),
        (
            Rule::Equal {
                field: "report.age".into(),
                value: "42.0".into(),
            },
            false,
        ),
        (
            Rule::Equal {
                field: "report.accepted".into(),
                value: "true".into(),
            },
            true,
        ),
        (
            Rule::Equal {
                field: "report.accepted".into(),
                value: "true".into(),
            },
            true,
        ),
        (
            Rule::Equal {
                field: "report.accepted".into(),
                value: "1".into(),
            },
            true,
        ),
        (
            Rule::Equal {
                field: "report.other".into(),
                value: "false".into(),
            },
            true,
        ),
        (
            Rule::Equal {
                field: "report.other".into(),
                value: "0".into(),
            },
            true,
        ),
        (
            Rule::Equal {
                field: "report.accepted".into(),
                value: "false".into(),
            },
            false,
        ),
        (
            Rule::Equal {
                field: "report.accepted".into(),
                value: "maybe".into(),
            },
            false,
        ),
        (
            Rule::Equal {
                field: "report.period".into(),
                value: "afternoon".into(),
            },
            true,
        ),
        (
            Rule::Equal {
                field: "report.period".into(),
                value: "Evening".into(),
            },
            false,
        ),
        (
            Rule::Equal {
                field: "report.attachment".into(),
                value: "photo.jpg".into(),
            },
            true,
        ),
    ];
    for (rule, expected_json) in cases {
        assert_eq!(
            evaluate(&rule, &base).unwrap(),
            expected_json,
            "rule {rule:?}"
        );
    }
}

#[test]
fn different_is_inverse_of_equal() {
    let base = data(r#"{"report": {"period": "morning"}}"#);
    assert!(
        evaluate(
            &Rule::Different {
                field: "report.period".into(),
                value: "afternoon".into()
            },
            &base
        )
        .unwrap()
    );
    assert!(
        !evaluate(
            &Rule::Different {
                field: "report.period".into(),
                value: "morning".into()
            },
            &base
        )
        .unwrap()
    );
}

#[test]
fn greater_and_less_compare_number_and_numeric_text() {
    let base =
        data(r#"{"collect": {"days": 12, "days_text": "12", "name": "twelve", "null": null}}"#);
    assert!(
        evaluate(
            &Rule::Greater {
                field: "collect.days".into(),
                value: "10".into()
            },
            &base
        )
        .unwrap()
    );
    assert!(
        !evaluate(
            &Rule::Less {
                field: "collect.days".into(),
                value: "10".into()
            },
            &base
        )
        .unwrap()
    );
    assert!(
        evaluate(
            &Rule::Greater {
                field: "collect.days_text".into(),
                value: "9".into()
            },
            &base
        )
        .unwrap()
    );
    assert!(
        !evaluate(
            &Rule::Greater {
                field: "collect.name".into(),
                value: "9".into()
            },
            &base
        )
        .unwrap()
    );
    assert!(
        !evaluate(
            &Rule::Greater {
                field: "collect.null".into(),
                value: "9".into()
            },
            &base
        )
        .unwrap()
    );
    let decimal = data(r#"{"collect": {"days": 10.5}}"#);
    assert!(
        evaluate(
            &Rule::Greater {
                field: "collect.days".into(),
                value: "10.25".into()
            },
            &decimal
        )
        .unwrap()
    );
}

#[test]
fn compare_with_non_numeric_literal_is_invalid_rule() {
    let base = data(r#"{"collect": {"days": 12}}"#);
    let error = evaluate(
        &Rule::Greater {
            field: "collect.days".into(),
            value: "ten".into(),
        },
        &base,
    )
    .expect_err("a non-numeric literal has to be rejected");
    assert_eq!(code(&error), "invalid_rule");
    assert!(error.to_string().contains("ten"), "{error}");
}

#[test]
fn contains_ignores_case_and_accent_in_text_and_in_list() {
    let base = data(
        r#"{"report": {"summary": "The r\u00e9sum\u00e9 was not delivered", "tags": ["na\u00efve", "Invoice"]}}"#,
    );
    assert!(
        evaluate(
            &Rule::Contains {
                field: "report.summary".into(),
                value: "resume".into()
            },
            &base
        )
        .unwrap()
    );
    assert!(
        evaluate(
            &Rule::Contains {
                field: "report.summary".into(),
                value: "R\u{c9}SUM\u{c9}".into()
            },
            &base
        )
        .unwrap()
    );
    assert!(
        !evaluate(
            &Rule::Contains {
                field: "report.summary".into(),
                value: "cancelled".into()
            },
            &base
        )
        .unwrap()
    );
    assert!(
        evaluate(
            &Rule::Contains {
                field: "report.tags".into(),
                value: "naiv".into()
            },
            &base
        )
        .unwrap()
    );
    assert!(
        evaluate(
            &Rule::Contains {
                field: "report.tags".into(),
                value: "invoice".into()
            },
            &base
        )
        .unwrap()
    );
    assert!(
        !evaluate(
            &Rule::Contains {
                field: "report.tags".into(),
                value: "refund".into()
            },
            &base
        )
        .unwrap()
    );
}

#[test]
fn empty_covers_missing_null_spaces_and_list() {
    let base = data(
        r#"{"report": {"empty": "", "spaces": "   ", "null": null, "list": [], "number": 0, "text": "x"}}"#,
    );
    let cases = [
        ("report.empty", true),
        ("report.spaces", true),
        ("report.null", true),
        ("report.list", true),
        ("report.number", false),
        ("report.text", false),
        ("report.does_not_exist", true),
    ];
    for (field, expected_json) in cases {
        assert_eq!(
            evaluate(
                &Rule::Empty {
                    field: field.into()
                },
                &base
            )
            .unwrap(),
            expected_json,
            "field {field}"
        );
    }
}

#[test]
fn and_or_not_nested() {
    let base =
        data(r#"{"report": {"affects_now": "yes", "summary": "is stopped", "accepted": true}}"#);
    let afeta = Rule::Equal {
        field: "report.affects_now".into(),
        value: "yes".into(),
    };
    let empty = Rule::Empty {
        field: "report.summary".into(),
    };
    let stopped = Rule::Contains {
        field: "report.summary".into(),
        value: "stopped".into(),
    };
    let aceitou = Rule::Equal {
        field: "report.accepted".into(),
        value: "true".into(),
    };

    let rule = Rule::AllOf {
        args: vec![
            afeta,
            Rule::Not { args: vec![empty] },
            Rule::AnyOf {
                args: vec![stopped, aceitou],
            },
        ],
    };
    assert!(evaluate(&rule, &base).unwrap());

    let r#false = Rule::AllOf {
        args: vec![
            Rule::Equal {
                field: "report.summary".into(),
                value: "other".into(),
            },
            Rule::Empty {
                field: "report.summary".into(),
            },
        ],
    };
    assert!(!evaluate(&r#false, &base).unwrap());

    let none = Rule::AnyOf {
        args: vec![
            Rule::Empty {
                field: "report.summary".into(),
            },
            Rule::Equal {
                field: "report.accepted".into(),
                value: "false".into(),
            },
        ],
    };
    assert!(!evaluate(&none, &base).unwrap());

    let malformed = Rule::Not {
        args: vec![
            Rule::Empty {
                field: "report.summary".into(),
            },
            Rule::Empty {
                field: "report.accepted".into(),
            },
        ],
    };
    assert_eq!(
        code(&evaluate(&malformed, &base).unwrap_err()),
        "invalid_rule"
    );
}

#[test]
fn field_missing_follows_table_document() {
    let base = data(r#"{"report": {}}"#);
    let cases = [
        (
            Rule::Equal {
                field: "report.x".into(),
                value: "y".into(),
            },
            false,
        ),
        (
            Rule::Equal {
                field: "report.x".into(),
                value: "".into(),
            },
            false,
        ),
        (
            Rule::Different {
                field: "report.x".into(),
                value: "y".into(),
            },
            true,
        ),
        (
            Rule::Different {
                field: "report.x".into(),
                value: "".into(),
            },
            true,
        ),
        (
            Rule::Greater {
                field: "report.x".into(),
                value: "1".into(),
            },
            false,
        ),
        (
            Rule::Less {
                field: "report.x".into(),
                value: "1".into(),
            },
            false,
        ),
        (
            Rule::Contains {
                field: "report.x".into(),
                value: "".into(),
            },
            false,
        ),
        (
            Rule::Empty {
                field: "report.x".into(),
            },
            true,
        ),
    ];
    for (rule, expected_json) in cases {
        assert_eq!(
            evaluate(&rule, &base).unwrap(),
            expected_json,
            "rule {rule:?}"
        );
    }
}

#[test]
fn nested_rule_beyond_cap_refused_without_crashing_stack() {
    let mut rule = Rule::Empty {
        field: "report.x".into(),
    };
    for _ in 0..(MAX_NESTING + 5) {
        rule = Rule::Not { args: vec![rule] };
    }
    let error = evaluate(&rule, &data(r#"{"report": {"x": "1"}}"#))
        .expect_err("nesting above the ceiling has to be rejected");
    assert_eq!(code(&error), "invalid_rule");
    assert!(error.to_string().contains("nesting"), "{error}");
}

#[test]
fn function_reads_data_and_decides() {
    let evaluator = evaluator();
    let urgent = data(r#"{"report": {"summary": "the system is STOPPED"}}"#);
    let normal = data(r#"{"report": {"summary": "I would like a quote"}}"#);
    let rule = Rule::Function {
        name: "serious".into(),
    };
    assert!(evaluator.evaluate(&rule, &urgent).unwrap());
    assert!(!evaluator.evaluate(&rule, &normal).unwrap());
}

#[test]
fn function_receives_whole_dictionary_including_null_attachment() {
    let evaluator = evaluator();
    let rule = Rule::Function {
        name: "saw_attachment".into(),
    };
    assert!(
        evaluator
            .evaluate(
                &rule,
                &data(r#"{"report": {"attachment": {"name": "note.pdf"}}}"#)
            )
            .unwrap()
    );
    assert!(
        !evaluator
            .evaluate(&rule, &data(r#"{"report": {"attachment": null}}"#))
            .unwrap()
    );
    assert!(!evaluator.evaluate(&rule, &data("{}")).unwrap());
}

#[test]
fn function_that_returns_text_and_rule_invalid() {
    let evaluator = evaluator();
    let error = evaluator
        .evaluate(
            &Rule::Function {
                name: "returns_text".into(),
            },
            &data("{}"),
        )
        .expect_err("returning text has to be an error");
    assert_eq!(code(&error), "invalid_rule");
    assert!(error.to_string().contains("True"), "{error}");
}

#[test]
fn function_returning_none_is_invalid_rule() {
    let evaluator = evaluator();
    let error = evaluator
        .evaluate(
            &Rule::Function {
                name: "returns_nothing".into(),
            },
            &data("{}"),
        )
        .expect_err("returning None has to be an error");
    assert_eq!(code(&error), "invalid_rule");
}

#[test]
fn function_reading_missing_value_fails_without_panic() {
    let evaluator = evaluator();
    let error = evaluator
        .evaluate(
            &Rule::Function {
                name: "reads_missing".into(),
            },
            &data(r#"{"report": {}}"#),
        )
        .expect_err("a missing key has to become a typed error");
    assert_eq!(code(&error), "invalid_rule");
}

#[test]
fn function_exceeding_ticks_is_rule_limit() {
    let evaluator = evaluator();
    let beginning = Instant::now();
    let error = evaluator
        .evaluate(
            &Rule::Function {
                name: "blows_ticks".into(),
            },
            &data("{}"),
        )
        .expect_err("a long loop has to be cut");
    let elapsed = beginning.elapsed();
    assert_eq!(code(&error), "rule_limit", "{error}");
    assert!(elapsed < RULE_DEADLINE, "levou {elapsed:?}");
}

#[test]
fn function_recursive_and_rule_limit() {
    let evaluator = evaluator();
    let beginning = Instant::now();
    let error = evaluator
        .evaluate(
            &Rule::Function {
                name: "recursive".into(),
            },
            &data("{}"),
        )
        .expect_err("recursion has to be cut");
    let elapsed = beginning.elapsed();
    assert_eq!(code(&error), "rule_limit", "{error}");
    assert!(elapsed < RULE_DEADLINE, "levou {elapsed:?}");
}

#[test]
fn function_allocating_huge_answers_within_deadline() {
    let evaluator = evaluator();
    for n in [100_000_000_u64, 1_000_000_000_u64] {
        let base = data(&format!(r#"{{"report": {{"n": {n}}}}}"#));
        let beginning = Instant::now();
        let error = evaluator
            .evaluate(
                &Rule::Function {
                    name: "allocates_giant".into(),
                },
                &base,
            )
            .expect_err("a giant allocation has to be cut");
        let elapsed = beginning.elapsed();
        assert_eq!(code(&error), "rule_limit", "n={n}: {error}");
        assert!(
            elapsed <= RULE_DEADLINE + DEADLINE_TOLERANCE + Duration::from_millis(250),
            "n={n}: the rule answered in {elapsed:?}, above the deadline"
        );
    }
}

#[test]
fn script_load_with_huge_constant_answers_within_deadline() {
    let source = r#"
flow(
    id = "giant_constant",
    name = "Giant constant",
    start = "report",
    trigger = trigger(when = "the customer reports", not_when = "the customer thanks", examples = ["it failed"]),
)

step(
    id = "report",
    name = "Report",
    fields = [field("summary", "What happened", kind = "text")],
    actions = [action("ok", "Recorded", goes_to = end("completed"))],
)

def allocates_giant(data):
    return len("x" * 100000000) > 0
"#;
    let beginning = Instant::now();
    let error = RuleEvaluator::new(source).expect_err("a load with a giant constant has to be cut");
    let elapsed = beginning.elapsed();
    assert_eq!(code(&error), "rule_limit", "{error}");
    assert!(
        elapsed <= Duration::from_secs(2),
        "the load answered in {elapsed:?}, above the load deadline plus the margin"
    );
}

#[test]
fn limits_load_become_rule_limit() {
    let tight = Limits {
        max_heap_bytes: 1,
        ..Limits::default()
    };
    let error = RuleEvaluator::new_with(SCRIPT, &tight, RuleLimits::default())
        .expect_err("a 1-byte heap does not load the script");
    assert_eq!(code(&error), "rule_limit", "{error}");
}

#[test]
fn function_without_def_and_rule_invalid() {
    let evaluator = evaluator();
    let error = evaluator
        .evaluate(
            &Rule::Function {
                name: "does_not_exist".into(),
            },
            &data("{}"),
        )
        .expect_err("a missing def has to be an error");
    assert_eq!(code(&error), "invalid_rule");
    assert!(error.to_string().contains("does_not_exist"), "{error}");
}

#[test]
fn function_without_loaded_module_is_invalid_rule() {
    let error = evaluate(
        &Rule::Function {
            name: "serious".into(),
        },
        &data("{}"),
    )
    .expect_err("without a module there is no way to run a def");
    assert_eq!(code(&error), "invalid_rule");
    assert!(error.to_string().contains("RuleEvaluator::new"), "{error}");
}

#[test]
fn rule_limits_are_really_enabled() {
    let tight = RuleLimits {
        max_ticks: 100,
        ..RuleLimits::default()
    };
    let evaluator = RuleEvaluator::new_with(SCRIPT, &Limits::default(), tight)
        .expect("the script loads within the load limits");
    let error = evaluator
        .evaluate(
            &Rule::Function {
                name: "blows_ticks".into(),
            },
            &data("{}"),
        )
        .expect_err("the loop does not fit in 100 ticks");
    assert_eq!(code(&error), "rule_limit", "{error}");

    let without_heap = RuleLimits {
        max_heap_bytes: 1,
        ..RuleLimits::default()
    };
    let evaluator =
        RuleEvaluator::new_with(SCRIPT, &Limits::default(), without_heap).expect("loads");
    let error = evaluator
        .evaluate(
            &Rule::Function {
                name: "serious".into(),
            },
            &data("{}"),
        )
        .expect_err("a 1-byte heap is not enough for anything");
    assert_eq!(code(&error), "rule_limit", "{error}");

    let without_stack = RuleLimits {
        max_callstack: 2,
        ..RuleLimits::default()
    };
    let evaluator =
        RuleEvaluator::new_with(SCRIPT, &Limits::default(), without_stack).expect("loads");
    let error = evaluator
        .evaluate(
            &Rule::Function {
                name: "recursive".into(),
            },
            &data("{}"),
        )
        .expect_err("recursion with a stack of 2 has to be cut");
    assert_eq!(code(&error), "rule_limit", "{error}");
}

#[test]
fn script_that_does_not_load_is_invalid_rule() {
    let error = RuleEvaluator::new("flow(\n  id = \n").expect_err("broken syntax does not load");
    assert_eq!(code(&error), "invalid_rule");
}

#[test]
fn customer_data_enters_as_value_never_as_code() {
    let evaluator = evaluator();
    let base = data(r#"{"report": {"summary": "__import__('os').system('ls')"}}"#);
    assert!(
        evaluator
            .evaluate(
                &Rule::Function {
                    name: "echoes".into()
                },
                &base
            )
            .unwrap()
    );
    assert!(
        evaluate(
            &Rule::Contains {
                field: "report.summary".into(),
                value: "system('ls')".into()
            },
            &base
        )
        .unwrap()
    );
    let dangerous = data(r#"{"report": {"summary": "load(\"x.star\", \"y\")"}}"#);
    assert!(
        evaluator
            .evaluate(
                &Rule::Function {
                    name: "echoes".into()
                },
                &dangerous
            )
            .is_ok()
    );
}

#[test]
fn same_rule_with_same_data_same_result() {
    let evaluator = evaluator();
    let base = data(r#"{"report": {"summary": "is stopped", "accepted": true}}"#);
    let rule = Rule::AllOf {
        args: vec![
            Rule::Function {
                name: "serious".into(),
            },
            Rule::Equal {
                field: "report.accepted".into(),
                value: "true".into(),
            },
        ],
    };
    let first_result = evaluator.evaluate(&rule, &base).unwrap();
    for _ in 0..5 {
        assert_eq!(evaluator.evaluate(&rule, &base).unwrap(), first_result);
    }
}

#[test]
fn p95_of_combinators_within_target() {
    let base = data(r#"{"report": {"summary": "is stopped", "accepted": true, "days": 12}}"#);
    let rule = Rule::AllOf {
        args: vec![
            Rule::Equal {
                field: "report.accepted".into(),
                value: "true".into(),
            },
            Rule::Contains {
                field: "report.summary".into(),
                value: "stopped".into(),
            },
            Rule::AnyOf {
                args: vec![
                    Rule::Greater {
                        field: "report.days".into(),
                        value: "10".into(),
                    },
                    Rule::Empty {
                        field: "report.summary".into(),
                    },
                ],
            },
        ],
    };
    for _ in 0..1000 {
        assert!(evaluate(&rule, &base).unwrap());
    }
    let mut times = Vec::with_capacity(20_000);
    for _ in 0..20_000 {
        let beginning = Instant::now();
        let _ = evaluate(&rule, &base).unwrap();
        times.push(beginning.elapsed());
    }
    times.sort_unstable();
    let p50 = times[times.len() / 2];
    let p95 = times[times.len() * 95 / 100];
    println!("combinators: p50 {p50:?}, p95 {p95:?} (test build)");
    assert!(p95 < Duration::from_micros(200), "p95 {p95:?}");
}

#[test]
fn p95_of_function_within_deadline() {
    let evaluator = evaluator();
    let base = data(r#"{"report": {"summary": "is stopped"}}"#);
    let rule = Rule::Function {
        name: "serious".into(),
    };
    for _ in 0..50 {
        assert!(evaluator.evaluate(&rule, &base).unwrap());
    }
    let mut times = Vec::with_capacity(300);
    for _ in 0..300 {
        let beginning = Instant::now();
        let _ = evaluator.evaluate(&rule, &base).unwrap();
        times.push(beginning.elapsed());
    }
    times.sort_unstable();
    let p50 = times[times.len() / 2];
    let p95 = times[times.len() * 95 / 100];
    println!("function (with thread and deadline): p50 {p50:?}, p95 {p95:?} (test build)");
    assert!(p95 < RULE_DEADLINE, "p95 {p95:?}");
}

#[test]
fn each_error_rule_has_code_api() {
    let base = data(r#"{"report": {}}"#);
    let invalid = evaluate(
        &Rule::Greater {
            field: "report.x".into(),
            value: "abc".into(),
        },
        &base,
    )
    .unwrap_err();
    assert_eq!(invalid.api_code(), "invalid_rule");
    assert_eq!(invalid.http_status(), 400);

    let limit_error = DomainError::RuleLimit {
        reason: "the function went over the deadline".to_owned(),
    };
    assert_eq!(limit_error.api_code(), "rule_limit");
    assert_eq!(limit_error.http_status(), 400);
}
