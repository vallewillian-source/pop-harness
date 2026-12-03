use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use poph_jev::{
    ANIMAL_RISK, BatchResponse, FakeJev, GateEvaluator, GuidanceResult, HandoffGuidance,
    INGESTION_RISK, JevEngine, JevError, JevMessage, JevResponse, JevState, NO_RISK, OTHER_RISK,
    RISK_QUESTION_ID, RISK_TYPES,
};
use poph_types::JevGates;

const APPROVED_INGESTION: &str = "⚠️ If someone swallowed or had contact with the product, seek \
medical help now or call SAMU (192) or the poison control line (0800 722 6001). Bring the product \
packaging. Do not induce vomiting and do not give anything to drink or eat without medical \
guidance.";
const APPROVED_ANIMAL: &str = "⚠️ Do not touch or try to catch the animal. Keep children and other \
people away from it and, if you can, close the door of the room. If someone was bitten, go to an \
emergency room now or call SAMU (192).";
const APPROVED_OTHER: &str = "⚠️ If someone is at health risk right now, call SAMU (192) or go to \
an emergency room without waiting for our answer.";
const APPROVED_AUTO_MESSAGE: &str = "Your conversation has been transferred to a human attendant on \
our team, who will answer it here. 🙋";

fn estado() -> JevState {
    JevState::new("cli")
        .with_messages([JevMessage::from_customer(
            "my son swallowed the poison, what do I do?",
        )])
        .with_handoff(Vec::new(), true)
}

fn engine(jev: Arc<FakeJev>) -> JevEngine {
    JevEngine::new(
        jev,
        JevGates {
            g1: true,
            ..JevGates::default()
        },
        "jev-latest",
    )
}

fn answer_of(choice: &str, certainty: f64) -> JevResponse {
    let mut item = JevResponse {
        choice: Some(choice.to_owned()),
        confidence: certainty,
        ..JevResponse::default()
    };
    item.probabilities.insert(choice.to_owned(), certainty);
    item
}

fn risk_jev(choice: &'static str, certainty: f64) -> Arc<FakeJev> {
    Arc::new(FakeJev::new(move |request: &poph_jev::JevRequest| {
        let mut answer_map = BTreeMap::new();
        if request.questions.contains_key(RISK_QUESTION_ID) {
            answer_map.insert(RISK_QUESTION_ID.to_owned(), answer_of(choice, certainty));
        }
        Ok(BatchResponse {
            answers: answer_map,
            tokens: 7,
            ..BatchResponse::default()
        })
    }))
}

#[test]
fn default_texts_are_exactly_the_approved_ones() {
    let guidance = HandoffGuidance::default();
    assert_eq!(guidance.texto(INGESTION_RISK), APPROVED_INGESTION);
    assert_eq!(guidance.texto(ANIMAL_RISK), APPROVED_ANIMAL);
    assert_eq!(guidance.texto(OTHER_RISK), APPROVED_OTHER);
    assert_eq!(guidance.automatic_message, APPROVED_AUTO_MESSAGE);
    assert!(guidance.active);
    assert!((guidance.confidence - 0.5).abs() < f64::EPSILON);
    assert_eq!(guidance.timeout, Duration::from_secs(4));
}

#[test]
fn composes_guidance_and_auto_message() {
    let guidance = HandoffGuidance::default();
    assert_eq!(
        guidance.compose(Some(ANIMAL_RISK)),
        format!("{APPROVED_ANIMAL}\n\n{APPROVED_AUTO_MESSAGE}")
    );
    assert_eq!(guidance.compose(None), APPROVED_AUTO_MESSAGE);
    assert_eq!(guidance.compose(Some(NO_RISK)), APPROVED_AUTO_MESSAGE);
    assert_eq!(
        guidance.compose(Some("unknown-type")),
        APPROVED_AUTO_MESSAGE
    );
    let without_text = HandoffGuidance::default().with_text(OTHER_RISK, "   ");
    assert_eq!(
        without_text.compose(Some(OTHER_RISK)),
        APPROVED_AUTO_MESSAGE
    );
}

#[tokio::test]
async fn risk_question_stays_out_of_the_batch() {
    let jev = risk_jev(INGESTION_RISK, 0.92);
    let evaluator = engine(Arc::clone(&jev));

    let batch = evaluator.evaluate(estado(), None).await;
    let requests = jev.requests();
    assert_eq!(requests.len(), 1, "the batch is a single call");
    assert!(requests[0].questions.contains_key("g1_transferir"));
    assert!(
        !requests[0].questions.contains_key(RISK_QUESTION_ID),
        "the risk question cannot go in the turn batch"
    );
    assert!(batch.failed() || batch.decision(poph_jev::IdGate::G1).is_some());

    let risk = evaluator.orientar(estado(), Duration::from_secs(1)).await;
    assert!(risk.queried);
    assert_eq!(risk.tipo.as_deref(), Some(INGESTION_RISK));
    assert!((risk.confidence - 0.92).abs() < 1e-9);
    assert_eq!(risk.tokens, 7);
    let requests = jev.requests();
    assert_eq!(
        requests.len(),
        2,
        "the second question is a call of its own"
    );
    assert_eq!(
        requests[1].questions.keys().collect::<Vec<_>>(),
        vec![RISK_QUESTION_ID]
    );
}

#[test]
fn question_has_the_four_options() {
    let question = poph_jev::risk_question();
    let options: Vec<&String> = question.rubric.keys().collect();
    assert_eq!(options.len(), 4);
    for tipo in [NO_RISK, INGESTION_RISK, ANIMAL_RISK, OTHER_RISK] {
        assert!(
            question.rubric.contains_key(tipo),
            "missing the option {tipo}"
        );
    }
    assert!(!question.rubric[NO_RISK].trim().is_empty());
    assert_eq!(RISK_TYPES.len(), 3);
}

#[tokio::test]
async fn second_question_deadline_becomes_failure() {
    let jev = Arc::new(
        FakeJev::with_choices(BTreeMap::from([(
            RISK_QUESTION_ID.to_owned(),
            INGESTION_RISK.to_owned(),
        )]))
        .with_delay(Duration::from_millis(300)),
    );
    let evaluator = engine(Arc::clone(&jev));
    let start = std::time::Instant::now();
    let risk = evaluator
        .orientar(estado(), Duration::from_millis(40))
        .await;
    let elapsed = start.elapsed();

    assert!(risk.queried);
    assert!(risk.failed(), "a missed deadline is a failure, not a type");
    assert!(risk.tipo.is_none());
    assert!(
        elapsed < Duration::from_millis(250),
        "the question must give up at its own deadline, it took {elapsed:?}"
    );
}

#[tokio::test]
async fn provider_error_becomes_failure() {
    let jev = Arc::new(FakeJev::failing(JevError::Status {
        code: 503,
        motivo: "Service Unavailable".to_owned(),
    }));
    let evaluator = engine(jev);
    let risk = evaluator.orientar(estado(), Duration::from_secs(1)).await;
    assert!(risk.failed());
    assert!(risk.tipo.is_none());
}

#[tokio::test]
async fn without_reliable_decision_gives_no_guidance() {
    let guidance = HandoffGuidance::default();

    let none = risk_jev(NO_RISK, 0.99);
    let risk = engine(Arc::clone(&none))
        .orientar(estado(), Duration::from_secs(1))
        .await;
    assert_eq!(guidance.reliable_type(&risk), None);

    let outside = risk_jev("any_risk", 0.99);
    let risk = engine(Arc::clone(&outside))
        .orientar(estado(), Duration::from_secs(1))
        .await;
    assert_eq!(guidance.reliable_type(&risk), None);

    let low = risk_jev(INGESTION_RISK, 0.49);
    let risk = engine(Arc::clone(&low))
        .orientar(estado(), Duration::from_secs(1))
        .await;
    assert_eq!(guidance.reliable_type(&risk), None);

    let reliable = risk_jev(INGESTION_RISK, 0.5);
    let risk = engine(Arc::clone(&reliable))
        .orientar(estado(), Duration::from_secs(1))
        .await;
    assert_eq!(
        guidance.reliable_type(&risk),
        Some(INGESTION_RISK.to_owned())
    );

    let disabled = HandoffGuidance::default();
    let disabled = HandoffGuidance {
        active: false,
        ..disabled
    };
    assert_eq!(disabled.reliable_type(&risk), None);

    let not_queried = GuidanceResult::not_queried("Jev off");
    assert_eq!(guidance.reliable_type(&not_queried), None);
}
