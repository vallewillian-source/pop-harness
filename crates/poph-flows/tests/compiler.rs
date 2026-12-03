use std::time::{Duration, Instant};

use poph_flows::compiler::MAX_SOURCE_BYTES;
use poph_flows::{Code, Compiled, Limites, LoadFailure, compile, load};

const BASE: &str = r#"flow(
    id = "teste",
    name = "Teste",
    start = "entrada",
    trigger = trigger(
        when = "O client quer testar.",
        not_when = "O client nao quer testar.",
        examples = ["quero testar"],
    ),
)

step(
    id = "entrada",
    name = "Entrada",
    fields = [field("name", "Nome", required = True)],
    actions = [action("seguir", "Seguir", requires = ["name"], goes_to = end("pronto", result = "Feito"))],
)
"#;

fn limites() -> Limites {
    Limites::default()
}

fn compiles(source: &str) -> Compiled {
    compile(source, &limites())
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
        "{BASE}\ndecision(\n    id = \"escolha\",\n    condition = {rule},\n    then = \"entrada\",\n    otherwise = \"entrada\",\n)\n"
    )
}

struct Case {
    code: Code,
    source: String,
    limites: Limites,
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
        (Code::UnknownDestination, 16, 74),
        (Code::DivergentEnd, 22, 49),
        (Code::UnknownRequirement, 16, 54),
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
        (Code::InvalidNumber, 16, 96),
        (Code::StageWithoutAction, 12, 1),
        (Code::Unreachable, 19, 1),
        (Code::UnusedField, 15, 21),
        (Code::OutsideOptions, 21, 23),
        (Code::ContradictoryCondition, 21, 17),
        (Code::TriggerWithoutExamples, 5, 15),
        (Code::TriggerWithoutNegative, 5, 15),
        (Code::NotificationWithoutVariable, 16, 123),
        (Code::VariableWithoutField, 15, 37),
        (Code::TextComparison, 21, 25),
        (Code::UnusedDef, 19, 1),
        (Code::ActorWithoutAction, 15, 14),
        (Code::VariableFromOwnStep, 15, 37),
        (Code::LongText, 15, 19),
        (Code::InvalidEffect, 16, 49),
    ]
}

fn position_expected(code: Code) -> (u32, u32) {
    positions()
        .into_iter()
        .find(|(c, _, _)| *c == code)
        .map(|(_, line, column)| (line, column))
        .unwrap_or_else(|| panic!("{code} sem posição esperada"))
}

fn case(code: Code, source: impl Into<String>) -> Case {
    let (line, column) = position_expected(code);
    Case {
        code,
        source: source.into(),
        limites: limites(),
        line,
        column,
    }
}

fn cases() -> Vec<Case> {
    let (line_load, column_load) = position_expected(Code::LoadLimit);
    vec![
        case(Code::Syntax, "flow(\n    id = \"teste\",\n"),
        case(Code::SourceTooLarge, "#".repeat(MAX_SOURCE_BYTES + 1)),
        case(
            Code::Dialect,
            format!("load(\"outro.star\", \"help\")\n{BASE}"),
        ),
        Case {
            code: Code::LoadLimit,
            source: BASE.to_owned(),
            limites: Limites {
                max_heap_bytes: 1,
                ..limites()
            },
            line: line_load,
            column: column_load,
        },
        case(Code::InvalidTopLevel, format!("contador = 0\n{BASE}")),
        case(
            Code::WrongType,
            BASE.replace("required = True", "required = \"sim\""),
        ),
        case(
            Code::UnknownName,
            format!("{BASE}\ndef minha(dados):\n    aberto = open(\"x.txt\")\n    return len(aberto) > 0\n"),
        ),
        case(
            Code::MissingFlow,
            "step(\n    id = \"entrada\",\n    name = \"Entrada\",\n)\n",
        ),
        case(
            Code::MissingArgument,
            BASE.replace("    start = \"entrada\",\n", ""),
        ),
        case(
            Code::UnknownArgument,
            BASE.replace("required = True", "obrigatorioo = True"),
        ),
        case(
            Code::InvalidId,
            BASE.replace("id = \"teste\"", "id = \"Teste Ruim\""),
        ),
        case(
            Code::DuplicateId,
            format!("{BASE}\nstep(\n    id = \"entrada\",\n    name = \"Repetida\",\n    actions = [action(\"outra\", \"Outra\", goes_to = end(\"repetida\"))],\n)\n"),
        ),
        case(
            Code::UnknownDestination,
            BASE.replace(
                "goes_to = end(\"pronto\", result = \"Feito\")",
                "goes_to = \"nao_existe\"",
            ),
        ),
        case(
            Code::DivergentEnd,
            format!("{BASE}\nstep(\n    id = \"outra\",\n    name = \"Outra\",\n    actions = [action(\"sair\", \"Sair\", goes_to = end(\"pronto\", result = \"Outro\"))],\n)\n"),
        ),
        case(
            Code::UnknownRequirement,
            BASE.replace("requires = [\"name\"]", "requires = [\"cep\"]"),
        ),
        case(
            Code::InvalidOptions,
            BASE.replace(
                "field(\"name\", \"Nome\", required = True)",
                "field(\"name\", \"Nome\", kind = \"opcao\", required = True)",
            ),
        ),
        case(
            Code::InvalidRuleOrActor,
            BASE.replace(
                "    name = \"Entrada\",\n",
                "    name = \"Entrada\",\n    actors = [\"client\"],\n",
            ),
        ),
        case(
            Code::UnknownType,
            BASE.replace(
                "field(\"name\", \"Nome\", required = True)",
                "field(\"name\", \"Nome\", kind = \"telefone\", required = True)",
            ),
        ),
        case(Code::MalformedCombinator, with_rule("equal(\"name\", \"x\")")),
        case(Code::UnknownField, with_rule("equal(\"entrada.cep\", \"x\")")),
        case(
            Code::DecisionCycle,
            format!(
                "{BASE}\ndecision(\n    id = \"a\",\n    condition = equal(\"entrada.name\", \"x\"),\n    then = \"b\",\n    otherwise = \"b\",\n)\n\ndecision(\n    id = \"b\",\n    condition = equal(\"entrada.name\", \"x\"),\n    then = \"a\",\n    otherwise = \"a\",\n)\n"
            ),
        ),
        case(
            Code::InvalidDef,
            format!("{BASE}\ndef minha(dados, extra):\n    return True\n"),
        ),
        case(
            Code::InvalidVariable,
            BASE.replace(
                "    name = \"Entrada\",\n",
                "    name = \"Entrada\",\n    on_enter = [message_to_customer(\"Olá {client.name}\")],\n",
            ),
        ),
        case(
            Code::ForbiddenInterpolation,
            BASE.replace(
                "    name = \"Entrada\",\n",
                "    name = \"Entrada\",\n    instruction = \"Veja {entrada.name}\",\n",
            ),
        ),
        case(Code::NodeLimit, flow_with_61_nodes()),
        case(
            Code::InvalidNumber,
            BASE.replace(
                "requires = [\"name\"], ",
                "requires = [\"name\"], effects = [notify_whatsapp(to = \"123\", message = \"Pedido {entrada.name}\")], ",
            ),
        ),
        case(
            Code::StageWithoutAction,
            BASE.replace(
                "    actions = [action(\"seguir\", \"Seguir\", requires = [\"name\"], goes_to = end(\"pronto\", result = \"Feito\"))],\n",
                "",
            ),
        ),
        case(
            Code::Unreachable,
            format!("{BASE}\nstep(\n    id = \"ilha\",\n    name = \"Ilha\",\n    actions = [action(\"sair\", \"Sair\", goes_to = end(\"ilha_end\"))],\n)\n"),
        ),
        case(Code::UnusedField, BASE.replace("requires = [\"name\"], ", "")),
        case(
            Code::OutsideOptions,
            format!(
                "{}\ndecision(\n    id = \"escolha\",\n    condition = equal(\"entrada.name\", \"talvez\"),\n    then = \"entrada\",\n    otherwise = \"entrada\",\n)\n",
                BASE.replace(
                    "field(\"name\", \"Nome\", required = True)",
                    "field(\"name\", \"Nome\", kind = \"opcao\", options = [\"sim\", \"nao\"], required = True)",
                )
            ),
        ),
        case(
            Code::ContradictoryCondition,
            with_rule("all_of(equal(\"entrada.name\", \"x\"), different(\"entrada.name\", \"x\"))"),
        ),
        case(
            Code::TriggerWithoutExamples,
            BASE.replace("        examples = [\"quero testar\"],\n", ""),
        ),
        case(
            Code::TriggerWithoutNegative,
            BASE.replace("        not_when = \"O client nao quer testar.\",\n", ""),
        ),
        case(
            Code::NotificationWithoutVariable,
            BASE.replace(
                "requires = [\"name\"], ",
                "requires = [\"name\"], effects = [notify_whatsapp(to = \"5521999990000\", message = \"Pedido entregue\")], ",
            ),
        ),
        case(
            Code::VariableWithoutField,
            BASE.replace(
                "    name = \"Entrada\",\n",
                "    name = \"Entrada\",\n    on_enter = [message_to_customer(\"Olá {entrada.cep}\")],\n",
            ),
        ),
        case(Code::TextComparison, with_rule("greater(\"entrada.name\", \"10\")")),
        case(
            Code::UnusedDef,
            format!("{BASE}\ndef minha(dados):\n    return True\n"),
        ),
        case(
            Code::ActorWithoutAction,
            BASE.replace(
                "    name = \"Entrada\",\n",
                "    name = \"Entrada\",\n    actors = [\"agente\", \"atendente\"],\n",
            )
            .replace(
                "action(\"seguir\", \"Seguir\",",
                "action(\"seguir\", \"Seguir\", actor = \"agente\",",
            ),
        ),
        case(
            Code::VariableFromOwnStep,
            BASE.replace(
                "    name = \"Entrada\",\n",
                "    name = \"Entrada\",\n    on_enter = [message_to_customer(\"Olá {entrada.name}\")],\n",
            ),
        ),
        case(
            Code::LongText,
            BASE.replace(
                "    name = \"Entrada\",\n",
                &format!("    name = \"Entrada\",\n    instruction = \"{}\",\n", "a".repeat(1200)),
            ),
        ),
        case(Code::InvalidEffect, invalid_calendar_flow()),
    ]
}

fn invalid_calendar_flow() -> String {
    r#"flow(
    id = "agenda",
    name = "Agenda",
    start = "entrada",
    trigger = trigger(
        when = "O client quer agendar.",
        not_when = "O client nao quer agendar.",
        examples = ["quero agendar"],
    ),
)

step(
    id = "entrada",
    name = "Entrada",
    fields = [field("data", "Data", required = True)],
    on_enter = [sync_calendar("create", start = "22/11/2026 14:42")],
    actions = [action("seguir", "Seguir", requires = ["data"], goes_to = end("pronto"))],
)
"#
    .to_owned()
}

fn flow_with_61_nodes() -> String {
    let mut source = String::from(
        "flow(\n    id = \"grande\",\n    name = \"Grande\",\n    start = \"e0\",\n    trigger = trigger(\n        when = \"O client quer testar.\",\n        not_when = \"O client nao quer testar.\",\n        examples = [\"quero testar\"],\n    ),\n)\n\n",
    );
    for index in 0..31 {
        source.push_str(&format!(
            "step(\n    id = \"e{index}\",\n    name = \"Etapa {index}\",\n    actions = [action(\"seguir\", \"Seguir\", goes_to = end(\"f{index}\"))],\n)\n\n"
        ));
    }
    source
}

#[test]
fn def_with_name_declaration_and_refused_with_position() {
    for name in ["step", "flow"] {
        let source = format!("{BASE}\ndef {name}(dados):\n    return True\n");
        let compiled = compiles(&source);
        let diagnostic = compiled
            .diagnostics
            .iter()
            .find(|d| d.code == Code::InvalidDef)
            .unwrap_or_else(|| {
                panic!(
                    "`def {name}(dados)` devia dar FLX24; diagnósticos: {:?}",
                    compiled.diagnostics
                )
            });
        assert_eq!(
            (diagnostic.line, diagnostic.column),
            (Some(19), Some(1)),
            "`def {name}` tem de apontar o começo da declaração: {diagnostic}"
        );
        assert!(
            diagnostic.message.contains(name),
            "a message tem de dizer qual é o name reservado: {}",
            diagnostic.message
        );
        assert!(compiled.ir.is_none(), "erro de forma não gera IR");
    }
}

#[test]
fn base_flow_has_no_diagnostic() {
    let compiled = compiles(BASE);
    assert!(
        compiled.diagnostics.is_empty(),
        "o flow base tem de passar limpo: {:?}",
        compiled.diagnostics
    );
    assert!(compiled.ir.is_some(), "o flow base tem de gerar IR");
}

#[test]
fn each_code_list_closed_has_case() {
    let mut seen: Vec<Code> = cases().iter().map(|case| case.code).collect();
    let total = seen.len();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), total, "dois casos to o mesmo código");
    assert_eq!(
        seen.len(),
        41,
        "a lista fechada tem 41 códigos do compilador"
    );
    for code in Code::from_compiler() {
        assert!(seen.contains(&code), "{code} sem caso que o dispare");
    }
}

#[test]
fn each_diagnostic_points_line_and_column_passage() {
    let mut failures: Vec<String> = Vec::new();
    for case in cases() {
        let compiled = compile(&case.source, &case.limites);
        let Some(diagnostic) = compiled.diagnostics.iter().find(|d| d.code == case.code) else {
            failures.push(format!(
                "{} não apareceu (diagnósticos: {:?})",
                case.code, compiled.diagnostics
            ));
            continue;
        };
        if (diagnostic.line, diagnostic.column) != (Some(case.line), Some(case.column)) {
            failures.push(format!(
                "{} em {:?}:{:?} (esperado {}:{}); trecho: {}",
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
            "{code} não devia aparecer num flow correto"
        );
    }
}

#[test]
fn error_blocks_ir_and_notice_does_not() {
    for case in cases() {
        let compiled = compile(&case.source, &case.limites);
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
        );
        assert_eq!(
            compiled.has_error(),
            error,
            "{} deveria {}bloquear a publicação",
            case.code,
            if error { "" } else { "não " }
        );
        if error {
            assert!(
                compiled.ir.is_none(),
                "{} é erro, então não pode sair IR",
                case.code
            );
        }
    }
}

#[test]
#[ignore]
fn inventario() {
    for case in cases() {
        let compiled = compile(&case.source, &case.limites);
        match compiled.diagnostics.iter().find(|d| d.code == case.code) {
            Some(d) => {
                let line = case
                    .source
                    .lines()
                    .nth(d.line.unwrap_or(1) as usize - 1)
                    .unwrap_or("<fora do text>");
                println!(
                    "{} => {:?}:{:?} | {}\n    {}",
                    case.code, d.line, d.column, d.message, line
                );
            }
            None => println!(
                "{} => AUSENTE (tem {:?})",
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
            "{name} tem diagnóstico: {:?}",
            compiled.diagnostics
        );
        let ir = compiled.ir.expect("o exemplo tem de gerar IR");
        let path = format!(
            "{}/../../tests/flows/ir/{}.json",
            env!("CARGO_MANIFEST_DIR"),
            name.trim_end_matches(".star")
        );
        let golden = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!("{path}: {error} — rode `cargo test -p poph-flows -- --ignored gera_douradas`")
        });
        let expected_ir = serde_json::from_str(&golden).expect("a dourada é JSON da IR");
        assert_eq!(ir, expected_ir, "a IR de {name} não bate com a dourada");
        assert_eq!(
            ir.to_json(),
            expected_json(&path),
            "a forma compacta de {name} não é a gravada"
        );
    }
}

fn expected_json(path: &str) -> String {
    let text = std::fs::read_to_string(path).expect("dourada legível");
    let ir: poph_flows::Ir = serde_json::from_str(&text).expect("dourada é IR");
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
            "{name} tem diagnóstico: {:?}",
            compiled.diagnostics
        );
        let ir = compiled.ir.expect("o exemplo tem de gerar IR");
        let path = format!(
            "{}/../../tests/flows/ir/{}.json",
            env!("CARGO_MANIFEST_DIR"),
            name.trim_end_matches(".star")
        );
        std::fs::create_dir_all(
            std::path::Path::new(&path)
                .parent()
                .expect("a dourada tem pasta"),
        )
        .expect("criar a pasta das douradas");
        std::fs::write(&path, serde_json::to_string_pretty(&ir).unwrap() + "\n")
            .unwrap_or_else(|error| panic!("{path}: {error}"));
        println!("gravada {path}");
    }
}

#[test]
fn two_compilations_produce_same_ir_byte_for_byte() {
    for name in ["triage_support.star", "confirm_delivery.star"] {
        let source = example(name);
        let first_pass = compiles(&source).ir.expect("IR").to_json();
        let second_pass = compiles(&source).ir.expect("IR").to_json();
        assert_eq!(first_pass, second_pass, "{name} não é determinístico");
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
            .map(|h| h.join().expect("thread sem pânico"))
            .collect()
    });
    for result in results {
        assert_eq!(result, expected_json, "a IR mudou entre threads");
    }
}

#[test]
fn pathological_script_ends_with_error_without_hanging() {
    let cases: Vec<(&str, String)> = vec![
        ("load", format!("load(\"outro.star\", \"x\")\n{BASE}")),
        (
            "while",
            format!("{BASE}\ndef gira(dados):\n    while True:\n        pass\n    return True\n"),
        ),
        (
            "recursao",
            format!("{BASE}\ndef gira(dados):\n    return gira(dados)\n"),
        ),
        (
            "alocacao monstro",
            BASE.replace(
                "    name = \"Entrada\",\n",
                "    name = \"Entrada\",\n    instruction = \"x\" * 1000000000,\n",
            ),
        ),
        (
            "relogio",
            format!("{BASE}\ndef agora(dados):\n    return time.time() > 0\n"),
        ),
        (
            "arquivo",
            format!("{BASE}\ndef ler(dados):\n    return open(\"/etc/passwd\").read() != \"\"\n"),
        ),
        (
            "rede",
            format!("{BASE}\ndef baixar(dados):\n    return socket.gethostname() != \"\"\n"),
        ),
        (
            "aleatorio",
            format!("{BASE}\ndef sorte(dados):\n    return random.random() > 0.5\n"),
        ),
    ];
    for (name, source) in cases {
        let beginning = Instant::now();
        let compiled = compiles(&source);
        let gasto = beginning.elapsed();
        assert!(
            compiled.has_error(),
            "o caso `{name}` tinha de terminar com erro, e passou"
        );
        assert!(
            gasto < Duration::from_secs(2),
            "o caso `{name}` demorou {gasto:?}"
        );
    }
}

#[test]
fn foreign_input_does_not_crash_compiler() {
    let cases = [
        "",
        "   \n\n\t\n",
        "# só comentário\n",
        "def minha(dados):\n    return True\n",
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
            let read = poph_flows::Ir::from_json(&ir.to_json()).expect("a IR volta do JSON");
            assert_eq!(&read, ir, "ida e volta da IR em {source:?}");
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
    let tight = Limites {
        load_deadline: Duration::ZERO,
        ..Limites::default()
    };
    let compiled = compile(BASE, &tight);
    assert!(
        compiled
            .diagnostics
            .iter()
            .any(|d| d.code == Code::LoadLimit),
        "prazo zero tinha de estourar o limite de carga: {:?}",
        compiled.diagnostics
    );
    assert!(compiles(BASE).ir.is_some());
}

#[test]
fn load_accepts_ir_that_came_from_own_text() {
    let source = example("schedule_visit.star");
    let ir = compiles(&source).ir.expect("IR");
    let loaded = load(&ir, &source, &limites()).expect("a IR do text tem de carregar");
    assert_eq!(loaded, ir);
}

#[test]
fn load_refuses_tampered_ir_with_divergent_ir() {
    let source = example("schedule_visit.star");
    let mut ir = compiles(&source).ir.expect("IR");
    ir.steps[1].actions[0].label = "Visita combinada (adulterado)".to_owned();
    match load(&ir, &source, &limites()) {
        Err(LoadFailure::Divergent { flow, motivo }) => {
            assert_eq!(flow, "agendar_visita");
            assert!(
                motivo.contains("as steps"),
                "o motivo tem de dizer o que divergiu: {motivo}"
            );
        }
        other => panic!("devia falhar com ir_divergente, e voltou {other:?}"),
    }
}

#[test]
fn load_refuses_text_that_does_not_compile() {
    let source = example("schedule_visit.star");
    let ir = compiles(&source).ir.expect("IR");
    let quebrado = source.replace("start = \"coleta\",", "");
    match load(&ir, &quebrado, &limites()) {
        Err(LoadFailure::Form(diagnostics)) => {
            assert!(
                diagnostics.iter().any(|d| d.code == Code::MissingArgument),
                "esperava FLX11: {diagnostics:?}"
            );
            assert_eq!(LoadFailure::Form(diagnostics).code(), "flow_invalido");
        }
        other => panic!("devia falhar por forma, e voltou {other:?}"),
    }
}

#[test]
fn ir_ignores_unknown_field_on_read() {
    let source = example("schedule_visit.star");
    let ir = compiles(&source).ir.expect("IR");
    let mut json: serde_json::Value = serde_json::from_str(&ir.to_json()).expect("JSON");
    json["field_do_futuro"] = serde_json::json!({"qualquer": "coisa"});
    let read = poph_flows::Ir::from_json(&json.to_string()).expect("field desconhecido é ignorado");
    assert_eq!(read, ir);
}

fn schedule_flow() -> String {
    r#"flow(
    id = "agenda",
    name = "Agenda",
    start = "entrada",
    trigger = trigger(
        when = "O client quer agendar.",
        not_when = "O client nao quer agendar.",
        examples = ["quero agendar"],
    ),
)

step(
    id = "entrada",
    name = "Entrada",
    fields = [
        field("data", "Data", required = True),
        field("end", "Fim"),
        field("endereco", "Endereço"),
        field("executor", "Executor"),
    ],
    actions = [action(
        "seguir",
        "Seguir",
        requires = ["data", "end", "endereco", "executor"],
        effects = [sync_calendar(
            "create",
            start = "{entrada.data}",
            end = "{entrada.end}",
            title = "Visita {case.id}",
            location = "{entrada.endereco}",
            executor = "{entrada.executor}",
        )],
        goes_to = "remarcar",
    )],
)

step(
    id = "remarcar",
    name = "Remarcar",
    on_enter = [sync_calendar("update", start = "{entrada.data}")],
    actions = [action(
        "fechar",
        "Fechar",
        effects = [sync_calendar("remove")],
        goes_to = end("pronto"),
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
        "o flow da agenda tem de passar limpo: {:?}",
        compiled.diagnostics
    );
    let ir = compiled.ir.expect("IA da agenda");
    let value: serde_json::Value = serde_json::from_str(&ir.to_json()).expect("JSON da IR");
    assert_eq!(
        value["steps"][0]["actions"][0]["effects"][0],
        serde_json::json!({
            "kind": "sync_calendar",
            "operation": "create",
            "start": "{entrada.data}",
            "end": "{entrada.end}",
            "title": "Visita {case.id}",
            "location": "{entrada.endereco}",
            "executor": "{entrada.executor}",
        })
    );
    assert_eq!(
        value["steps"][1]["on_enter"][0],
        serde_json::json!({
            "kind": "sync_calendar",
            "operation": "update",
            "start": "{entrada.data}",
            "end": null,
            "title": null,
            "location": null,
            "executor": null,
        }),
        "os argumentos opcionais ausentes saem como null no schema versão 1"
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
    id = "agenda",
    name = "Agenda",
    start = "entrada",
    trigger = trigger(
        when = "O client quer agendar.",
        not_when = "O client nao quer agendar.",
        examples = ["quero agendar"],
    ),
)

step(
    id = "entrada",
    name = "Entrada",
    fields = [field("data", "Data", required = True)],
    actions = [action("seguir", "Seguir", requires = ["data"], effects = [{effect}], goes_to = end("pronto"))],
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
        "sync_calendar(\"create\", start = \"{entrada.nao_existe}\")",
    ));
    assert!(
        compiled.ir.is_some(),
        "variável desconhecida é aviso, não erro: {:?}",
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
