use std::collections::BTreeMap;
use std::sync::Arc;

use poph_jev::{
    DecisionOrigin, FakeJev, G6, G6_APPROVED, G6_REVIEW, G6_REVIEW_LONG, G6_REVIEW_PRICE,
    G6_REVIEW_SCOPE, G6_REVIEW_TONE, G6_REVIEW_TRANSFER, Gate, GateEvaluator, IdGate, JevEngine,
    JevMessage, JevResponse, JevState, QuestionType, eval::gate_override, g6_guidance,
    g6_needs_review,
};
use poph_types::JevGates;

fn state(candidate: &str) -> JevState {
    JevState::new("whatsapp")
        .with_messages(vec![
            JevMessage::from_agent("What is your question?"),
            JevMessage::from_customer("how much does it cost to treat cockroaches?"),
        ])
        .with_capabilities(true, true)
        .with_candidate_response(candidate)
}

fn response(choice: &str, confidence_value: f64) -> JevResponse {
    let mut item = JevResponse {
        choice: Some(choice.to_owned()),
        confidence: confidence_value,
        ..JevResponse::default()
    };
    item.probabilities
        .insert(choice.to_owned(), confidence_value);
    item
}

#[test]
fn question_has_approved_and_five_reasons() {
    let question = G6.question(&state("It costs R$ 180.00."));
    assert_eq!(question.tipo, QuestionType::Choice);
    assert!(!question.instructions.is_empty());
    let options: Vec<&String> = question.rubric.keys().collect();
    assert_eq!(
        options,
        vec![
            "aprovada",
            "revisar_escopo",
            "revisar_longa",
            "revisar_preco",
            "revisar_tom",
            "revisar_transferencia",
        ]
    );
}

#[test]
fn gate_does_not_apply_without_candidate_under_review() {
    let no_candidate = JevState::new("whatsapp")
        .with_messages(vec![JevMessage::from_customer("hi")])
        .with_capabilities(true, true);
    assert!(!G6.applies(&no_candidate));
    assert!(G6.applies(&state("It costs R$ 180.00.")));
}

#[test]
fn candidate_under_review_is_truncated() {
    let long_text = "a".repeat(poph_jev::MAX_CANDIDATE_RESPONSE_CHARS + 50);
    let state = JevState::new("whatsapp").with_candidate_response(long_text);
    let text = state.candidate_response.unwrap_or_default();
    assert_eq!(
        text.chars().count(),
        poph_jev::MAX_CANDIDATE_RESPONSE_CHARS + 1
    );
    assert!(text.ends_with('…'));
}

#[test]
fn approved_is_reliable_decision() {
    let decision = G6.interpret(
        &state("It costs R$ 180.00 per visit."),
        Some(&response(G6_APPROVED, 0.93)),
        G6.thresholds(),
    );
    assert_eq!(decision.origin, DecisionOrigin::Jev);
    assert_eq!(decision.choice.as_deref(), Some(G6_APPROVED));
    assert_eq!(decision.reason, None);
}

#[test]
fn each_review_reason_is_reliable_decision_with_guidance() {
    for reason in G6_REVIEW {
        let decision = G6.interpret(
            &state("Tomorrow we will send someone."),
            Some(&response(reason, 0.88)),
            G6.thresholds(),
        );
        assert_eq!(decision.origin, DecisionOrigin::Jev, "{reason}");
        assert_eq!(decision.choice.as_deref(), Some(reason));
        assert!(g6_needs_review(reason));
        let guidance = g6_guidance(reason);
        assert!(
            guidance.starts_with("Review the previous answer"),
            "{reason}"
        );
    }
    assert!(!g6_needs_review(G6_APPROVED));
}

#[test]
fn low_confidence_approves() {
    let decision = G6.interpret(
        &state("It costs R$ 180.00."),
        Some(&response(G6_REVIEW_PRICE, 0.45)),
        G6.thresholds(),
    );
    assert_eq!(decision.origin, DecisionOrigin::Fallback);
    assert_eq!(decision.choice.as_deref(), Some(G6_APPROVED));
    let reason = decision.reason.unwrap_or_default();
    assert!(reason.contains("below the threshold"), "{reason}");
}

#[test]
fn option_outside_contract_approves() {
    let decision = G6.interpret(
        &state("It costs R$ 180.00."),
        Some(&response("rewrite_everything", 1.0)),
        G6.thresholds(),
    );
    assert_eq!(decision.origin, DecisionOrigin::Fallback);
    assert_eq!(decision.choice.as_deref(), Some(G6_APPROVED));
    let reason = decision.reason.unwrap_or_default();
    assert!(reason.contains("outside the options"), "{reason}");
}

#[test]
fn missing_jev_response_approves() {
    let decision = G6.interpret(&state("It costs R$ 180.00."), None, G6.thresholds());
    assert_eq!(decision.origin, DecisionOrigin::Fallback);
    assert_eq!(decision.choice.as_deref(), Some(G6_APPROVED));
    assert_eq!(decision.reason.as_deref(), Some("no response from the Jev"));
}

#[tokio::test]
async fn g6_is_asked_outside_batch_only_with_candidate_under_review() {
    let mut choices: BTreeMap<String, String> = BTreeMap::new();
    choices.insert("g6_revisao".to_owned(), G6_REVIEW_PRICE.to_owned());
    let jev = Arc::new(FakeJev::with_choices(choices));
    let globals = JevGates {
        g6: true,
        ..JevGates::default()
    };
    let transport: Arc<dyn poph_jev::JevTransport> = jev.clone();
    let evaluator = JevEngine::new(transport, globals, "jev-latest");

    let no_candidate = JevState::new("whatsapp")
        .with_messages(vec![JevMessage::from_customer("how much does it cost?")])
        .with_capabilities(true, true);
    let batch = evaluator.evaluate(no_candidate, None).await;
    assert!(batch.decisions.is_empty(), "{:?}", batch.decisions);
    assert!(jev.requests().is_empty(), "no request to the Jev");

    let resultado = evaluator
        .evaluate(
            state("It costs R$ 180.00."),
            Some(gate_override(IdGate::G6)),
        )
        .await;
    let requests = jev.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0]
            .questions
            .keys()
            .cloned()
            .collect::<Vec<String>>(),
        vec!["g6_revisao".to_owned()]
    );
    assert_eq!(resultado.reliable_choice(IdGate::G6), Some(G6_REVIEW_PRICE));
    assert_eq!(
        requests[0].state["resposta_candidata"].as_str(),
        Some("It costs R$ 180.00.")
    );
}

#[test]
fn state_without_candidate_has_no_field() {
    let state = JevState::new("whatsapp").with_messages(vec![JevMessage::from_customer("hi")]);
    let json = state.to_json();
    assert!(json.get("resposta_candidata").is_none());
}

#[test]
fn guidance_is_distinct_per_reason() {
    let texts: Vec<&str> = [
        G6_REVIEW_PRICE,
        G6_REVIEW_TRANSFER,
        G6_REVIEW_SCOPE,
        G6_REVIEW_LONG,
        G6_REVIEW_TONE,
    ]
    .into_iter()
    .map(g6_guidance)
    .collect();
    let mut unique = texts.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), texts.len(), "{texts:?}");
}
