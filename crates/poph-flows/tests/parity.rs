use std::sync::OnceLock;

use poph_flows::engine::{Campos, Context, entry_effects, execute_action, required_actors, start};
use poph_flows::ir::{
    Action, Decision, Destination, Effect, End, Field, Flow, Ir, Rule, Step, Trigger,
};
use poph_flows::rules::{Data, RuleEvaluator};
use poph_types::{ActionActor, ExecutionStatus, FieldKind, RecordEventKind};
use serde_json::{Value as Json, json};

fn context() -> Context<'static> {
    static EVALUATOR: OnceLock<RuleEvaluator> = OnceLock::new();
    Context::new(EVALUATOR.get_or_init(RuleEvaluator::without_functions))
}

fn field(id: &str, kind: FieldKind, required: bool) -> Field {
    Field {
        id: id.to_owned(),
        label: id.to_uppercase(),
        kind,
        required,
        options: Vec::new(),
        help: None,
    }
}

fn field_option(id: &str, options: &[&str]) -> Field {
    Field {
        id: id.to_owned(),
        label: id.to_uppercase(),
        kind: FieldKind::Option,
        required: true,
        options: options.iter().map(|option| (*option).to_owned()).collect(),
        help: None,
    }
}

fn action(id: &str, actor: Option<ActionActor>, requires: &[&str], target: Destination) -> Action {
    Action {
        id: id.to_owned(),
        label: id.to_uppercase(),
        requires: requires.iter().map(|name| (*name).to_owned()).collect(),
        actor,
        goes_to: target,
        effects: Vec::new(),
    }
}

fn action_for_step(
    id: &str,
    actor: Option<ActionActor>,
    requires: &[&str],
    goes_for: &str,
) -> Action {
    action(
        id,
        actor,
        requires,
        Destination::Step {
            id: goes_for.to_owned(),
        },
    )
}

fn action_for_end(
    id: &str,
    actor: Option<ActionActor>,
    result: &str,
    closes_service: bool,
) -> Action {
    action(
        id,
        actor,
        &[],
        Destination::End {
            id: "concluido".to_owned(),
            result: Some(result.to_owned()),
            ends_service: closes_service,
        },
    )
}

fn step(id: &str, actors: &[ActionActor], fields: Vec<Field>, actions: Vec<Action>) -> Step {
    Step {
        id: id.to_owned(),
        name: id.to_uppercase(),
        instruction: None,
        action_actors: actors.to_vec(),
        fields,
        actions,
        on_enter: Vec::new(),
    }
}

fn step_with_entry(
    id: &str,
    actors: &[ActionActor],
    fields: Vec<Field>,
    actions: Vec<Action>,
    enter: Vec<Effect>,
) -> Step {
    Step {
        on_enter: enter,
        ..step(id, actors, fields, actions)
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

fn goes_for(id: &str) -> Destination {
    Destination::Step { id: id.to_owned() }
}

fn flow(beginning: &str, steps: Vec<Step>, decisions: Vec<Decision>) -> Ir {
    Ir {
        schema_version: poph_flows::ir::SCHEMA_VERSION,
        flow: Flow {
            id: "teste_paridade".to_owned(),
            name: "Teste da paridade".to_owned(),
            description: None,
        },
        trigger: Trigger {
            when: "the client asks for a quote".to_owned(),
            not_when: None,
            examples: vec!["I want a quote".to_owned()],
        },
        start: beginning.to_owned(),
        steps,
        decisions,
        ends: vec![
            End {
                id: "concluido".to_owned(),
                result: Some("Finished".to_owned()),
                ends_service: false,
            },
            End {
                id: "encerrado".to_owned(),
                result: Some("Atendimento encerrado".to_owned()),
                ends_service: true,
            },
        ],
        defs: Vec::new(),
    }
}

fn fields(value: Json) -> Campos {
    value
        .as_object()
        .expect("o caso informa um objeto de fields")
        .clone()
}

fn without_fields() -> Campos {
    Campos::new()
}

fn data(value: Json) -> Data {
    value
        .as_object()
        .expect("o caso informa um objeto de dados")
        .clone()
}

fn kinds(result: &poph_flows::engine::Resultado) -> Vec<RecordEventKind> {
    result.events.iter().map(|evento| evento.kind).collect()
}

fn flow_two_actors() -> Ir {
    flow(
        "execucao",
        vec![
            step(
                "execucao",
                &[ActionActor::Agent, ActionActor::Attendant],
                Vec::new(),
                vec![
                    action_for_step("agente_conclui", Some(ActionActor::Agent), &[], "pos"),
                    action_for_step("atendente_valida", Some(ActionActor::Attendant), &[], "pos"),
                ],
            ),
            step(
                "pos",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end(
                    "fechar",
                    Some(ActionActor::Agent),
                    "Done",
                    false,
                )],
            ),
        ],
        Vec::new(),
    )
}

#[test]
fn auto_advances_when_only_required_actor_is_who_acted() {
    let ir = flow(
        "abertura",
        vec![
            step(
                "abertura",
                &[ActionActor::Agent],
                vec![field("relato", FieldKind::Text, true)],
                vec![action_for_step(
                    "registrar_relato",
                    None,
                    &["relato"],
                    "orcamento",
                )],
            ),
            step(
                "orcamento",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("fechar", None, "Done", false)],
            ),
        ],
        Vec::new(),
    );
    let estado = start(&ir).expect("the execution starts");

    let result = execute_action(
        &ir,
        &estado,
        "registrar_relato",
        &fields(json!({ "relato": "Chuveiro queimado" })),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("the action is accepted");

    assert_eq!(result.new_state.no_atual, goes_for("orcamento"));
    assert_eq!(result.new_state.status, ExecutionStatus::Active);
    assert_eq!(
        result.new_state.data["abertura"]["relato"],
        json!("Chuveiro queimado")
    );
    assert!(
        result.waiting.is_empty(),
        "whoever acts alone leaves no one pending"
    );
    assert!(kinds(&result).contains(&RecordEventKind::StepEntered));
}

#[test]
fn auto_stays_partial_when_other_restricted_actor_missing() {
    let ir = flow_two_actors();
    let estado = start(&ir).expect("the execution starts");

    let result = execute_action(
        &ir,
        &estado,
        "atendente_valida",
        &without_fields(),
        ActionActor::Attendant,
        Some("k1"),
        &context(),
    )
    .expect("the action is accepted");

    assert_eq!(result.new_state.no_atual, goes_for("execucao"));
    assert_eq!(result.new_state.status, ExecutionStatus::Active);
    assert_eq!(
        result.new_state.actors_who_acted,
        vec![ActionActor::Attendant]
    );
    assert_eq!(
        result.waiting,
        vec![ActionActor::Agent],
        "o Python devolve `waiting_on == [agent]`"
    );
    assert_eq!(kinds(&result), vec![RecordEventKind::ActionExecuted]);
    assert_eq!(
        required_actors(ir.steps.first().expect("there is a step")),
        vec![ActionActor::Agent, ActionActor::Attendant]
    );
}

#[test]
fn auto_advances_when_second_actor_restricted_acts() {
    let ir = flow_two_actors();
    let estado = start(&ir).expect("the execution starts");
    let partial = execute_action(
        &ir,
        &estado,
        "atendente_valida",
        &without_fields(),
        ActionActor::Attendant,
        Some("k1"),
        &context(),
    )
    .expect("the first action is accepted");

    let result = execute_action(
        &ir,
        &partial.new_state,
        "agente_conclui",
        &without_fields(),
        ActionActor::Agent,
        Some("k2"),
        &context(),
    )
    .expect("the second action is accepted");

    assert_eq!(result.new_state.no_atual, goes_for("pos"));
    assert!(result.waiting.is_empty());
    assert_eq!(result.new_state.actors_who_acted, Vec::new());
    assert_eq!(kinds(&result)[0], RecordEventKind::ActionExecuted);
    assert!(kinds(&result).contains(&RecordEventKind::StepCompleted));
}

#[test]
fn auto_both_actors_arrive_same_target_in_any_order() {
    let ir = flow_two_actors();
    let estado = start(&ir).expect("the execution starts");

    let agent_first = execute_action(
        &ir,
        &estado,
        "agente_conclui",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("the agent action is accepted");
    assert_eq!(agent_first.waiting, vec![ActionActor::Attendant]);
    let after = execute_action(
        &ir,
        &agent_first.new_state,
        "atendente_valida",
        &without_fields(),
        ActionActor::Attendant,
        Some("k2"),
        &context(),
    )
    .expect("the attendant action is accepted");
    assert_eq!(after.new_state.no_atual, goes_for("pos"));

    let attendant_first = execute_action(
        &ir,
        &estado,
        "atendente_valida",
        &without_fields(),
        ActionActor::Attendant,
        Some("k1"),
        &context(),
    )
    .expect("the attendant action is accepted");
    assert_eq!(attendant_first.waiting, vec![ActionActor::Agent]);
    let after = execute_action(
        &ir,
        &attendant_first.new_state,
        "agente_conclui",
        &without_fields(),
        ActionActor::Agent,
        Some("k2"),
        &context(),
    )
    .expect("the agent action is accepted");
    assert_eq!(after.new_state.no_atual, goes_for("pos"));
}

#[test]
fn auto_actor_without_own_action_does_not_lock_step() {
    let ir = flow(
        "abertura",
        vec![
            step(
                "abertura",
                &[ActionActor::Agent, ActionActor::Attendant],
                Vec::new(),
                vec![action_for_step(
                    "relatar",
                    Some(ActionActor::Agent),
                    &[],
                    "agendamento",
                )],
            ),
            step(
                "agendamento",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("fechar", None, "Done", false)],
            ),
        ],
        Vec::new(),
    );
    let estado = start(&ir).expect("the execution starts");

    let result = execute_action(
        &ir,
        &estado,
        "relatar",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("the action is accepted");

    assert_eq!(result.new_state.no_atual, goes_for("agendamento"));
    assert!(result.waiting.is_empty());
}

#[test]
fn auto_action_leading_to_end_is_decisive_with_other_actor_pending() {
    let ir = flow(
        "orcamento",
        vec![
            step(
                "orcamento",
                &[ActionActor::Agent, ActionActor::Attendant],
                Vec::new(),
                vec![
                    action_for_end("cancelar", Some(ActionActor::Agent), "Cancelado", false),
                    action_for_step("aprovar", Some(ActionActor::Attendant), &[], "fechamento"),
                ],
            ),
            step(
                "fechamento",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("fechar", None, "Done", false)],
            ),
        ],
        Vec::new(),
    );
    let estado = start(&ir).expect("the execution starts");

    let result = execute_action(
        &ir,
        &estado,
        "cancelar",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("the action is accepted");

    assert_eq!(result.new_state.status, ExecutionStatus::Completed);
    assert_eq!(result.new_state.result.as_deref(), Some("Cancelado"));
    assert_eq!(
        kinds(&result).last(),
        Some(&RecordEventKind::ExecutionCompleted)
    );
    assert!(result.waiting.is_empty());
}

#[test]
fn action_restricted_attendant_refused_for_agent() {
    let ir = flow(
        "validacao",
        vec![
            step(
                "validacao",
                &[ActionActor::Agent, ActionActor::Attendant],
                Vec::new(),
                vec![
                    action_for_step("validar", Some(ActionActor::Attendant), &[], "pos"),
                    action_for_end("encerrar", None, "Done", false),
                ],
            ),
            step(
                "pos",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("fechar", None, "Done", false)],
            ),
        ],
        Vec::new(),
    );
    let estado = start(&ir).expect("the execution starts");

    let error = execute_action(
        &ir,
        &estado,
        "validar",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect_err("the agent does not execute an attendant action");

    assert_eq!(error.api_code(), "invalid_action");
    assert!(
        error
            .to_string()
            .contains("restricted to actor `atendente`"),
        "{error}"
    );
}

#[test]
fn actor_outside_actors_step_and_refused() {
    let ir = flow(
        "atendimento_humano",
        vec![step(
            "atendimento_humano",
            &[ActionActor::Attendant],
            Vec::new(),
            vec![action_for_end("encerrar", None, "Done", false)],
        )],
        Vec::new(),
    );
    let estado = start(&ir).expect("the execution starts");

    let error = execute_action(
        &ir,
        &estado,
        "encerrar",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect_err("the agent does not act in this step");

    assert_eq!(error.api_code(), "invalid_action");
    assert!(
        error
            .to_string()
            .contains("does not act in step `atendimento_humano`"),
        "{error}"
    );
}

#[test]
fn missing_action_returns_valid_ones_and_changes_nothing() {
    let ir = flow(
        "orcamento",
        vec![
            step(
                "orcamento",
                &[ActionActor::Agent],
                Vec::new(),
                vec![
                    action_for_step("enviar_orcamento", None, &[], "fechamento"),
                    action_for_end("cancelar", None, "Cancelado", false),
                ],
            ),
            step(
                "fechamento",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("fechar", None, "Done", false)],
            ),
        ],
        Vec::new(),
    );
    let estado = start(&ir).expect("the execution starts");

    let error = execute_action(
        &ir,
        &estado,
        "aprovar",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect_err("the action does not exist in the step");

    let message = error.to_string();
    assert_eq!(error.api_code(), "invalid_action");
    assert!(message.contains("`enviar_orcamento`"), "{message}");
    assert!(message.contains("`cancelar`"), "{message}");
    assert!(estado.data.is_empty());
    assert!(estado.keys.is_empty());
    assert_eq!(estado.no_atual, goes_for("orcamento"));
}

#[test]
fn closed_execution_does_not_accept_action() {
    let ir = flow(
        "coleta",
        vec![step(
            "coleta",
            &[ActionActor::Agent],
            Vec::new(),
            vec![
                action_for_end("concluir", None, "Done", false),
                action_for_step("voltar", None, &[], "coleta"),
            ],
        )],
        Vec::new(),
    );
    let estado = start(&ir).expect("the execution starts");
    let finished = execute_action(
        &ir,
        &estado,
        "concluir",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("the action is accepted");
    assert_eq!(finished.new_state.status, ExecutionStatus::Completed);

    let error = execute_action(
        &ir,
        &finished.new_state,
        "voltar",
        &without_fields(),
        ActionActor::Agent,
        Some("k2"),
        &context(),
    )
    .expect_err("a finished execution does not accept an action");

    assert_eq!(error.api_code(), "invalid_action");
    assert!(
        error.to_string().contains("does not accept an action"),
        "{error}"
    );
}

#[test]
fn no_state_closing_pending() {
    let error = ExecutionStatus::from_text("closing_pending")
        .expect_err("`closing_pending` is not an execution situation in Harness");

    assert_eq!(error.api_code(), "validation_error");
    assert!(
        error
            .to_string()
            .contains("accepted: ativa, concluida, abandonada, falha"),
        "{error}"
    );
    for situacao in ["ativa", "concluida", "abandonada", "falha"] {
        assert!(
            ExecutionStatus::from_text(situacao).is_ok(),
            "`{situacao}` is a valid situation"
        );
    }
}

#[test]
fn conditional_with_operators_pop_atende_chooses_branch() {
    let evaluator = RuleEvaluator::without_functions();
    let execution = data(json!({
        "orcamento": {
            "kind": "hidraulica",
            "value": 800,
            "confirmou": true,
            "ativo": false,
            "servicos": "agua e gas",
            "a": 10,
            "b": 20,
        }
    }));

    let cases: Vec<(&str, Rule, bool)> = vec![
        (
            "`kind == \"hidraulica\"`",
            Rule::Equal {
                field: "orcamento.kind".to_owned(),
                value: "hidraulica".to_owned(),
            },
            true,
        ),
        (
            "`kind == \"eletrica\"`",
            Rule::Equal {
                field: "orcamento.kind".to_owned(),
                value: "eletrica".to_owned(),
            },
            false,
        ),
        (
            "`value > 500`",
            Rule::Greater {
                field: "orcamento.value".to_owned(),
                value: "500".to_owned(),
            },
            true,
        ),
        (
            "`value > 1000`",
            Rule::Greater {
                field: "orcamento.value".to_owned(),
                value: "1000".to_owned(),
            },
            false,
        ),
        (
            "`value >= 800`, assembled as `not_(less(...))`",
            Rule::Not {
                args: vec![Rule::Less {
                    field: "orcamento.value".to_owned(),
                    value: "800".to_owned(),
                }],
            },
            true,
        ),
        (
            "`confirmou == true`",
            Rule::Equal {
                field: "orcamento.confirmou".to_owned(),
                value: "sim".to_owned(),
            },
            true,
        ),
        (
            "`a > 5 and b > 15`",
            Rule::AllOf {
                args: vec![
                    Rule::Greater {
                        field: "orcamento.a".to_owned(),
                        value: "5".to_owned(),
                    },
                    Rule::Greater {
                        field: "orcamento.b".to_owned(),
                        value: "15".to_owned(),
                    },
                ],
            },
            true,
        ),
        (
            "`a > 15 and b > 5`",
            Rule::AllOf {
                args: vec![
                    Rule::Greater {
                        field: "orcamento.a".to_owned(),
                        value: "15".to_owned(),
                    },
                    Rule::Greater {
                        field: "orcamento.b".to_owned(),
                        value: "5".to_owned(),
                    },
                ],
            },
            false,
        ),
        (
            "`a > 15 or b > 15`",
            Rule::AnyOf {
                args: vec![
                    Rule::Greater {
                        field: "orcamento.a".to_owned(),
                        value: "15".to_owned(),
                    },
                    Rule::Greater {
                        field: "orcamento.b".to_owned(),
                        value: "15".to_owned(),
                    },
                ],
            },
            true,
        ),
        (
            "`not ativo`",
            Rule::Not {
                args: vec![Rule::Equal {
                    field: "orcamento.ativo".to_owned(),
                    value: "sim".to_owned(),
                }],
            },
            true,
        ),
        (
            "`\"agua\" in servicos`",
            Rule::Contains {
                field: "orcamento.servicos".to_owned(),
                value: "agua".to_owned(),
            },
            true,
        ),
        (
            "`\"eletrica\" in servicos`",
            Rule::Contains {
                field: "orcamento.servicos".to_owned(),
                value: "eletrica".to_owned(),
            },
            false,
        ),
    ];

    for (name, rule, expected_json) in cases {
        let obtained = evaluator
            .evaluate(&rule, &execution)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(obtained, expected_json, "{name}");
    }
}

#[test]
fn two_conditionals_chained_choose_step_final() {
    let ir = flow(
        "triagem",
        vec![
            step(
                "triagem",
                &[ActionActor::Agent],
                vec![
                    field_option("kind", &["hidraulica", "eletrica"]),
                    field("value", FieldKind::Number, true),
                ],
                vec![action(
                    "seguir",
                    None,
                    &["kind", "value"],
                    Destination::Decision {
                        id: "kind_define".to_owned(),
                    },
                )],
            ),
            step(
                "caro",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("fechar", None, "Caro", false)],
            ),
            step(
                "barato",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("fechar", None, "Barato", false)],
            ),
        ],
        vec![
            decision(
                "kind_define",
                Rule::Equal {
                    field: "triagem.kind".to_owned(),
                    value: "hidraulica".to_owned(),
                },
                Destination::Decision {
                    id: "value_define".to_owned(),
                },
                goes_for("barato"),
            ),
            decision(
                "value_define",
                Rule::Greater {
                    field: "triagem.value".to_owned(),
                    value: "500".to_owned(),
                },
                goes_for("caro"),
                goes_for("barato"),
            ),
        ],
    );
    let estado = start(&ir).expect("the execution starts");

    let result = execute_action(
        &ir,
        &estado,
        "seguir",
        &fields(json!({ "kind": "hidraulica", "value": 800 })),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("the action is accepted");

    assert_eq!(result.new_state.no_atual, goes_for("caro"));
    let resolvidas: Vec<&poph_flows::engine::Evento> = result
        .events
        .iter()
        .filter(|evento| evento.kind == RecordEventKind::DecisionResolved)
        .collect();
    assert_eq!(resolvidas.len(), 2, "two decisions in a single passage");
    assert_eq!(resolvidas[0].payload["decisao"], json!("kind_define"));
    assert_eq!(resolvidas[1].payload["decisao"], json!("value_define"));
}

const SCRIPT_WITH_DEF: &str = r#"
flow(
    id = "teste_paridade_def",
    name = "Def parity test",
    start = "triagem",
    trigger = trigger(
        when = "the client reports a problem",
        not_when = "the client wants to talk to a person",
        examples = ["the shower stopped"],
    ),
)

step(
    id = "triagem",
    name = "Triage",
    fields = [field("relato", "Report", required = True)],
    actions = [action("seguir", "Follow", requires = ["relato"], goes_to = end("pronto"))],
)

end("pronto", result = "Recorded")

def grave(dados):
    resumo = dados.get("triagem", {}).get("relato", "").lower()
    return "parou" in resumo
"#;

#[test]
fn conditional_with_def_chooses_branch() {
    let evaluator = RuleEvaluator::new(SCRIPT_WITH_DEF).expect("o script de apoio carrega");
    let ir = flow(
        "triagem",
        vec![
            step(
                "triagem",
                &[ActionActor::Agent],
                vec![field("relato", FieldKind::Text, true)],
                vec![action(
                    "seguir",
                    None,
                    &["relato"],
                    Destination::Decision {
                        id: "grave_ou_simples".to_owned(),
                    },
                )],
            ),
            step(
                "grave",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("fechar", None, "Grave", false)],
            ),
            step(
                "simples",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("fechar", None, "Simples", false)],
            ),
        ],
        vec![decision(
            "grave_ou_simples",
            Rule::Function {
                name: "grave".to_owned(),
            },
            goes_for("grave"),
            goes_for("simples"),
        )],
    );
    let context = Context::new(&evaluator);
    let estado = start(&ir).expect("the execution starts");

    let case_severe = execute_action(
        &ir,
        &estado,
        "seguir",
        &fields(json!({ "relato": "O chuveiro parou de esquentar" })),
        ActionActor::Agent,
        Some("k1"),
        &context,
    )
    .expect("the action is accepted");
    assert_eq!(case_severe.new_state.no_atual, goes_for("grave"));

    let case_simple = execute_action(
        &ir,
        &estado,
        "seguir",
        &fields(json!({ "relato": "Quero trocar a torneira da pia" })),
        ActionActor::Agent,
        Some("k2"),
        &context,
    )
    .expect("the action is accepted");
    assert_eq!(case_simple.new_state.no_atual, goes_for("simples"));
}

#[test]
fn conditional_to_missing_step_fails_closed() {
    let ir = flow(
        "triagem",
        vec![step(
            "triagem",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action(
                "seguir",
                None,
                &[],
                Destination::Decision {
                    id: "bifurcar".to_owned(),
                },
            )],
        )],
        vec![decision(
            "bifurcar",
            Rule::Empty {
                field: "triagem.nada".to_owned(),
            },
            goes_for("fantasma"),
            goes_for("triagem"),
        )],
    );
    let estado = start(&ir).expect("the execution starts");

    let error = execute_action(
        &ir,
        &estado,
        "seguir",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect_err("a missing destination is an IR divergence");

    assert_eq!(error.api_code(), "ir_divergent");
    assert!(error.to_string().contains("`fantasma`"), "{error}");
}

#[test]
fn field_required_missing_returns_list() {
    let ir = flow(
        "abertura",
        vec![
            step(
                "abertura",
                &[ActionActor::Agent],
                vec![
                    field("value", FieldKind::Number, true),
                    field("description", FieldKind::Text, true),
                ],
                vec![action_for_step(
                    "enviar_orcamento",
                    None,
                    &["value", "description"],
                    "fechamento",
                )],
            ),
            step(
                "fechamento",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("fechar", None, "Done", false)],
            ),
        ],
        Vec::new(),
    );
    let estado = start(&ir).expect("the execution starts");

    let error = execute_action(
        &ir,
        &estado,
        "enviar_orcamento",
        &fields(json!({ "value": 1000.0 })),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect_err("the required field is missing");

    assert_eq!(error.api_code(), "invalid_fields");
    let message = error.to_string();
    assert!(message.contains("`description`"), "{message}");
    assert!(message.contains("has not been filled yet"), "{message}");
}

#[test]
fn field_text_refusal_number() {
    let ir = flow(
        "abertura",
        vec![step(
            "abertura",
            &[ActionActor::Agent],
            vec![field("relato", FieldKind::Text, true)],
            vec![action_for_end("registrar", None, "Done", false)],
        )],
        Vec::new(),
    );
    let estado = start(&ir).expect("the execution starts");

    let accepted = execute_action(
        &ir,
        &estado,
        "registrar",
        &fields(json!({ "relato": "  text curto  " })),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("text is accepted");
    assert_eq!(
        accepted.new_state.data["abertura"]["relato"],
        json!("text curto"),
        "the text is recorded without the leading and trailing spaces"
    );

    let error = execute_action(
        &ir,
        &estado,
        "registrar",
        &fields(json!({ "relato": 42 })),
        ActionActor::Agent,
        Some("k2"),
        &context(),
    )
    .expect_err("a number is not text");

    assert_eq!(error.api_code(), "invalid_fields");
    assert!(error.to_string().contains("expected text"), "{error}");
}

#[test]
fn field_number_refusal_text() {
    let ir = flow(
        "orcamento",
        vec![step(
            "orcamento",
            &[ActionActor::Agent],
            vec![field("value", FieldKind::Number, true)],
            vec![action_for_end("enviar", None, "Enviado", false)],
        )],
        Vec::new(),
    );
    let estado = start(&ir).expect("the execution starts");

    let accepted = execute_action(
        &ir,
        &estado,
        "enviar",
        &fields(json!({ "value": 1000.0 })),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("a number is accepted");
    assert_eq!(accepted.new_state.data["orcamento"]["value"], json!(1000.0));

    let error = execute_action(
        &ir,
        &estado,
        "enviar",
        &fields(json!({ "value": "mil" })),
        ActionActor::Agent,
        Some("k2"),
        &context(),
    )
    .expect_err("text is not a number");

    assert_eq!(error.api_code(), "invalid_fields");
    assert!(error.to_string().contains("expected a number"), "{error}");
}

#[test]
fn field_option_refusal_value_outside_list() {
    let ir = flow(
        "triagem",
        vec![step(
            "triagem",
            &[ActionActor::Agent],
            vec![field_option("periodo", &["manha", "tarde"])],
            vec![action_for_end("agendar", None, "Agendado", false)],
        )],
        Vec::new(),
    );
    let estado = start(&ir).expect("the execution starts");

    let accepted = execute_action(
        &ir,
        &estado,
        "agendar",
        &fields(json!({ "periodo": "tarde" })),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("a declared option is accepted");
    assert_eq!(
        accepted.new_state.data["triagem"]["periodo"],
        json!("tarde")
    );

    let error = execute_action(
        &ir,
        &estado,
        "agendar",
        &fields(json!({ "periodo": "madrugada" })),
        ActionActor::Agent,
        Some("k2"),
        &context(),
    )
    .expect_err("a value outside the list is refused");

    assert_eq!(error.api_code(), "invalid_fields");
    let message = error.to_string();
    assert!(message.contains("expected one of the options"), "{message}");
    assert!(message.contains("manha"), "{message}");
    assert!(message.contains("tarde"), "{message}");
}

#[test]
fn date_field_accepts_iso_refuses_free_text() {
    let ir = flow(
        "agendamento",
        vec![step(
            "agendamento",
            &[ActionActor::Agent],
            vec![field("data_hora_visita", FieldKind::Data, true)],
            vec![action_for_end("confirmar", None, "Confirmado", false)],
        )],
        Vec::new(),
    );
    let estado = start(&ir).expect("the execution starts");

    let accepted = execute_action(
        &ir,
        &estado,
        "confirmar",
        &fields(json!({ "data_hora_visita": "2026-03-15T14:00:00" })),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("ISO date is accepted");
    assert_eq!(
        accepted.new_state.data["agendamento"]["data_hora_visita"],
        json!("2026-03-15T14:00:00")
    );

    let error = execute_action(
        &ir,
        &estado,
        "confirmar",
        &fields(json!({ "data_hora_visita": "tomorrow morning" })),
        ActionActor::Agent,
        Some("k2"),
        &context(),
    )
    .expect_err("free text is not a date");

    assert_eq!(error.api_code(), "invalid_fields");
    assert!(
        error.to_string().contains("expected an ISO 8601 date"),
        "{error}"
    );
}

#[test]
fn pop_atende_closed_became_end_that_concludes_execution() {
    let ir = flow(
        "fechamento",
        vec![step(
            "fechamento",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("concluir", None, "Service finished", false)],
        )],
        Vec::new(),
    );
    let estado = start(&ir).expect("the execution starts");

    let result = execute_action(
        &ir,
        &estado,
        "concluir",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("the action is accepted");

    assert_eq!(result.new_state.status, ExecutionStatus::Completed);
    assert_eq!(result.new_state.result.as_deref(), Some("Service finished"));
    assert_eq!(result.new_state.motivo, None);
    assert_eq!(
        kinds(&result),
        vec![
            RecordEventKind::ActionExecuted,
            RecordEventKind::StepCompleted,
            RecordEventKind::ExecutionCompleted
        ]
    );
}

#[test]
fn end_only_asks_for_closure_when_it_declares_that() {
    let ir = flow(
        "fechamento",
        vec![step(
            "fechamento",
            &[ActionActor::Agent],
            Vec::new(),
            vec![
                action_for_end("concluir", None, "Finished", false),
                action_for_end("close_all", None, "Encerrado", true),
            ],
        )],
        Vec::new(),
    );
    let estado = start(&ir).expect("the execution starts");

    let without_close = execute_action(
        &ir,
        &estado,
        "concluir",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("the action is accepted");
    assert_eq!(without_close.new_state.status, ExecutionStatus::Completed);
    assert!(
        !without_close.ends_service,
        "finishing the flow does not close the service"
    );

    let closing = execute_action(
        &ir,
        &estado,
        "close_all",
        &without_fields(),
        ActionActor::Agent,
        Some("k2"),
        &context(),
    )
    .expect("the action is accepted");
    assert_eq!(closing.new_state.status, ExecutionStatus::Completed);
    assert!(
        closing.ends_service,
        "the end that declares the closure asks the caller to close"
    );
}

#[test]
fn closure_is_declared_not_deduced_from_step_name() {
    let mut closed = step(
        "encerrado",
        &[ActionActor::Agent],
        Vec::new(),
        vec![
            action_for_step("reabrir", None, &[], "abertura"),
            action_for_end("concluir", None, "Finished", false),
        ],
    );
    closed.name = "Encerrado".to_owned();
    let ir = flow(
        "abertura",
        vec![
            step(
                "abertura",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_step("seguir", None, &[], "encerrado")],
            ),
            closed,
        ],
        Vec::new(),
    );
    let estado = start(&ir).expect("the execution starts");

    let result = execute_action(
        &ir,
        &estado,
        "seguir",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context(),
    )
    .expect("the action is accepted");

    assert_eq!(result.new_state.no_atual, goes_for("encerrado"));
    assert_eq!(
        result.new_state.status,
        ExecutionStatus::Active,
        "arriving at a step called `Closed` closes nothing"
    );
    assert!(!result.ends_service);
}

#[test]
fn there_are_only_two_action_actors() {
    for accepted in ["agente", "atendente"] {
        assert!(
            ActionActor::from_text(accepted).is_ok(),
            "`{accepted}` is an action actor"
        );
    }
    for refused in [
        "client", "client", "provider", "operator", "system", "sistema",
    ] {
        let error = ActionActor::from_text(refused)
            .expect_err("a POP Atende actor that Harness does not have");
        assert_eq!(error.api_code(), "validation_error");
        assert!(
            error.to_string().contains("accepted: agente, atendente"),
            "`{refused}`: {error}"
        );
    }
}

#[test]
fn notification_and_forwarding_come_as_action_effect() {
    let mut notify = action_for_end("concluir", None, "Finished", false);
    notify.effects = vec![
        Effect::NotifyWhatsApp {
            to: "5521999990000".to_owned(),
            message: "The service for client {client.peer} was finished".to_owned(),
        },
        Effect::Forward {
            department: "financeiro".to_owned(),
        },
    ];
    let ir = flow(
        "coleta",
        vec![step(
            "coleta",
            &[ActionActor::Agent],
            Vec::new(),
            vec![notify],
        )],
        Vec::new(),
    );
    let evaluator = RuleEvaluator::without_functions();
    let context = Context::new(&evaluator).with_client("cli_ficticio");
    let estado = start(&ir).expect("the execution starts");

    let result = execute_action(
        &ir,
        &estado,
        "concluir",
        &without_fields(),
        ActionActor::Agent,
        Some("k1"),
        &context,
    )
    .expect("the action is accepted");

    assert_eq!(result.effects.len(), 2);
    assert_eq!(result.effects[0].key, "acao:coleta.concluir/0");
    assert_eq!(result.effects[0].kind(), "notify_whatsapp");
    assert_eq!(
        result.effects[0].effect,
        Effect::NotifyWhatsApp {
            to: "5521999990000".to_owned(),
            message: "The service for client cli_ficticio was finished".to_owned(),
        }
    );
    assert_eq!(result.effects[1].key, "acao:coleta.concluir/1");
    assert_eq!(result.effects[1].kind(), "forward");
    assert_eq!(
        result.effects[1].effect,
        Effect::Forward {
            department: "financeiro".to_owned(),
        }
    );
    let created = kinds(&result)
        .into_iter()
        .filter(|kind| *kind == RecordEventKind::EffectCreated)
        .count();
    assert_eq!(created, 2);
}

#[test]
fn step_entry_message_comes_out_when_execution_starts() {
    let ir = flow(
        "abertura",
        vec![
            step_with_entry(
                "abertura",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("fechar", None, "Done", false)],
                vec![Effect::MessageToCustomer {
                    text: "Hello, {client.peer}! I will be with you shortly.".to_owned(),
                }],
            ),
            step(
                "fechamento",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_end("fechar", None, "Done", false)],
            ),
        ],
        Vec::new(),
    );
    let evaluator = RuleEvaluator::without_functions();
    let context = Context::new(&evaluator).with_client("cli_ficticio");
    let estado = start(&ir).expect("the execution starts");

    let effects = entry_effects(&ir, "abertura", &estado.data, &context).expect("a step existe");

    assert_eq!(effects.len(), 1);
    assert_eq!(effects[0].key, "step:abertura/0");
    assert_eq!(
        effects[0].effect,
        Effect::MessageToCustomer {
            text: "Hello, cli_ficticio! I will be with you shortly.".to_owned(),
        }
    );
}

#[test]
fn missing_variable_in_text_renders_empty() {
    let ir = flow(
        "triagem",
        vec![step_with_entry(
            "triagem",
            &[ActionActor::Agent],
            Vec::new(),
            vec![action_for_end("fechar", None, "Done", false)],
            vec![
                Effect::MessageToCustomer {
                    text: "Address recorded: {triagem.cep}.".to_owned(),
                },
                Effect::MessageToCustomer {
                    text: "Unmatched key: {triagem.cep".to_owned(),
                },
            ],
        )],
        Vec::new(),
    );
    let evaluator = RuleEvaluator::without_functions();
    let context = Context::new(&evaluator);
    let estado = start(&ir).expect("the execution starts");

    let effects = entry_effects(&ir, "triagem", &estado.data, &context).expect("a step existe");

    assert_eq!(
        effects[0].effect,
        Effect::MessageToCustomer {
            text: "Address recorded: .".to_owned(),
        },
        "the variable that does not exist comes out empty, without breaking the text"
    );
    assert_eq!(
        effects[1].effect,
        Effect::MessageToCustomer {
            text: "Unmatched key: {triagem.cep".to_owned(),
        },
        "`{{` without a closing is author text, not a variable"
    );
}

#[test]
fn start_is_declared_in_flow_not_marked_on_step() {
    let ir = flow(
        "meio",
        vec![
            step(
                "primeira_nao_e_a_de_entrada",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_step("ir", None, &[], "meio")],
            ),
            step(
                "meio",
                &[ActionActor::Agent],
                Vec::new(),
                vec![action_for_step(
                    "ir",
                    None,
                    &[],
                    "primeira_nao_e_a_de_entrada",
                )],
            ),
        ],
        Vec::new(),
    );

    let estado = start(&ir).expect("the execution starts");

    assert_eq!(estado.no_atual, goes_for("meio"));
    assert_eq!(estado.status, ExecutionStatus::Active);
    assert!(estado.data.is_empty());
    assert!(estado.actors_who_acted.is_empty());
}
