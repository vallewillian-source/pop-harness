use std::collections::BTreeMap;
use std::sync::Arc;

use poph_jev::{
    DecisionOrigin, FakeJev, G1_CONTINUE, G3_BASE, G9, G9_NONE, Gate, GateEvaluator, GateOverrides,
    IdGate, JevEngine, JevFlow, JevMessage, JevResponse, JevState, MAX_RELEASED_FLOWS,
    MAX_TRIGGER_CHARS, Thresholds, flow_policy, read_dataset,
};
use poph_types::JevGates;

fn fluxo(id: &str, nome: &str) -> JevFlow {
    JevFlow {
        id: id.to_owned(),
        nome: nome.to_owned(),
        when: format!("The customer wants {nome}."),
        not_when: "Only asking about something else.".to_owned(),
        examples: vec![format!("I want to {nome}"), format!("can I {nome}?")],
    }
}

fn fluxos() -> Vec<JevFlow> {
    vec![
        fluxo("schedule_visit", "schedule a technical visit"),
        fluxo(
            "invoice_second_copy",
            "receive a second copy of the invoice",
        ),
        fluxo("open_ticket", "open a support ticket"),
    ]
}

fn estado() -> JevState {
    JevState::new("whatsapp")
        .with_messages([
            JevMessage::from_agent("Good afternoon! How can I help?"),
            JevMessage::from_customer("I want to schedule a technical visit at my house"),
        ])
        .with_released_flows(fluxos())
}

fn response(choice: &str, confidence_value: f64) -> JevResponse {
    let mut scores = BTreeMap::new();
    scores.insert(choice.to_owned(), 0.9);
    JevResponse {
        choice: Some(choice.to_owned()),
        probabilities: scores,
        confidence: confidence_value,
        ..JevResponse::default()
    }
}

fn gates(g1: bool, g3: bool, g9: bool) -> JevGates {
    JevGates {
        g1,
        g3,
        g9,
        ..JevGates::default()
    }
}

#[test]
fn question_has_flow_ids_and_none_with_trigger_rubric() {
    let gate = G9;
    assert_eq!(gate.id(), IdGate::G9);
    assert_eq!(gate.id().question_id(), "g9_iniciar_fluxo");

    let question = gate.question(&estado());
    let options: Vec<&str> = question.rubric.keys().map(String::as_str).collect();
    assert_eq!(
        options,
        vec![
            "invoice_second_copy",
            "nenhum",
            "open_ticket",
            "schedule_visit"
        ],
        "the flow ids + nenhum, in stable order"
    );

    let criterion = &question.rubric["schedule_visit"];
    assert!(criterion.contains("When to use:"), "{criterion}");
    assert!(criterion.contains("Not to use when:"), "{criterion}");
    assert!(
        criterion.contains("Customer speech examples:"),
        "{criterion}"
    );
    assert!(
        criterion.contains("\"I want to schedule a technical visit\""),
        "{criterion}"
    );
    assert!(
        question.instructions.contains("LAST message"),
        "the instruction says what to judge"
    );
}

#[test]
fn each_trigger_piece_is_cut_at_400_chars() {
    let long_text = "a".repeat(1000);
    let long_flow = JevFlow {
        id: "schedule_visit".to_owned(),
        nome: "Schedule visit".to_owned(),
        when: long_text.clone(),
        not_when: long_text.clone(),
        examples: vec![long_text.clone()],
    };
    let estado = JevState::new("cli")
        .with_messages([JevMessage::from_customer("I wanted to schedule")])
        .with_released_flows([long_flow]);

    let question = G9.question(&estado);
    let criterion = &question.rubric["schedule_visit"];
    for piece in criterion.split('\n') {
        let raw = piece.split_once(": ").map(|(_, part)| part).unwrap_or("");
        let value = raw.trim_matches('"');
        assert!(
            value.chars().count() <= MAX_TRIGGER_CHARS + 1,
            "uncut piece: {} characters",
            value.chars().count()
        );
    }
    assert_eq!(criterion.matches('…').count(), 3, "{criterion}");

    let stored = &estado.released_flows[0];
    assert_eq!(stored.when.chars().count(), MAX_TRIGGER_CHARS + 1);
    assert_eq!(stored.examples[0].chars().count(), MAX_TRIGGER_CHARS + 1);
}

#[test]
fn criterion_falls_back_to_name_when_trigger_is_empty() {
    let without_trigger = JevFlow {
        id: "open_ticket".to_owned(),
        nome: "Open ticket".to_owned(),
        when: String::new(),
        not_when: "  ".to_owned(),
        examples: Vec::new(),
    };
    let criterion = flow_policy(&without_trigger);
    assert_eq!(
        criterion,
        "The customer wants what the flow \"Open ticket\" does."
    );
}

#[test]
fn applies_only_with_released_flow_and_within_cap() {
    let gate = G9;

    assert!(gate.applies(&estado()), "three released flows: asks");
    assert_eq!(gate.warning(&estado()), None, "nothing to warn");

    let no_flow = JevState::new("whatsapp")
        .with_messages([JevMessage::from_customer("I wanted to book a visit")]);
    assert!(
        !gate.applies(&no_flow),
        "with no released flow the question does not exist"
    );
    assert_eq!(gate.warning(&no_flow), None, "absence of flow is normal");

    let no_customer_message = JevState::new("whatsapp")
        .with_messages([JevMessage::from_agent("Hello!")])
        .with_released_flows(fluxos());
    assert!(
        !gate.applies(&no_customer_message),
        "with no customer speech there is nothing to choose"
    );

    let at_cap: Vec<JevFlow> = (0..MAX_RELEASED_FLOWS)
        .map(|index| fluxo(&format!("flow_{index:02}"), "serve the customer"))
        .collect();
    let state_at_cap = JevState::new("cli")
        .with_messages([JevMessage::from_customer("I want service")])
        .with_released_flows(at_cap);
    assert!(gate.applies(&state_at_cap));
    assert_eq!(
        gate.question(&state_at_cap).rubric.len(),
        MAX_RELEASED_FLOWS + 1,
        "twenty flows + none"
    );
}

#[tokio::test]
async fn more_than_twenty_flows_makes_gate_inapplicable_with_warning() {
    let gate = G9;
    let extra: Vec<JevFlow> = (0..MAX_RELEASED_FLOWS + 1)
        .map(|index| fluxo(&format!("flow_{index:02}"), "serve the customer"))
        .collect();
    let estado = JevState::new("cli")
        .with_messages([JevMessage::from_customer("I want service")])
        .with_released_flows(extra);

    assert!(
        !gate.applies(&estado),
        "a truncated list would make the model choose among the leftovers"
    );
    let warning = gate.warning(&estado).expect("warns the operator");
    assert!(warning.contains("21"), "{warning}");
    assert!(
        warning.contains(&MAX_RELEASED_FLOWS.to_string()),
        "{warning}"
    );

    let jev = Arc::new(FakeJev::with_choices(BTreeMap::new()));
    let engine = JevEngine::new(jev.clone(), gates(false, false, true), "jev-latest");
    let resultado = engine.evaluate(estado, None).await;
    assert_eq!(jev.calls(), 0, "above the ceiling: no call");
    assert!(resultado.decision(IdGate::G9).is_none());
}

#[test]
fn reliable_choice_becomes_decision() {
    let gate = G9;
    let thresholds = gate.thresholds();
    assert_eq!(
        thresholds,
        Thresholds::new(0.7, 0.1),
        "confidence 0.7 and margin 0.1 in the PRD default"
    );

    let decisao = gate.interpret(
        &estado(),
        Some(&response("schedule_visit", 0.92)),
        thresholds,
    );
    assert_eq!(decisao.origin, DecisionOrigin::Jev);
    assert_eq!(decisao.choice.as_deref(), Some("schedule_visit"));
    assert!(decisao.is_reliable());
    assert_eq!(decisao.motivo, None);
}

#[test]
fn none_low_confidence_short_margin_and_invented_option_fall_back_with_reason() {
    let gate = G9;
    let thresholds = gate.thresholds();

    let none_decision = gate.interpret(&estado(), Some(&response(G9_NONE, 0.95)), thresholds);
    assert_eq!(none_decision.origin, DecisionOrigin::Fallback);
    assert_eq!(none_decision.choice, None, "nothing starts");
    assert!(
        none_decision
            .motivo
            .as_deref()
            .unwrap_or("")
            .contains("nenhum"),
        "{:?}",
        none_decision.motivo
    );

    let low = gate.interpret(
        &estado(),
        Some(&response("schedule_visit", 0.4)),
        thresholds,
    );
    assert_eq!(low.origin, DecisionOrigin::Fallback);
    assert_eq!(low.choice, None);
    assert!(
        low.motivo
            .as_deref()
            .unwrap_or("")
            .contains("confidence 0.40"),
        "{:?}",
        low.motivo
    );

    let mut tied = JevResponse {
        choice: Some("schedule_visit".to_owned()),
        confidence: 0.7,
        ..JevResponse::default()
    };
    tied.probabilities.insert("schedule_visit".to_owned(), 0.7);
    tied.probabilities.insert("open_ticket".to_owned(), 0.68);
    let margin = gate.interpret(&estado(), Some(&tied), thresholds);
    assert_eq!(margin.origin, DecisionOrigin::Fallback);
    assert!(
        margin.motivo.as_deref().unwrap_or("").contains("margin"),
        "{:?}",
        margin.motivo
    );

    let invented = gate.interpret(
        &estado(),
        Some(&response("cancel_everything", 0.99)),
        thresholds,
    );
    assert_eq!(invented.origin, DecisionOrigin::Fallback);
    assert_eq!(invented.choice, None);
    assert!(
        invented
            .motivo
            .as_deref()
            .unwrap_or("")
            .contains("outside the options"),
        "{:?}",
        invented.motivo
    );

    let missing = gate.interpret(&estado(), None, thresholds);
    assert_eq!(missing.origin, DecisionOrigin::Fallback);
    assert_eq!(
        missing.motivo.as_deref(),
        Some("no response from the Jev"),
        "fallback reason filled"
    );
}

#[tokio::test]
async fn three_gates_with_flow_make_one_request_only() {
    let jev = Arc::new(FakeJev::with_choices(BTreeMap::from([
        ("g1_transferir".to_owned(), G1_CONTINUE.to_owned()),
        ("g3_precisa".to_owned(), G3_BASE.to_owned()),
        ("g9_iniciar_fluxo".to_owned(), "schedule_visit".to_owned()),
    ])));
    let engine = JevEngine::new(jev.clone(), gates(true, true, true), "jev-latest");

    let estado = JevState::new("whatsapp")
        .with_messages([
            JevMessage::from_customer("hi, good afternoon"),
            JevMessage::from_agent("Good afternoon! How can I help?"),
            JevMessage::from_customer("I want to schedule a technical visit"),
        ])
        .with_handoff(vec!["customer asks for a second copy".to_owned()], true)
        .with_capabilities(true, true)
        .with_released_flows(fluxos());

    let resultado = engine.evaluate(estado, None).await;

    assert_eq!(jev.calls(), 1, "the batch is a single request");
    let request = &jev.requests()[0];
    assert_eq!(request.questions.len(), 3);
    assert!(request.questions.contains_key("g9_iniciar_fluxo"));
    assert_eq!(
        request.estado["fluxos"]["liberados"][0]["id"],
        "schedule_visit"
    );
    assert!(
        request.questions["g9_iniciar_fluxo"].rubric["invoice_second_copy"]
            .contains("When to use:")
    );
    assert_eq!(
        resultado.reliable_choice(IdGate::G9),
        Some("schedule_visit")
    );
}

#[tokio::test]
async fn gate_without_released_flow_is_not_asked() {
    let jev = Arc::new(FakeJev::with_choices(BTreeMap::from([(
        "g9_iniciar_fluxo".to_owned(),
        "schedule_visit".to_owned(),
    )])));
    let engine = JevEngine::new(jev.clone(), gates(false, false, true), "jev-latest");

    let estado = JevState::new("whatsapp")
        .with_messages([JevMessage::from_customer("I wanted to book a visit")]);
    let resultado = engine.evaluate(estado, None).await;

    assert_eq!(jev.calls(), 0, "with no released flow it costs no call");
    assert!(resultado.decision(IdGate::G9).is_none());
}

#[tokio::test]
async fn agent_flag_and_global_govern_the_question() {
    let jev = Arc::new(FakeJev::with_choices(BTreeMap::from([(
        "g9_iniciar_fluxo".to_owned(),
        "schedule_visit".to_owned(),
    )])));

    let engine = JevEngine::new(jev.clone(), gates(false, false, true), "jev-latest");
    let disabled = GateOverrides::from_json(r#"{"gates": {"g9": false}}"#).expect("valid override");
    assert!(!engine.effective_gates(Some(disabled)).g9);
    let resultado = engine.evaluate(estado(), Some(disabled)).await;
    assert_eq!(jev.calls(), 0, "the agent flag turns G9 off");
    assert!(resultado.decision(IdGate::G9).is_none());

    let engine = JevEngine::new(jev.clone(), gates(false, false, false), "jev-latest");
    let enabled = GateOverrides::from_json(r#"{"g9": true}"#).expect("valid override");
    assert!(engine.effective_gates(Some(enabled)).g9);
    let resultado = engine.evaluate(estado(), Some(enabled)).await;
    assert_eq!(jev.calls(), 1);
    assert_eq!(
        resultado.reliable_choice(IdGate::G9),
        Some("schedule_visit")
    );

    let only = GateOverrides::only(IdGate::G9);
    assert_eq!(only.g9, Some(true));
    assert_eq!(only.g8, Some(false));
}

#[test]
fn state_carries_flows_only_when_present_and_changes_hash() {
    let no_flow = JevState::new("cli").with_messages([JevMessage::from_customer("hi")]);
    assert!(
        no_flow.to_json().get("fluxos").is_none(),
        "without a flow the state of the other gates does not change shape"
    );

    let with_flow = no_flow.clone().with_released_flows(fluxos());
    let json = with_flow.to_json();
    assert_eq!(json["fluxos"]["liberados"].as_array().unwrap().len(), 3);
    assert_eq!(json["fluxos"]["liberados"][1]["id"], "invoice_second_copy");
    assert_ne!(
        no_flow.hash(),
        with_flow.hash(),
        "the cache separates the two"
    );
}

#[test]
fn flow_examples_are_capped_in_state() {
    let many = JevFlow {
        id: "schedule_visit".to_owned(),
        nome: "Schedule visit".to_owned(),
        when: "The customer wants to schedule.".to_owned(),
        not_when: String::new(),
        examples: (0..20).map(|index| format!("example {index}")).collect(),
    };
    let estado = JevState::new("cli")
        .with_messages([JevMessage::from_customer("I wanted to schedule")])
        .with_released_flows([many]);
    assert_eq!(estado.released_flows[0].examples.len(), 5);
}

#[test]
fn g9_labeled_set_serves_measurement() {
    let dataset_path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/jev/g9.jsonl");
    let cases = read_dataset(&dataset_path).expect("reads tests/jev/g9.jsonl");

    assert!(
        cases.len() >= 40,
        "the set needs at least 40 cases, it has {}",
        cases.len()
    );

    for (index, case) in cases.iter().enumerate() {
        let case_number = index + 1;
        assert!(
            G9.applies(&case.estado),
            "case {case_number}: G9 must apply for the measurement to be valid"
        );
        let ids: Vec<&str> = case
            .estado
            .released_flows
            .iter()
            .map(|fluxo| fluxo.id.as_str())
            .collect();
        assert!(
            case.expected == G9_NONE || ids.contains(&case.expected.as_str()),
            "case {case_number}: expected `{}` is not a flow of the case nor `nenhum`",
            case.expected
        );
        assert!(
            case.category.is_some() && case.rationale.is_some(),
            "case {case_number}: missing category or rationale"
        );
    }

    let positives = cases.iter().filter(|case| case.expected != G9_NONE).count();
    let negatives = cases.len() - positives;
    assert!(
        positives >= 15 && negatives >= 15,
        "the set needs positives and negatives: {positives} × {negatives}"
    );
}
