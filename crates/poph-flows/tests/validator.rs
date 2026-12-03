use std::collections::BTreeSet;

use poph_flows::{
    Code, Departamento, Diagnostic, Ir, Limites, compile, resolve_departments, validate,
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
    Ir::from_json(&value.to_string()).expect("a IR mutada continua sendo JSON válido")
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
            "{name} tem diagnóstico: {diagnostic:?}"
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
    json!({"id": id, "label": "Extra", "kind": "texto", "required": false, "options": [], "help": null})
}

fn cases() -> Vec<Case> {
    vec![
        Case {
            name: "duas steps com o mesmo id",
            base: "confirm_delivery",
            code: Code::DuplicateId,
            mutation: |v| v["steps"][1]["id"] = json!("identificacao"),
            passage: "steps[1]",
        },
        Case {
            name: "dois fields com o mesmo id na step",
            base: "confirm_delivery",
            code: Code::DuplicateId,
            mutation: |v| v["steps"][2]["fields"] = json!([field("extra"), field("extra")]),
            passage: "fields[1]",
        },
        Case {
            name: "dois ends com o mesmo id",
            base: "confirm_delivery",
            code: Code::DuplicateId,
            mutation: |v| {
                let first_result = v["ends"][0].clone();
                v["ends"][1] = first_result;
            },
            passage: "ends[1]",
        },
        Case {
            name: "ação que vai to step inexistente",
            base: "confirm_delivery",
            code: Code::UnknownDestination,
            mutation: |v| v["steps"][0]["actions"][0]["goes_to"]["id"] = json!("nao_existe"),
            passage: "> goes_to",
        },
        Case {
            name: "início que não é step",
            base: "confirm_delivery",
            code: Code::UnknownDestination,
            mutation: |v| v["start"] = json!("nao_existe"),
            passage: "start",
        },
        Case {
            name: "decisão que vai to decisão inexistente",
            base: "triage_support",
            code: Code::UnknownDestination,
            mutation: |v| {
                v["decisions"][0]["then"] = json!({"kind": "decision", "id": "nao_existe"})
            },
            passage: "> then",
        },
        Case {
            name: "destino to end que não está declarado em ends",
            base: "confirm_delivery",
            code: Code::UnknownDestination,
            mutation: |v| v["steps"][1]["actions"][0]["goes_to"]["id"] = json!("outro_end"),
            passage: "> goes_to",
        },
        Case {
            name: "mesmo end com result different do declarado",
            base: "confirm_delivery",
            code: Code::DivergentEnd,
            mutation: |v| v["ends"][0]["result"] = json!("Outra coisa"),
            passage: "> goes_to",
        },
        Case {
            name: "requires field que a step não tem",
            base: "confirm_delivery",
            code: Code::UnknownRequirement,
            mutation: |v| v["steps"][0]["actions"][0]["requires"] = json!(["cep"]),
            passage: "> requires",
        },
        Case {
            name: "field opcao com uma opção só",
            base: "confirm_delivery",
            code: Code::InvalidOptions,
            mutation: |v| v["steps"][1]["fields"][0]["options"] = json!(["sim"]),
            passage: "fields[0]",
        },
        Case {
            name: "field de text com opções",
            base: "confirm_delivery",
            code: Code::InvalidOptions,
            mutation: |v| v["steps"][0]["fields"][0]["options"] = json!(["sim", "nao"]),
            passage: "fields[0]",
        },
        Case {
            name: "ação de actor que a step não permite",
            base: "confirm_delivery",
            code: Code::InvalidRuleOrActor,
            mutation: |v| v["steps"][0]["actions"][0]["actor"] = json!("atendente"),
            passage: "> actor",
        },
        Case {
            name: "decisão que chama def inexistente",
            base: "triage_support",
            code: Code::InvalidRuleOrActor,
            mutation: |v| v["decisions"][0]["condition"]["args"][1]["name"] = json!("nao_existe"),
            passage: "decisions[0] (id \"classificar\") > condition",
        },
        Case {
            name: "regra que compara field sem step",
            base: "triage_support",
            code: Code::MalformedCombinator,
            mutation: |v| {
                v["decisions"][0]["condition"] =
                    json!({"kind": "equal", "field": "sem_ponto", "value": "sim"})
            },
            passage: " > condition",
        },
        Case {
            name: "regra que compara field inexistente",
            base: "triage_support",
            code: Code::UnknownField,
            mutation: |v| {
                v["decisions"][0]["condition"] =
                    json!({"kind": "equal", "field": "relato.inexistente", "value": "sim"})
            },
            passage: " > condition",
        },
        Case {
            name: "decisão que aponta to si mesma",
            base: "triage_support",
            code: Code::DecisionCycle,
            mutation: |v| {
                v["decisions"][0]["otherwise"] = json!({"kind": "decision", "id": "classificar"})
            },
            passage: "decisions[0] (id \"classificar\")",
        },
        Case {
            name: "flow acima do teto de nós",
            base: "schedule_visit",
            code: Code::NodeLimit,
            mutation: |v| {
                let modelo = v["steps"][0].clone();
                let list = v["steps"].as_array_mut().expect("steps é lista");
                for i in 0..60 {
                    let mut new_stage = modelo.clone();
                    new_stage["id"] = json!(format!("extra_{i}"));
                    list.push(new_stage);
                }
            },
            passage: "flow (id",
        },
        Case {
            name: "step sem ação",
            base: "confirm_delivery",
            code: Code::StageWithoutAction,
            mutation: |v| v["steps"][2]["actions"] = json!([]),
            passage: "steps[2]",
        },
        Case {
            name: "step inalcançável",
            base: "confirm_delivery",
            code: Code::Unreachable,
            mutation: |v| {
                let mut new_stage = v["steps"][0].clone();
                new_stage["id"] = json!("solta");
                new_stage["name"] = json!("Solta");
                new_stage["actions"][0]["id"] = json!("sair");
                new_stage["actions"][0]["goes_to"] = json!({"kind": "end", "id": "concluido", "result": "Entrega confirmada", "ends_service": true});
                v["steps"].as_array_mut().expect("lista").push(new_stage);
            },
            passage: "steps[3]",
        },
        Case {
            name: "field que ninguém usa",
            base: "confirm_delivery",
            code: Code::UnusedField,
            mutation: |v| v["steps"][2]["fields"] = json!([field("extra")]),
            passage: "fields[0]",
        },
        Case {
            name: "comparação com value fora das opções",
            base: "triage_support",
            code: Code::OutsideOptions,
            mutation: |v| {
                v["decisions"][0]["condition"] =
                    json!({"kind": "equal", "field": "relato.afeta_agora", "value": "talvez"})
            },
            passage: " > condition",
        },
        Case {
            name: "condição que sempre dá o mesmo result",
            base: "triage_support",
            code: Code::ContradictoryCondition,
            mutation: |v| {
                v["decisions"][0]["condition"] = json!({
                    "kind": "all_of",
                    "args": [
                        {"kind": "equal", "field": "relato.afeta_agora", "value": "sim"},
                        {"kind": "different", "field": "relato.afeta_agora", "value": "sim"}
                    ]
                })
            },
            passage: " > condition",
        },
        Case {
            name: "greater em field que não é número",
            base: "triage_support",
            code: Code::TextComparison,
            mutation: |v| {
                v["decisions"][0]["condition"] =
                    json!({"kind": "greater", "field": "relato.resumo", "value": "10"})
            },
            passage: " > condition",
        },
        Case {
            name: "def que nenhuma decisão usa",
            base: "triage_support",
            code: Code::UnusedDef,
            mutation: |v| {
                v["decisions"][0]["condition"] =
                    json!({"kind": "equal", "field": "relato.afeta_agora", "value": "sim"})
            },
            passage: "defs[0] (name \"problema_grave\")",
        },
        Case {
            name: "message com variável de formato inválido",
            base: "confirm_delivery",
            code: Code::InvalidVariable,
            mutation: |v| v["steps"][1]["on_enter"][0]["text"] = json!("Olá {client.name}"),
            passage: "steps[1] (id \"confirmacao\") > on_enter[0] > text",
        },
        Case {
            name: "message com variável de field inexistente",
            base: "confirm_delivery",
            code: Code::VariableWithoutField,
            mutation: |v| {
                v["steps"][1]["on_enter"][0]["text"] =
                    json!("Vou confirmar o pedido {identificacao.numero_pedido}.")
            },
            passage: "steps[1] (id \"confirmacao\") > on_enter[0] > text",
        },
        Case {
            name: "on_enter com variável do próprio passo",
            base: "confirm_delivery",
            code: Code::VariableFromOwnStep,
            mutation: |v| {
                v["steps"][1]["on_enter"][0]["text"] =
                    json!("A entrega foi recebida? {confirmacao.recebido}")
            },
            passage: "steps[1] (id \"confirmacao\") > on_enter[0] > text",
        },
        Case {
            name: "combinador `nao` com duas condições",
            base: "triage_support",
            code: Code::MalformedCombinator,
            mutation: |v| {
                v["decisions"][0]["condition"] = json!({
                    "kind": "not_",
                    "args": [
                        {"kind": "equal", "field": "relato.afeta_agora", "value": "sim"},
                        {"kind": "equal", "field": "relato.resumo", "value": "x"}
                    ]
                })
            },
            passage: "decisions[0] (id \"classificar\") > condition",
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
                "{}: {} não apareceu (tem {:?})",
                case.name,
                case.code,
                codes(&diagnostic)
            ));
            continue;
        };
        let path = finding.path().unwrap_or("<sem caminho>");
        if !path.contains(case.passage) {
            failures.push(format!(
                "{}: caminho `{path}` não contém `{}`",
                case.name, case.passage
            ));
        }
        if finding.line().is_some() || finding.column().is_some() {
            failures.push(format!(
                "{}: {} veio com linha {:?} e coluna {:?}",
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
            "{required} sem caso de IR de fora"
        );
    }
}

#[test]
fn diagnostics_and_nodes_order_does_not_change_between_calls() {
    let mut value = golden("confirm_delivery");
    value["steps"][0]["actions"][0]["requires"] = json!(["pedido", "cep"]);
    value["steps"][1]["fields"][0]["options"] = json!(["sim"]);
    value["steps"][2]["actions"] = json!([]);

    let first_pass = validate(&ir(&value));
    let second_pass = validate(&ir(&value));
    assert_eq!(first_pass, second_pass, "mesma IR tem de dar a mesma lista");

    let codes: Vec<Code> = first_pass.iter().map(|d| d.code).collect();
    assert_eq!(
        codes,
        vec![
            Code::UnknownRequirement,
            Code::InvalidOptions,
            Code::StageWithoutAction,
        ],
        "os diagnósticos saem na ordem dos nós da IR: {first_pass:?}"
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
                "[action(\"seguir\", \"Seguir\", requires = [\"name\"], goes_to = end(\"pronto\"))]",
                "",
            ),
        ),
        (
            Code::OutsideOptions,
            [
                script(
                    "field(\"periodo\", \"Período\", kind = \"opcao\", options = [\"manhã\", \"tarde\"])",
                    "[action(\"seguir\", \"Seguir\", goes_to = end(\"pronto\"))]",
                    "",
                ),
                decision("equal(\"entrada.periodo\", \"noite\")"),
            ]
            .concat(),
        ),
        (
            Code::ContradictoryCondition,
            [
                script(
                    "field(\"periodo\", \"Período\", kind = \"opcao\", options = [\"manhã\", \"tarde\"])",
                    "[action(\"seguir\", \"Seguir\", goes_to = end(\"pronto\"))]",
                    "",
                ),
                decision(
                    "all_of(equal(\"entrada.periodo\", \"manhã\"), different(\"entrada.periodo\", \"manhã\"))",
                ),
            ]
            .concat(),
        ),
        (
            Code::TextComparison,
            [
                script(
                    "field(\"name\", \"Nome\")",
                    "[action(\"seguir\", \"Seguir\", goes_to = end(\"pronto\"))]",
                    "",
                ),
                decision("greater(\"entrada.name\", \"10\")"),
            ]
            .concat(),
        ),
        (
            Code::UnusedDef,
            format!(
                "{}def problema_grave(dados):\n    return True\n",
                script(
                    "field(\"name\", \"Nome\")",
                    "[action(\"seguir\", \"Seguir\", requires = [\"name\"], goes_to = end(\"pronto\"))]",
                    "",
                )
            ),
        ),
        (
            Code::ActorWithoutAction,
            script(
                "field(\"name\", \"Nome\")",
                "[action(\"seguir\", \"Seguir\", requires = [\"name\"], actor = \"agente\", goes_to = end(\"pronto\"))]",
                "actors = [\"agente\", \"atendente\"],",
            ),
        ),
        (
            Code::VariableWithoutField,
            script(
                "field(\"name\", \"Nome\")",
                "[action(\"seguir\", \"Seguir\", requires = [\"name\"], goes_to = end(\"pronto\"))]",
                "on_enter = [message_to_customer(\"Olá, {entrada.inexistente}.\")],",
            ),
        ),
        (
            Code::VariableFromOwnStep,
            script(
                "field(\"name\", \"Nome\")",
                "[action(\"seguir\", \"Seguir\", requires = [\"name\"], goes_to = end(\"pronto\"))]",
                "on_enter = [message_to_customer(\"Olá, {entrada.name}.\")],",
            ),
        ),
        (
            Code::Unreachable,
            [
                script(
                    "field(\"name\", \"Nome\")",
                    "[action(\"seguir\", \"Seguir\", requires = [\"name\"], goes_to = end(\"pronto\"))]",
                    "",
                ),
                "step(id = \"solta\", name = \"Solta\", actions = [action(\"sair\", \"Sair\", goes_to = end(\"pronto\"))])\n".to_owned(),
            ]
            .concat(),
        ),
    ] {
        let compiled = compile(&source, &Limites::default());
        assert!(
            compiled.ir.is_some(),
            "{code}: o script de teste tem de gerar IR; diagnósticos: {:?}",
            compiled.diagnostics
        );
        assert!(
            codes(&compiled.diagnostics).contains(&code),
            "{code}: o compilador não emitiu (tem {:?})",
            codes(&compiled.diagnostics)
        );
        let of_ir = validate(compiled.ir.as_ref().expect("IR"));
        assert!(
            codes(&of_ir).contains(&code),
            "{code}: o validador não emitiu sobre a IR (tem {:?})",
            codes(&of_ir)
        );
    }
}

fn script(fields: &str, actions: &str, extra_step: &str) -> String {
    format!(
        r#"flow(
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
    {extra_step}
    fields = [{fields}],
    actions = {actions},
)
"#
    )
}

fn decision(rule: &str) -> String {
    format!(
        "decision(id = \"escolha\", condition = {rule}, then = \"entrada\", otherwise = \"entrada\")\n"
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
    let departments = vec![Departamento {
        id: "dep_logistica".to_owned(),
        name: "Logística".to_owned(),
    }];
    let (resolutions, diagnostics) = resolve_departments(&flow, &departments);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(
        resolutions,
        vec![poph_flows::Resolution {
            name: "Logística".to_owned(),
            department_id: Some("dep_logistica".to_owned()),
        }]
    );
}

#[test]
fn department_org_lacks_becomes_flx65_notice_without_id() {
    let flow = ir(&golden("confirm_delivery"));
    let (resolutions, diagnostics) = resolve_departments(
        &flow,
        &[Departamento {
            id: "dep_x".to_owned(),
            name: "Financeiro".to_owned(),
        }],
    );
    assert_eq!(resolutions.len(), 1);
    assert_eq!(resolutions[0].name, "Logística");
    assert_eq!(resolutions[0].department_id, None);
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].code, Code::UnknownDepartment);
    assert!(!diagnostics[0].is_error(), "FLX65 é aviso, não erro");
    assert!(
        diagnostics[0].path().is_some_and(
            |path| path.contains("steps[2] (id \"extravio\") > actions[0] > effects[0]")
        ),
        "{:?}",
        diagnostics[0].path()
    );
    assert!(diagnostics[0].message.contains("Logística"));
}

#[test]
fn repeated_name_in_org_becomes_notice_and_does_not_resolve() {
    let flow = ir(&golden("confirm_delivery"));
    let departments = vec![
        Departamento {
            id: "dep_1".to_owned(),
            name: "Logística".to_owned(),
        },
        Departamento {
            id: "dep_2".to_owned(),
            name: " logística".to_owned(),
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
    let flow = forwards_for_department("  LOGÍSTICA ");
    let (resolutions, diagnostics) = resolve_departments(
        &flow,
        &[Departamento {
            id: "dep_1".to_owned(),
            name: "Logística".to_owned(),
        }],
    );
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    assert_eq!(resolutions[0].department_id.as_deref(), Some("dep_1"));
    let flow = forwards_for_department("Logistica");
    let (resolutions, diagnostics) = resolve_departments(
        &flow,
        &[Departamento {
            id: "dep_1".to_owned(),
            name: "Logística".to_owned(),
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
        json!("Pedido {identificacao.pedido} do client {client.peer} (case {case.id}).");
    value["steps"][1]["actions"][0]["effects"][0]["message"] =
        json!("Pedido {identificacao.pedido} entregue to {client.peer}.");
    let diagnostic = validate(&ir(&value));
    assert!(diagnostic.is_empty(), "{diagnostic:?}");
}

#[test]
fn name_mentioned_twice_appears_once() {
    let mut value = golden("confirm_delivery");
    value["steps"][0]["on_enter"] = json!([{"kind": "forward", "department": "Logística"}]);
    let flow = ir(&value);
    let (resolutions, diagnostics) = resolve_departments(
        &flow,
        &[Departamento {
            id: "dep_1".to_owned(),
            name: "Logística".to_owned(),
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
    let path = format!("{}/../../docs/FLOW_LANGUAGE.md", env!("CARGO_MANIFEST_DIR"));
    let document = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    let missing: Vec<&str> = Code::ALL
        .iter()
        .filter(|code| !document.contains(code.as_text()))
        .map(|code| code.as_text())
        .collect();
    assert!(
        missing.is_empty(),
        "código fora do §10 do FLUXOS_LINGUAGEM.md: {missing:?}"
    );
}

fn schedule_script() -> &'static str {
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
    actions = [action("fechar", "Fechar", effects = [sync_calendar("remove")], goes_to = end("pronto"))],
)
"#
}

fn schedule_value() -> Value {
    let compiled = compile(schedule_script(), &Limites::default());
    assert!(compiled.ir.is_some(), "{:?}", compiled.diagnostics);
    let ir = compiled.ir.expect("IR da agenda");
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
            "operação desconhecida",
            |v| v["steps"][0]["actions"][0]["effects"][0]["operation"] = json!("delete"),
            Code::InvalidEffect,
        ),
        (
            "create sem start",
            |v| v["steps"][0]["actions"][0]["effects"][0]["start"] = Value::Null,
            Code::InvalidEffect,
        ),
        (
            "start malformado",
            |v| v["steps"][0]["actions"][0]["effects"][0]["start"] = json!("22/11/2026 14:42"),
            Code::InvalidEffect,
        ),
        (
            "start sem fuso",
            |v| v["steps"][0]["actions"][0]["effects"][0]["start"] = json!("2027-01-10T18:00:00"),
            Code::InvalidEffect,
        ),
        (
            "end antes do start",
            |v| {
                v["steps"][0]["actions"][0]["effects"][0]["start"] =
                    json!("2027-01-10T18:00:00-03:00");
                v["steps"][0]["actions"][0]["effects"][0]["end"] =
                    json!("2027-01-10T17:00:00-03:00");
            },
            Code::InvalidEffect,
        ),
        (
            "remove com argumento",
            |v| {
                v["steps"][0]["actions"][0]["effects"][0]["operation"] = json!("remove");
                v["steps"][0]["actions"][0]["effects"][0]["title"] = json!("Visita");
            },
            Code::InvalidEffect,
        ),
        (
            "variável inexistente no start",
            |v| v["steps"][0]["actions"][0]["effects"][0]["start"] = json!("{entrada.nao_existe}"),
            Code::VariableWithoutField,
        ),
        (
            "variável com formato inválido",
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
            "{name}: esperava {code}, veio {diagnostic:?}"
        );
    }
}
