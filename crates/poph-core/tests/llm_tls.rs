#[path = "support/mod.rs"]
mod support;

use std::time::Duration;

use futures::StreamExt;
use poph_core::llm::{FinishReason, LlmError, LlmEvent, LlmProvider};
use support::{
    Reply, Server, ServerTls, assemble, certificates, collect_stream, only_events, question, sse,
};

const HELLO_CHUNK: &str = r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":"Hello"},"finish_reason":null}]}"#;
const END: &str = r#"{"choices":[{"index":0,"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":5,"completion_tokens":2,"total_tokens":7}}"#;

fn setup_trusting_certificate(url_base: &str, retries: u32) -> support::Assembly {
    let mut setup = assemble(url_base, retries, Duration::from_secs(5));
    setup.client = setup
        .client
        .clone()
        .with_test_root(certificates::CA)
        .expect("test root accepted");
    setup
}

#[tokio::test]
async fn https_works_when_certificate_is_trusted() {
    let server = ServerTls::start(
        vec![Reply::ok(sse(&[HELLO_CHUNK, END, "[DONE]"]))],
        certificates::SERVER_IP,
    )
    .await;
    assert!(
        server.url_base.starts_with("https://"),
        "{}",
        server.url_base
    );
    let m = setup_trusting_certificate(&server.url_base, 2);

    let event_stream = m
        .client
        .stream(question("hi"))
        .await
        .expect("opens over https");
    let events = only_events(collect_stream(event_stream).await);

    assert_eq!(events[0], LlmEvent::Texto("Hello".into()));
    assert_eq!(events.last(), Some(&LlmEvent::Fim(FinishReason::Completed)));
    let body = &server.requests()[0];
    assert_eq!(body["model"], "gemini-3.8-flash-tiered");
    assert_eq!(body["messages"][1]["content"], "hi");
    assert_eq!(m.metrics.llm_calls.value(), 1);
    assert_eq!(server.connections(), 1);
}

#[tokio::test]
async fn unknown_ca_certificate_is_refused_without_retry() {
    let server = ServerTls::start(
        vec![Reply::ok(sse(&[HELLO_CHUNK, "[DONE]"]))],
        certificates::SERVER_IP,
    )
    .await;
    let m = assemble(&server.url_base, 2, Duration::from_secs(5));

    let error = match m.client.stream(question("hi")).await {
        Ok(_) => panic!("a certificate from an unknown CA was accepted"),
        Err(error) => error,
    };

    let LlmError::Tls(detail) = &error else {
        panic!("expected a TLS error, got {error:?}");
    };
    assert!(!detail.is_empty(), "empty detail");
    let text = error.to_string();
    assert!(text.contains("TLS"), "message: {text}");
    assert!(!error.is_transient(), "a TLS error cannot be transient");
    assert_eq!(server.connections(), 1, "the client retried a TLS failure");
    assert!(
        server.requests().is_empty(),
        "the request cannot have arrived"
    );
    assert!(
        !text.contains(support::TEST_KEY),
        "key leaked in the error: {text}"
    );
    assert!(!format!("{error:?}").contains(support::TEST_KEY));
    assert_eq!(m.metrics.llm_errors.value(), 1);
}

#[tokio::test]
async fn server_name_mismatch_is_refused() {
    let server = ServerTls::start(
        vec![Reply::ok(sse(&[HELLO_CHUNK, "[DONE]"]))],
        certificates::SERVER_NAME,
    )
    .await;
    let m = setup_trusting_certificate(&server.url_base, 0);

    let error = match m.client.stream(question("hi")).await {
        Ok(_) => panic!("a certificate with the wrong name was accepted"),
        Err(error) => error,
    };

    assert!(matches!(error, LlmError::Tls(_)), "error: {error:?}");
    assert!(!error.is_transient());
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn http_keeps_working() {
    let server = Server::start(vec![Reply::ok(sse(&[HELLO_CHUNK, END, "[DONE]"]))]).await;
    let m = assemble(&server.url_base, 0, Duration::from_secs(5));

    let event_stream = m
        .client
        .stream(question("hi"))
        .await
        .expect("opens over http");
    let events: Vec<LlmEvent> = collect_stream(event_stream)
        .await
        .into_iter()
        .map(|item| item.expect("event"))
        .collect();

    assert_eq!(events[0], LlmEvent::Texto("Hello".into()));
    assert_eq!(events.len(), 3);
}

#[tokio::test]
async fn tls_error_mid_stream_becomes_interrupted_connection() {
    let server = ServerTls::start(vec![Reply::ok(String::new())], certificates::SERVER_IP).await;
    let m = setup_trusting_certificate(&server.url_base, 0);

    let event_stream = m
        .client
        .stream(question("hi"))
        .await
        .expect("opens over https");
    let items: Vec<_> = event_stream.collect().await;
    let error = items
        .into_iter()
        .find_map(|item| item.err())
        .expect("failure reading the empty body");
    assert!(
        matches!(
            error,
            LlmError::InvalidResponse(_) | LlmError::ConnectionInterrupted(_)
        ),
        "error: {error:?}"
    );
}
