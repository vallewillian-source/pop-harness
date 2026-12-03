use std::collections::BTreeMap;
use std::sync::Arc;

use poph_jev::{
    DecisionOrigin, FakeJev, G5, G5_NONE, Gate, GateEvaluator, IdGate, JevEngine, JevMessage,
    JevResponse, JevState, ProductCandidate, eval::gate_override,
};
use poph_types::JevGates;

fn candidate(id: &str, nome: &str, detail: &str) -> ProductCandidate {
    ProductCandidate {
        id: id.to_owned(),
        nome: nome.to_owned(),
        detail: detail.to_owned(),
    }
}

fn candidates() -> Vec<ProductCandidate> {
    vec![
        candidate(
            "p-cockroaches",
            "Cockroach pest control",
            "category: Pests; price: R$ 180.00",
        ),
        candidate(
            "p-termites",
            "Termite pest control",
            "category: Pests; price: R$ 350.00",
        ),
        candidate(
            "p-rodents",
            "Rodent control",
            "category: Pests; price: R$ 220.00",
        ),
    ]
}

fn estado(texto: &str, candidate_list: Vec<ProductCandidate>) -> JevState {
    JevState::new("whatsapp")
        .with_messages(vec![JevMessage::from_customer(texto)])
        .with_capabilities(true, true)
        .with_product_candidates(candidate_list)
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
fn question_has_one_option_per_candidate_and_none() {
    let question = G5.question(&estado(
        "how much does it cost to kill cockroaches?",
        candidates(),
    ));
    assert_eq!(question.tipo, poph_jev::QuestionType::Choice);
    assert!(!question.instructions.is_empty());
    let options: Vec<&String> = question.rubric.keys().collect();
    assert_eq!(
        options,
        vec!["nenhum", "p-cockroaches", "p-rodents", "p-termites"]
    );
    let criterion = &question.rubric["p-cockroaches"];
    assert!(criterion.contains("Cockroach pest control"), "{criterion}");
    assert!(criterion.contains("R$ 180.00"), "{criterion}");
}

#[test]
fn gate_does_not_apply_without_candidate() {
    assert!(!G5.applies(&estado("how much does it cost?", Vec::new())));
    assert!(G5.applies(&estado("how much does it cost?", candidates())));
}

#[test]
fn candidate_id_becomes_reliable_decision() {
    let estado = estado("how much does it cost to kill cockroaches?", candidates());
    let decisao = G5.interpret(
        &estado,
        Some(&response("p-cockroaches", 0.92)),
        G5.thresholds(),
    );
    assert_eq!(decisao.choice.as_deref(), Some("p-cockroaches"));
    assert_eq!(decisao.origin, DecisionOrigin::Jev);
    assert_eq!(decisao.motivo, None);
}

#[test]
fn id_outside_candidates_is_refused() {
    let estado = estado("how much does it cost to kill cockroaches?", candidates());
    let decisao = G5.interpret(
        &estado,
        Some(&response("p-product-that-does-not-exist", 1.0)),
        G5.thresholds(),
    );
    assert_eq!(decisao.origin, DecisionOrigin::Fallback);
    assert_eq!(decisao.choice, None);
    let motivo = decisao.motivo.unwrap_or_default();
    assert!(motivo.contains("outside the options"), "{motivo}");
}

#[test]
fn none_is_abstention_with_reason() {
    let estado = estado("what is the delivery time?", candidates());
    let decisao = G5.interpret(&estado, Some(&response(G5_NONE, 0.95)), G5.thresholds());
    assert_eq!(decisao.origin, DecisionOrigin::Fallback);
    assert_eq!(decisao.choice, None);
    let motivo = decisao.motivo.unwrap_or_default();
    assert!(
        motivo.contains("did not recognise the customer's product"),
        "{motivo}"
    );
}

#[test]
fn low_confidence_falls_back() {
    let estado = estado("how much does it cost to kill cockroaches?", candidates());
    let decisao = G5.interpret(
        &estado,
        Some(&response("p-cockroaches", 0.55)),
        G5.thresholds(),
    );
    assert_eq!(decisao.origin, DecisionOrigin::Fallback);
    assert_eq!(decisao.choice, None);
    let motivo = decisao.motivo.unwrap_or_default();
    assert!(motivo.contains("below the threshold"), "{motivo}");
}

#[test]
fn no_response_falls_back() {
    let estado = estado("how much does it cost?", candidates());
    let decisao = G5.interpret(&estado, None, G5.thresholds());
    assert_eq!(decisao.origin, DecisionOrigin::Fallback);
    assert_eq!(decisao.motivo.as_deref(), Some("no response from the Jev"));
}

#[tokio::test]
async fn g5_is_asked_outside_batch_only_with_candidates() {
    let mut choices: BTreeMap<String, String> = BTreeMap::new();
    choices.insert("g5_produto".to_owned(), "p-cockroaches".to_owned());
    let jev = Arc::new(FakeJev::with_choices(choices));
    let globals = JevGates {
        g5: true,
        ..JevGates::default()
    };
    let transport: Arc<dyn poph_jev::JevTransport> = jev.clone();
    let evaluator = JevEngine::new(transport, globals, "jev-latest");

    let no_candidates = JevState::new("whatsapp")
        .with_messages(vec![JevMessage::from_customer("hi")])
        .with_capabilities(true, true);
    let batch = evaluator.evaluate(no_candidates, None).await;
    assert!(batch.decisions.is_empty(), "{:?}", batch.decisions);
    assert!(jev.requests().is_empty(), "no request to the Jev");

    let candidate_state = estado("I want pest control for cockroaches", candidates());
    let resultado = evaluator
        .evaluate(candidate_state, Some(gate_override(IdGate::G5)))
        .await;
    let requests = jev.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0]
            .questions
            .keys()
            .cloned()
            .collect::<Vec<String>>(),
        vec!["g5_produto".to_owned()]
    );
    assert_eq!(resultado.reliable_choice(IdGate::G5), Some("p-cockroaches"));
}

#[test]
fn invented_id_from_transport_falls_back() {
    let estado = estado("I want pest control", candidates());
    let decisao = G5.interpret(
        &estado,
        Some(&response("p-from-another-org", 0.99)),
        G5.thresholds(),
    );
    assert_eq!(decisao.origin, DecisionOrigin::Fallback);
    assert!(decisao.choice.is_none());
}
