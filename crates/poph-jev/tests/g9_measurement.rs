use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use poph_jev::{
    BatchResponse, FakeJev, GateEvaluator, GateOverrides, JevEngine, JevFlow, JevMessage,
    JevRequest, JevResponse, JevState, JevTransport,
};
use poph_types::JevGates;

const MAX_TRIGGER_CHARS: usize = 400;

fn fluxo(index: usize) -> JevFlow {
    let filler = "a".repeat(MAX_TRIGGER_CHARS);
    JevFlow {
        id: format!("fluxo_{index}"),
        nome: format!("Flow {index}"),
        when: format!("The customer wants flow {index}. {filler}"),
        not_when: format!("Only talking about something else. {filler}"),
        examples: vec![
            format!("I want flow {index}"),
            format!("can I have flow {index}?"),
            format!("I need flow {index}"),
        ],
    }
}

fn estado(round: usize, fluxos: usize) -> JevState {
    let messages = [
        JevMessage::from_customer("Hi, I need help with my internet."),
        JevMessage::from_agent("Of course, I can help. What happened?"),
        JevMessage::from_customer(format!(
            "The connection dropped again, it is the {round}th time today."
        )),
    ];
    let base = JevState::new("whatsapp")
        .with_messages(messages)
        .with_capabilities(true, false);
    if fluxos == 0 {
        base
    } else {
        base.with_released_flows((0..fluxos).map(fluxo))
    }
}

fn fake_engine() -> (Arc<FakeJev>, JevEngine) {
    let fake = Arc::new(FakeJev::new(|request: &JevRequest| {
        let mut replies = BTreeMap::new();
        for (id, question) in &request.questions {
            let choice = question
                .rubric
                .keys()
                .next()
                .cloned()
                .unwrap_or_else(|| "nenhum".to_owned());
            let mut response = JevResponse {
                choice: Some(choice.clone()),
                confidence: 1.0,
                ..JevResponse::default()
            };
            response.probabilities.insert(choice, 1.0);
            replies.insert(id.clone(), response);
        }
        Ok(BatchResponse {
            answers: replies,
            ..BatchResponse::default()
        })
    }));
    let engine = JevEngine::new(
        Arc::clone(&fake) as Arc<dyn JevTransport>,
        JevGates::default_value(),
        "jev-for-measurement",
    );
    (fake, engine)
}

fn percentile(sorted: &[u128], p: f64) -> u128 {
    if sorted.is_empty() {
        return 0;
    }
    let index = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[index]
}

#[allow(clippy::type_complexity)]
async fn measure(
    rounds: usize,
    fluxos: usize,
    overrides: Option<GateOverrides>,
    label: &str,
) -> (u128, u128, usize, usize, usize) {
    let (fake, engine) = fake_engine();
    let mut samples = Vec::with_capacity(rounds);
    for round in 0..rounds {
        let estado = estado(round, fluxos);
        let started = Instant::now();
        let resultado = engine.evaluate(estado, overrides).await;
        samples.push(started.elapsed().as_micros());
        assert!(!resultado.failed(), "the {label} batch failed");
    }
    let requests = fake.requests();
    let last_request = requests.last().expect("the batch called the Jev");
    let bytes = serde_json::to_vec(&last_request.to_json())
        .expect("serialises the request")
        .len();
    let state_bytes = serde_json::to_vec(&last_request.estado)
        .expect("serialises the state")
        .len();
    let questions = last_request.questions.len();

    let mut sorted_samples = samples.clone();
    sorted_samples.sort_unstable();
    let p50 = percentile(&sorted_samples, 0.50);
    let p95 = percentile(&sorted_samples, 0.95);
    println!(
        "{label}: {questions} questions in the batch, p50 {p50} µs, p95 {p95} µs, request {bytes} B \
         (state {state_bytes} B, questions {} B)",
        bytes.saturating_sub(state_bytes)
    );
    (p50, p95, bytes, state_bytes, questions)
}

#[tokio::test]
#[ignore = "time and size measurement: run by hand with --ignored --nocapture"]
async fn g9_cost_in_batch_with_20_flows() {
    const ROUNDS: usize = 200;

    let (_, _, bytes_no_flows, state_no_flows, questions_no_flows) =
        measure(ROUNDS, 0, None, "no released flow (G9 not applicable)").await;
    let (_, _, bytes_twenty, state_twenty, questions_twenty) =
        measure(ROUNDS, 20, None, "20 flows, G9 on").await;
    let (_, _, bytes_flag_off, state_flag_off, questions_flag_off) = measure(
        ROUNDS,
        20,
        Some(GateOverrides {
            g9: Some(false),
            ..GateOverrides::default()
        }),
        "20 flows, G9 off by the flag",
    )
    .await;

    println!(
        "state with 20 flows: {state_twenty} B against {state_no_flows} B with no released flow (+{} B)",
        state_twenty.saturating_sub(state_no_flows)
    );
    println!(
        "G9 cost in the batch: +{} B of request and {} extra question(s) ({questions_no_flows} → \
         {questions_twenty})",
        bytes_twenty.saturating_sub(bytes_no_flows),
        questions_twenty.saturating_sub(questions_no_flows)
    );
    println!(
        "with the flag off: request {bytes_flag_off} B (state {state_flag_off} B, the 20 flows go \
         along) and {questions_flag_off} questions"
    );
}
