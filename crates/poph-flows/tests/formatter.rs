use poph_flows::formatter::{WIDTH, format, print};
use poph_flows::ir::{
    Action, Decision, Def, Destination, Effect, End, Field, Flow, Rule, SCHEMA_VERSION, Step,
    Trigger,
};
use poph_flows::{Code, Ir, Limits, Severity, compile};
use poph_types::ActionActor;

const EXAMPLES: [&str; 3] = [
    "schedule_visit.star",
    "triage_support.star",
    "confirm_delivery.star",
];

fn example(name: &str) -> String {
    let path = format!(
        "{}/../../tests/flows/examples/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn compiles(source: &str) -> Ir {
    let compiled = compile(source, &Limits::default());
    let errors: Vec<String> = compiled
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| {
            format!(
                "{:?} {}:{} {}",
                d.code,
                d.line.unwrap_or(0),
                d.column.unwrap_or(0),
                d.message
            )
        })
        .collect();
    assert!(
        errors.is_empty(),
        "the script has an error:\n{}",
        errors.join("\n")
    );
    compiled.ir.expect("with no error, the IR exists")
}

#[test]
fn the_three_examples_come_back_to_the_same_ir() {
    for name in EXAMPLES {
        let source = example(name);
        let first = compiles(&source);
        let printed = print(&first);
        let second = compiles(&printed);
        assert_eq!(
            first, second,
            "the round trip of {name} changed the IR:\n--- printed ---\n{printed}"
        );
        let formatted = format(&printed).expect("the canonical text compiles");
        assert_eq!(
            formatted, printed,
            "the printed text of {name} is not a fixed point of the formatter"
        );
    }
}

#[test]
fn format_is_idempotent_on_the_three_examples() {
    for name in EXAMPLES {
        let source = example(name);
        let once = format(&source).expect("the example compiles");
        let twice = format(&once).expect("the canonical form compiles");
        assert_eq!(once, twice, "formatting twice changed {name}");
    }
}

#[test]
fn format_preserves_the_ir_of_the_three_examples() {
    for name in EXAMPLES {
        let source = example(name);
        let before = compiles(&source);
        let after = compiles(&format(&source).expect("the example compiles"));
        assert_eq!(before, after, "formatting {name} changed the structure");
    }
}

#[test]
fn examples_without_misplaced_def_are_already_canonical() {
    for name in ["schedule_visit.star", "confirm_delivery.star"] {
        let source = example(name);
        assert_eq!(
            format(&source).expect("the example compiles"),
            source,
            "{name} is not in the canonical form"
        );
    }
}

#[test]
fn def_goes_before_its_users() {
    let source = example("triage_support.star");
    let canonical = format(&source).expect("the example compiles");
    let def_position = canonical
        .find("def serious_problem")
        .expect("the def is in the text");
    let flow_position = canonical.find("flow(").expect("the flow is in the text");
    let decision_position = canonical
        .find("decision(")
        .expect("the decision is in the text");
    assert!(flow_position < def_position, "the def came before the flow");
    assert!(
        def_position < decision_position,
        "the def did not come before the decision"
    );
    assert!(
        canonical
            .contains("    # Advanced rule: receives the flow data and returns True or False."),
        "the comment inside the def was lost"
    );
    assert_eq!(compiles(&canonical), compiles(&source));
}

#[test]
fn composed_rule_stays_open_even_when_it_fits() {
    let mut ir = minimal_ir_with_instruction("do it");
    ir.decisions.push(Decision {
        id: "choice".to_owned(),
        condition: Rule::AllOf {
            args: vec![
                Rule::Empty {
                    field: "aa".to_owned(),
                },
                Rule::Empty {
                    field: "aa".to_owned(),
                },
            ],
        },
        then: Destination::Step {
            id: "only".to_owned(),
        },
        otherwise: Destination::Step {
            id: "only".to_owned(),
        },
    });
    let printed = print(&ir);
    assert!(
        printed.contains("    condition = all_of(\n        empty(\"aa\"),\n"),
        "the composed rule came out on a single line:\n{printed}"
    );
}

#[test]
fn defs_keep_the_ir_order() {
    let mut ir = minimal_ir_with_instruction("do it");
    ir.defs = vec![
        Def {
            name: "zeta".to_owned(),
            source: "def zeta(data):\n    return True".to_owned(),
        },
        Def {
            name: "alpha".to_owned(),
            source: "def alpha(data):\n    return False".to_owned(),
        },
    ];
    let printed = print(&ir);
    let zeta = printed.find("def zeta").expect("the def zeta came out");
    let alpha = printed.find("def alpha").expect("the def alpha came out");
    assert!(zeta < alpha, "the order of the defs changed:\n{printed}");
    assert_eq!(compiles(&printed), ir);
}

#[test]
fn comment_attached_to_declaration_is_preserved() {
    let source = "# Flow header\nflow(\n    id = \"ff\",\n    name = \"Flow\",\n    start = \"aa\",\n)\n\n# This step collects\nstep(\n    id = \"aa\",\n    name = \"Step\",\n    actions = [action(\"next\", \"Next\", goes_to = end(\"end\"))],\n)\n";
    let canonical = format(source).expect("it compiles");
    assert!(
        canonical.starts_with("# Flow header\nflow("),
        "the flow comment was lost:\n{canonical}"
    );
    assert!(
        canonical.contains("\n\n# This step collects\nstep("),
        "the step comment was lost:\n{canonical}"
    );
    assert_eq!(format(&canonical).expect("it compiles"), canonical);
}

#[test]
fn loose_comment_is_discarded() {
    let source = "# alone, separated by a blank line\n\nflow(\n    # inside the declaration\n    id = \"ff\", # at the end of the line\n    name = \"Flow\",\n    start = \"aa\",\n)\n\nstep(\n    id = \"aa\",\n    name = \"Step\",\n    actions = [action(\"next\", \"Next\", goes_to = end(\"end\"))],\n)\n\n# no end do arquivo\n";
    let canonical = format(source).expect("it compiles");
    assert!(
        !canonical.contains('#'),
        "a loose comment was left:\n{canonical}"
    );
    assert_eq!(format(&canonical).expect("it compiles"), canonical);
}

#[test]
fn same_input_gives_same_text() {
    for name in EXAMPLES {
        let source = example(name);
        let first = format(&source).expect("it compiles");
        let second = format(&source).expect("it compiles");
        assert_eq!(
            first, second,
            "{name} formatted differently on the second call"
        );
        let ir = compiles(&source);
        assert_eq!(print(&ir), print(&ir), "{name} printed differently");
    }
}

#[test]
fn no_canonical_line_exceeds_the_width() {
    for name in EXAMPLES {
        let canonical = format(&example(name)).expect("it compiles");
        for line in canonical.lines() {
            assert!(
                line.chars().count() <= WIDTH,
                "{name} has a line with {} columns: {line}",
                line.chars().count()
            );
        }
    }
}

#[test]
fn text_with_quotes_backslash_and_newline_round_trips() {
    let complicated = "He said: \"no\" \\ and broke\nthe line\twith tabulation — action";
    let ir = with_complicated_texts(complicated);
    let printed = print(&ir);
    let plain = print(&with_complicated_texts(&complicated.replace('\n', " ")));
    assert_eq!(
        printed.lines().count(),
        plain.lines().count(),
        "the data newline became a file newline:\n{printed}"
    );
    assert!(
        printed.contains("\\n") && printed.contains("\\t"),
        "the data did not come out escaped:\n{printed}"
    );
    assert_eq!(
        compiles(&printed),
        ir,
        "o text complicado mudou a IR:\n{printed}"
    );
}

#[test]
fn canonical_form_has_no_trailing_space_nor_double_blank_line() {
    for name in EXAMPLES {
        let canonical = format(&example(name)).expect("it compiles");
        for line in canonical.lines() {
            assert_eq!(line, line.trim_end(), "{name} has trailing space: {line:?}");
        }
        assert!(
            !canonical.contains("\n\n\n"),
            "{name} has a double blank line"
        );
        assert!(!canonical.contains("\n\n\n"));
        assert!(
            canonical.ends_with('\n'),
            "{name} does not end with a newline"
        );
        assert!(
            !canonical.ends_with("\n\n"),
            "{name} ends with an extra blank line"
        );
        assert!(
            !canonical.starts_with('\n'),
            "{name} starts with a blank line"
        );
    }
}

#[test]
fn long_text_stays_on_one_line() {
    let text = "word ".repeat(40);
    let ir = minimal_ir_with_instruction(&text);
    let printed = print(&ir);
    assert!(printed.contains(&text), "o text foi partido:\n{printed}");
    assert_eq!(compiles(&printed), ir);
}

#[test]
fn script_with_error_returns_error_and_no_text() {
    let cases: Vec<(&str, Code)> = vec![
        ("flow(\n    id = \"f\",\n", Code::Syntax),
        (
            "flow(\n    id = \"ff\",\n    name = \"Flow\",\n    start = \"aa\",\n    cor = \"blue\",\n)\n",
            Code::UnknownArgument,
        ),
        (
            "flow(\n    id = \"FF\",\n    name = \"Flow\",\n    start = \"aa\",\n)\n",
            Code::InvalidId,
        ),
    ];
    for (source, expected) in cases {
        let failure = format(source).expect_err("the script has an error");
        assert_eq!(failure.code(), "invalid_flow");
        let errors: Vec<Code> = failure.errors().map(|d| d.code).collect();
        assert!(
            errors.contains(&expected),
            "expected {expected:?} at {source:?}, got {errors:?}"
        );
        assert!(
            failure
                .diagnostics
                .iter()
                .filter(|d| d.is_error())
                .all(|d| d.severity == Severity::Error),
            "error diagnostic with the wrong severity"
        );
        let display = format!("{failure}");
        assert!(
            !display.contains('\n'),
            "the message should be one line: {display}"
        );
    }
}

#[test]
fn source_above_the_limit_is_also_an_error() {
    let huge_text = "x".repeat(40 * 1024);
    let source = format!(
        "flow(\n    id = \"ff\",\n    name = \"Flow\",\n    start = \"aa\",\n    description = \"{huge_text}\",\n)\n"
    );
    let failure = format(&source).expect_err("the source exceeds the ceiling");
    assert_eq!(failure.diagnostics[0].code, Code::SourceTooLarge);
}

#[test]
fn random_sampling_comes_back_to_the_same_ir() {
    let mut generator = Generator::new(0x5157_1A16);
    for case_index in 0..60 {
        let ir = generator.ir();
        let printed = print(&ir);
        let compiled = compile(&printed, &Limits::default());
        let errors: Vec<String> = compiled
            .diagnostics
            .iter()
            .filter(|d| d.is_error())
            .map(|d| format!("{:?} {}", d.code, d.message))
            .collect();
        assert!(
            errors.is_empty(),
            "case {case_index} generated a script with an error: {errors:?}\n{printed}"
        );
        assert_eq!(
            compiled.ir.expect("with no error, the IR exists"),
            ir,
            "case {case_index} did not come back equal:\n{printed}"
        );
        assert_eq!(format(&printed).expect("it compiles"), printed);
    }
}

struct Generator {
    state: u64,
    counter: usize,
}

impl Generator {
    fn new(seed: u64) -> Self {
        Self {
            state: seed | 1,
            counter: 0,
        }
    }

    fn draw(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    fn between(&mut self, min: usize, max: usize) -> usize {
        min + (self.draw() as usize) % (max - min + 1)
    }

    fn yes(&mut self) -> bool {
        self.draw().is_multiple_of(2)
    }

    fn choose<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        let index = (self.draw() as usize) % items.len();
        &items[index]
    }

    fn ir(&mut self) -> Ir {
        self.counter += 1;
        let marker = self.counter;
        let stage_count = self.between(1, 4);
        let names: Vec<String> = (0..stage_count).map(|i| format!("e{i}")).collect();

        let mut steps = Vec::new();
        let mut ends: Vec<End> = Vec::new();
        for (index, id) in names.iter().enumerate() {
            let field_count = self.between(0, 3);
            let mut fields = Vec::new();
            for c in 0..field_count {
                let drawn_kind = self.draw() % 5;
                let (kind, options) = match drawn_kind {
                    0 => (poph_types::FieldKind::Text, Vec::new()),
                    1 => (poph_types::FieldKind::Number, Vec::new()),
                    2 => (poph_types::FieldKind::Data, Vec::new()),
                    3 => (poph_types::FieldKind::Boolean, Vec::new()),
                    _ => (
                        poph_types::FieldKind::Option,
                        vec!["yes".to_owned(), "no".to_owned()],
                    ),
                };
                fields.push(Field {
                    id: format!("c{c}"),
                    label: format!("Field {c} of step {index}"),
                    kind,
                    required: self.yes(),
                    options,
                    help: if self.yes() {
                        Some(format!("hint {marker}-{index}-{c}"))
                    } else {
                        None
                    },
                });
            }
            let action_actors = if self.yes() {
                vec![ActionActor::Agent]
            } else {
                vec![ActionActor::Agent, ActionActor::Attendant]
            };

            let mut actions = Vec::new();
            let action_count = self.between(1, 2);
            for a in 0..action_count {
                let destination = if index + 1 < stage_count && a == 0 {
                    Destination::Step {
                        id: names[index + 1].clone(),
                    }
                } else {
                    let end_id = format!("end{index}{a}");
                    let end = End {
                        id: end_id.clone(),
                        result: if self.yes() {
                            Some(format!("result {marker}-{index}-{a}"))
                        } else {
                            None
                        },
                        ends_service: self.yes(),
                    };
                    ends.push(end.clone());
                    Destination::End {
                        id: end.id,
                        result: end.result,
                        ends_service: end.ends_service,
                    }
                };
                let mut requires: Vec<String> = fields
                    .iter()
                    .filter(|_| self.yes())
                    .map(|field| field.id.clone())
                    .collect();
                if requires.is_empty() && self.yes() && !fields.is_empty() {
                    requires.push(fields[0].id.clone());
                }
                let actor = if action_actors.len() > 1 && self.yes() {
                    Some(*self.choose(&action_actors))
                } else {
                    None
                };
                let mut effects = Vec::new();
                if self.yes() {
                    effects.push(Effect::MessageToCustomer {
                        text: format!("message {marker}-{index}-{a}"),
                    });
                }
                if self.yes() {
                    effects.push(Effect::Forward {
                        department: format!("department {a}"),
                    });
                }
                actions.push(Action {
                    id: format!("a{a}"),
                    label: format!("Action {a} of step {index}"),
                    requires,
                    actor,
                    goes_to: destination,
                    effects,
                });
            }
            let mut on_enter = Vec::new();
            if self.yes() {
                on_enter.push(Effect::NotifyWhatsApp {
                    to: "5521999990000".to_owned(),
                    message: format!("aviso {marker}-{index}"),
                });
            }
            steps.push(Step {
                id: id.clone(),
                name: format!("Step {index}"),
                instruction: if self.yes() {
                    Some(format!("do {index}"))
                } else {
                    None
                },
                action_actors,
                fields,
                actions,
                on_enter,
            });
        }

        let mut decisions = Vec::new();
        let mut defs = Vec::new();
        if self.yes() && stage_count > 1 {
            let step = &steps[0];
            if let Some(field) = step.fields.first() {
                let rule = match self.draw() % 4 {
                    0 => Rule::Equal {
                        field: format!("{}.{}", step.id, field.id),
                        value: "yes".to_owned(),
                    },
                    1 => Rule::Empty {
                        field: format!("{}.{}", step.id, field.id),
                    },
                    2 => Rule::Not {
                        args: vec![Rule::Equal {
                            field: format!("{}.{}", step.id, field.id),
                            value: "no".to_owned(),
                        }],
                    },
                    _ => Rule::AllOf {
                        args: vec![
                            Rule::Empty {
                                field: format!("{}.{}", step.id, field.id),
                            },
                            Rule::Equal {
                                field: format!("{}.{}", step.id, field.id),
                                value: "yes".to_owned(),
                            },
                        ],
                    },
                };
                let def_name = format!("rule{marker}");
                let with_def = self.yes();
                let rule = if with_def {
                    defs.push(Def {
                        name: def_name.clone(),
                        source: format!(
                            "def {def_name}(data):\n    # rule generated in case {marker}\n    return True"
                        ),
                    });
                    Rule::Function { name: def_name }
                } else {
                    rule
                };
                let id = format!("d{marker}");
                decisions.push(Decision {
                    id: id.clone(),
                    condition: rule,
                    then: Destination::Step {
                        id: names[stage_count - 1].clone(),
                    },
                    otherwise: Destination::End {
                        id: format!("end_decision{marker}"),
                        result: Some("decided".to_owned()),
                        ends_service: false,
                    },
                });
                ends.push(End {
                    id: format!("end_decision{marker}"),
                    result: Some("decided".to_owned()),
                    ends_service: false,
                });
            }
        }

        Ir {
            schema_version: SCHEMA_VERSION,
            flow: Flow {
                id: format!("flow{marker}"),
                name: format!("Flow {marker}"),
                description: if self.yes() {
                    Some(format!("flow description {marker}"))
                } else {
                    None
                },
            },
            trigger: Trigger {
                when: format!("when {marker}"),
                not_when: if self.yes() {
                    Some(format!("not when {marker}"))
                } else {
                    None
                },
                examples: if self.yes() {
                    vec![
                        format!("example one {marker}"),
                        format!("example two {marker}"),
                    ]
                } else {
                    Vec::new()
                },
            },
            start: names[0].clone(),
            steps,
            decisions,
            components: Vec::new(),
            ends,
            defs,
        }
    }
}

fn with_complicated_texts(text: &str) -> Ir {
    Ir {
        schema_version: SCHEMA_VERSION,
        flow: Flow {
            id: "with_quotes".to_owned(),
            name: text.to_owned(),
            description: Some(text.to_owned()),
        },
        trigger: Trigger {
            when: text.to_owned(),
            not_when: Some(text.to_owned()),
            examples: vec![text.to_owned()],
        },
        start: "only".to_owned(),
        steps: vec![Step {
            id: "only".to_owned(),
            name: text.to_owned(),
            instruction: Some(text.to_owned()),
            action_actors: vec![ActionActor::Agent],
            fields: vec![Field {
                id: "data".to_owned(),
                label: text.to_owned(),
                kind: poph_types::FieldKind::Text,
                required: true,
                options: Vec::new(),
                help: Some(text.to_owned()),
            }],
            actions: vec![Action {
                id: "next".to_owned(),
                label: text.to_owned(),
                requires: vec!["data".to_owned()],
                actor: None,
                goes_to: Destination::End {
                    id: "end".to_owned(),
                    result: Some(text.to_owned()),
                    ends_service: false,
                },
                effects: vec![Effect::MessageToCustomer {
                    text: format!("{text} {{case.id}}"),
                }],
            }],
            on_enter: Vec::new(),
        }],
        decisions: Vec::new(),
        components: Vec::new(),
        ends: vec![End {
            id: "end".to_owned(),
            result: Some(text.to_owned()),
            ends_service: false,
        }],
        defs: Vec::new(),
    }
}

fn minimal_ir_with_instruction(instruction: &str) -> Ir {
    Ir {
        schema_version: SCHEMA_VERSION,
        flow: Flow {
            id: "long".to_owned(),
            name: "Flow with long text".to_owned(),
            description: None,
        },
        trigger: Trigger {
            when: "when".to_owned(),
            not_when: None,
            examples: Vec::new(),
        },
        start: "only".to_owned(),
        steps: vec![Step {
            id: "only".to_owned(),
            name: "Only".to_owned(),
            instruction: Some(instruction.to_owned()),
            action_actors: vec![ActionActor::Agent],
            fields: Vec::new(),
            actions: vec![Action {
                id: "next".to_owned(),
                label: "Next".to_owned(),
                requires: Vec::new(),
                actor: None,
                goes_to: Destination::End {
                    id: "end".to_owned(),
                    result: None,
                    ends_service: false,
                },
                effects: Vec::new(),
            }],
            on_enter: Vec::new(),
        }],
        decisions: Vec::new(),
        components: Vec::new(),
        ends: vec![End {
            id: "end".to_owned(),
            result: None,
            ends_service: false,
        }],
        defs: Vec::new(),
    }
}

const SCHEDULE: &str = r#"flow(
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
    on_enter = [sync_calendar("update", start = "{entry.data}")],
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
        goes_to = end("ready"),
    )],
)

step(
    id = "visit_end",
    name = "End of the visit",
    actions = [action("close", "Close", effects = [sync_calendar("remove")], goes_to = end("ready"))],
)
"#;

#[test]
fn calendar_effect_round_trips_through_the_canonical_form() {
    let first = compiles(SCHEDULE);
    let printed = print(&first);
    let second = compiles(&printed);
    assert_eq!(first, second, "the round trip changed the IR:\n{printed}");
    assert_eq!(
        format(&printed).expect("the canonical text compiles"),
        printed,
        "the printed text is not a fixed point"
    );
    assert!(
        printed.contains("sync_calendar(\"remove\")"),
        "the removal has to come out in the short form:\n{printed}"
    );
    assert!(
        !printed.contains("operation ="),
        "the operation comes out positional, without the argument name:\n{printed}"
    );
}

#[test]
fn send_document_component_formats_idempotently_and_round_trips() {
    let path = format!(
        "{}/../../tests/contracts/base/flows/send_document.star",
        env!("CARGO_MANIFEST_DIR")
    );
    let source = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    let before = compiles(&source);
    let printed = print(&before);
    assert!(printed.contains("send_document("), "{printed}");
    assert!(
        printed
            .contains("document_value(\"plan\", source = \"collect.plan\", equals = \"annual\")"),
        "{printed}"
    );
    let reparsed = compiles(&printed);
    assert_eq!(before, reparsed, "the component round trip changed the IR");
    let once = format(&source).expect("the fixture compiles");
    let twice = format(&once).expect("the formatted fixture compiles");
    assert_eq!(
        once, twice,
        "formatting the component twice changed the text"
    );
    assert_eq!(compiles(&once), before, "formatting changed the structure");
    assert_eq!(once, source, "the send_document fixture is canonical");
}

#[test]
fn component_formatting_keeps_comments_above_the_declaration() {
    let source = format!(
        "# Component comment\n{}",
        std::fs::read_to_string(format!(
            "{}/../../tests/contracts/base/flows/send_document.star",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("fixture")
    );
    let canonical = format(&source).expect("the flow with a comment compiles");
    assert!(
        canonical.starts_with("# Component comment\nflow("),
        "{canonical}"
    );
    assert_eq!(format(&canonical).expect("idempotent"), canonical);
}
