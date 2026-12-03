use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use poph_jev::{
    DatasetError, FakeJev, G1_CONTINUE, G1_TRANSFER, IdGate, JevEngine, JevMessage, JevState,
    LabeledCase, evaluate_dataset, read_dataset,
};
use poph_types::JevGates;

fn globals(g1: bool) -> JevGates {
    JevGates {
        g1,
        ..JevGates::default()
    }
}

fn labeled_case(texto: &str, expected: &str) -> LabeledCase {
    LabeledCase {
        estado: JevState::new("whatsapp")
            .with_messages([JevMessage::from_customer(texto)])
            .with_handoff(Vec::new(), true),
        expected: expected.to_owned(),
        category: None,
        rationale: None,
    }
}

fn test_jev() -> Arc<FakeJev> {
    Arc::new(FakeJev::new(|request| {
        let texto = request.estado["conversa"]["mensagens"][0]["texto"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let (choice, certainty) = if texto.contains("agent") {
            (G1_TRANSFER, 0.95)
        } else if texto.contains("maybe") {
            (G1_CONTINUE, 0.2)
        } else {
            (G1_CONTINUE, 0.9)
        };
        let mut answer_map = BTreeMap::new();
        for id in request.questions.keys() {
            answer_map.insert(
                id.clone(),
                poph_jev::JevResponse {
                    choice: Some(choice.to_owned()),
                    confidence: certainty,
                    probabilities: BTreeMap::from([(choice.to_owned(), certainty)]),
                    ..poph_jev::JevResponse::default()
                },
            );
        }
        Ok(poph_jev::BatchResponse {
            answers: answer_map,
            tokens: 7,
            ..poph_jev::BatchResponse::default()
        })
    }))
}

#[tokio::test]
async fn measures_hits_abstentions_and_latency() {
    let jev = test_jev();
    let engine = Arc::new(JevEngine::new(jev, globals(true), "jev-latest"));
    let cases = vec![
        labeled_case("I want to talk to an agent", G1_TRANSFER),
        labeled_case("what is the delivery time?", G1_CONTINUE),
        labeled_case("yes, maybe I need it", G1_CONTINUE),
    ];

    let report = evaluate_dataset(engine.as_ref(), IdGate::G1, &cases).await;

    assert_eq!(report.gate, "g1");
    assert_eq!(report.cases, 3);
    assert_eq!(
        report.correct, 2,
        "the third is an abstention, not a correct answer"
    );
    assert_eq!(report.errors, 0);
    assert_eq!(report.abstentions, 1);
    assert!((report.accuracy_rate() - 2.0 / 3.0).abs() < 1e-9);
    assert!((report.abstention_rate() - 1.0 / 3.0).abs() < 1e-9);
    assert_eq!(report.latencies_ms.len(), 3);
    assert_eq!(report.details[2].resultado, "abstencao");
    assert!(!report.texto("dataset.jsonl").is_empty());
}

#[tokio::test]
async fn gate_that_does_not_apply_counts_as_not_applicable() {
    let jev = test_jev();
    let engine = Arc::new(JevEngine::new(
        Arc::clone(&jev) as Arc<dyn poph_jev::JevTransport>,
        globals(false),
        "jev-latest",
    ));
    let mut case = labeled_case("I want to talk to an agent", G1_TRANSFER);
    case.estado = case.estado.with_handoff(Vec::new(), false);
    let cases = vec![case];

    let report = evaluate_dataset(engine.as_ref(), IdGate::G1, &cases).await;

    assert_eq!(report.abstentions, 1);
    assert_eq!(report.correct, 0);
    assert_eq!(report.details[0].resultado, "nao_aplicavel");
}

#[tokio::test]
async fn call_failure_counts_as_abstention() {
    let jev = Arc::new(FakeJev::failing(poph_jev::JevError::Status {
        code: 500,
        motivo: "Internal Server Error".to_owned(),
    }));
    let engine = Arc::new(JevEngine::new(jev, globals(true), "jev-latest"));
    let cases = vec![labeled_case("I want to talk to an agent", G1_TRANSFER)];

    let report = evaluate_dataset(engine.as_ref(), IdGate::G1, &cases).await;

    assert_eq!(report.call_failures, 1);
    assert_eq!(report.abstentions, 1);
    assert_eq!(report.correct, 0);
}

#[tokio::test]
async fn engine_cache_shows_as_zero_latency() {
    let jev = test_jev();
    let engine = Arc::new(
        JevEngine::new(
            Arc::clone(&jev) as Arc<dyn poph_jev::JevTransport>,
            globals(true),
            "jev-latest",
        )
        .with_options(poph_jev::JevOptions {
            batch_timeout: Duration::from_secs(2),
            ..poph_jev::JevOptions::default()
        }),
    );
    let cases = vec![
        labeled_case("what is the delivery time?", G1_CONTINUE),
        labeled_case("what is the delivery time?", G1_CONTINUE),
    ];

    let report = evaluate_dataset(engine.as_ref(), IdGate::G1, &cases).await;

    assert_eq!(report.correct, 2);
    assert_eq!(jev.calls(), 1, "the second case came from the cache");
}

#[tokio::test]
async fn abstention_shows_the_jev_choice_and_reason() {
    let jev = Arc::new(FakeJev::new(|request: &poph_jev::JevRequest| {
        let mut answer_map = BTreeMap::new();
        for id in request.questions.keys() {
            answer_map.insert(
                id.clone(),
                poph_jev::JevResponse {
                    choice: Some(G1_TRANSFER.to_owned()),
                    confidence: 0.55,
                    probabilities: BTreeMap::from([
                        (G1_TRANSFER.to_owned(), 0.55),
                        (G1_CONTINUE.to_owned(), 0.45),
                    ]),
                    ..poph_jev::JevResponse::default()
                },
            );
        }
        Ok(poph_jev::BatchResponse {
            answers: answer_map,
            tokens: 4,
            ..poph_jev::BatchResponse::default()
        })
    }));
    let engine = Arc::new(JevEngine::new(jev, globals(true), "jev-latest"));
    let cases = vec![labeled_case("I want to talk to an agent", G1_TRANSFER)];

    let report = evaluate_dataset(engine.as_ref(), IdGate::G1, &cases).await;

    assert_eq!(report.abstentions, 1);
    assert_eq!(report.errors, 0, "an abstention is not an error");
    let detail = &report.details[0];
    assert_eq!(
        detail.obtained, None,
        "in the fallback the turn receives no choice"
    );
    assert_eq!(
        detail.choice.as_deref(),
        Some(G1_TRANSFER),
        "the model choice appears even in the fallback"
    );
    assert_eq!(detail.confidence, "0.55");
    assert!(
        detail
            .motivo
            .as_deref()
            .unwrap_or_default()
            .contains("below the threshold"),
        "motivo: {:?}",
        detail.motivo
    );

    let texto = report.texto("dataset.jsonl");
    assert!(texto.contains("case detail"), "output: {texto}");
    assert!(texto.contains("jev transferir_agora"), "output: {texto}");
    assert!(texto.contains("reason:"), "output: {texto}");

    let value = serde_json::to_value(&report).expect("serializa");
    assert_eq!(value["detalhes"][0]["escolha"], G1_TRANSFER);
    assert_eq!(value["detalhes"][0]["obtido"], serde_json::Value::Null);
    assert!(
        value["detalhes"][0]["motivo"]
            .as_str()
            .unwrap_or_default()
            .contains("below the threshold")
    );
}

#[tokio::test]
async fn call_usage_appears_in_the_report() {
    let jev = Arc::new(FakeJev::new(|request: &poph_jev::JevRequest| {
        let mut answer_map = BTreeMap::new();
        for id in request.questions.keys() {
            answer_map.insert(
                id.clone(),
                poph_jev::JevResponse {
                    choice: Some(G1_CONTINUE.to_owned()),
                    confidence: 0.95,
                    ..poph_jev::JevResponse::default()
                },
            );
        }
        Ok(poph_jev::BatchResponse {
            answers: answer_map,
            tokens: 34,
            usage: poph_jev::UsageTokens {
                input: Some(30),
                output: Some(4),
                total: Some(34),
            },
        })
    }));
    let engine = Arc::new(JevEngine::new(jev, globals(true), "jev-latest"));
    let cases = vec![
        labeled_case("what is the delivery time?", G1_CONTINUE),
        labeled_case("and the shipping?", G1_CONTINUE),
    ];

    let report = evaluate_dataset(engine.as_ref(), IdGate::G1, &cases).await;

    assert_eq!(report.usage.input, Some(60), "two calls of 30");
    assert_eq!(report.usage.output, Some(8));
    assert_eq!(report.usage.total, Some(68));
    let texto = report.texto("dataset.jsonl");
    assert!(
        texto.contains("tokens: input 60 · output 8 · total 68"),
        "output: {texto}"
    );
    let value = serde_json::to_value(&report).expect("serializa");
    assert_eq!(value["usage"]["entrada"], 60);
    assert_eq!(value["usage"]["saida"], 8);
    assert_eq!(value["usage"]["total"], 68);
    assert_eq!(value["usage"]["informado"], true);
}

#[tokio::test]
async fn without_usage_the_report_says_not_reported() {
    let jev = test_jev();
    let engine = Arc::new(JevEngine::new(jev, globals(true), "jev-latest"));
    let cases = vec![labeled_case("what is the delivery time?", G1_CONTINUE)];

    let report = evaluate_dataset(engine.as_ref(), IdGate::G1, &cases).await;

    assert!(!report.usage.reported());
    let texto = report.texto("dataset.jsonl");
    assert!(texto.contains("tokens: not reported"), "output: {texto}");
    let value = serde_json::to_value(&report).expect("serializa");
    assert_eq!(value["usage"]["informado"], false);
    assert_eq!(value["usage"]["entrada"], serde_json::Value::Null);
}

#[test]
fn reads_set_with_comments_and_blank_lines() {
    let folder = std::env::temp_dir().join(format!("poph-jev-eval-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("folder");
    let path = folder.join("g1.jsonl");
    let content = "\n# comment\n{\"estado\": {\"canal\": \"cli\", \"mensagens\": [{\"papel\": \"cliente\", \"texto\": \"hi\"}]}, \"esperado\": \"continuar_agente\"}\n\n";
    std::fs::write(&path, content).expect("writes");

    let cases = read_dataset(&path).expect("reads the set");
    assert_eq!(cases.len(), 1);
    assert_eq!(cases[0].expected, "continuar_agente");
    assert_eq!(cases[0].estado.messages.len(), 1);

    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn invalid_set_reports_the_line() {
    let folder = std::env::temp_dir().join(format!("poph-jev-eval-error-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("folder");
    let path = folder.join("bad.jsonl");
    std::fs::write(
        &path,
        "{\"estado\": {}, \"esperado\": \"x\"}\n{ this is not json }\n",
    )
    .expect("writes");

    let error = read_dataset(&path).expect_err("rejects the second line");
    match error {
        DatasetError::InvalidCase { line, .. } => assert_eq!(line, 2),
        other => panic!("unexpected error: {other:?}"),
    }

    let vazio = folder.join("empty.jsonl");
    std::fs::write(&vazio, "# comment only\n").expect("writes");
    assert!(matches!(
        read_dataset(&vazio).expect_err("empty set"),
        DatasetError::Vazio { .. }
    ));

    let _ = std::fs::remove_dir_all(&folder);
}

#[tokio::test]
async fn category_and_justification_appear_in_the_report() {
    let path = std::env::temp_dir().join(format!("poph-jev-category-{}.jsonl", std::process::id()));
    std::fs::write(
        &path,
        concat!(
            r#"{"estado": {"canal": "whatsapp", "mensagens": [{"papel": "cliente", "texto": "I want to talk to an agent"}], "transferencia_habilitada": true}, "esperado": "transferir_agora", "categoria": "explicit_request", "justificativa": "the customer explicitly asks for a person"}"#,
            "\n",
            r#"{"estado": {"canal": "whatsapp", "mensagens": [{"papel": "cliente", "texto": "what is the delivery time?"}], "transferencia_habilitada": true}, "esperado": "continuar_agente"}"#,
            "\n",
        ),
    )
    .unwrap();

    let cases = read_dataset(&path).unwrap();
    std::fs::remove_file(&path).ok();
    assert_eq!(cases.len(), 2);
    assert_eq!(cases[0].category.as_deref(), Some("explicit_request"));
    assert_eq!(
        cases[0].rationale.as_deref(),
        Some("the customer explicitly asks for a person")
    );
    assert_eq!(cases[1].category, None);

    let engine = Arc::new(JevEngine::new(test_jev(), globals(true), "jev-latest"));
    let report = evaluate_dataset(engine.as_ref(), IdGate::G1, &cases).await;
    assert_eq!(report.correct, 2);
    assert_eq!(
        report.details[0].category.as_deref(),
        Some("explicit_request")
    );
    let summary = report.summary_by_category().expect("there is a category");
    assert!(
        summary.contains("explicit_request: 1 cases · 1 correct"),
        "{summary}"
    );
    assert!(
        report
            .texto("conjunto.jsonl")
            .contains("· explicit_request")
    );
}
