#[path = "support/mod.rs"]
mod support;

use std::time::Duration;

use futures::StreamExt;
use poph_core::llm::base64::encode;
use poph_core::llm::{
    FinishReason, LlmError, LlmEvent, LlmProvider, Message, Part, Request, Tool, ToolCall, Usage,
    VisionSupport,
};
use poph_types::OrgId;
use serde_json::json;
use support::*;

const HELLO_CHUNK: &str = r#"{"choices":[{"index":0,"delta":{"role":"assistant","content":"Hello"},"finish_reason":null}]}"#;
const CONTINUATION_CHUNK: &str =
    r#"{"choices":[{"index":0,"delta":{"content":", how are you?"},"finish_reason":null}]}"#;
const END_WITH_USAGE: &str = r#"{"choices":[{"index":0,"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":110,"completion_tokens":7,"total_tokens":117}}"#;

#[tokio::test]
async fn text_arrives_in_stream_with_usage_and_end() {
    let server = Server::start(vec![Reply::ok(sse(&[
        HELLO_CHUNK,
        CONTINUATION_CHUNK,
        END_WITH_USAGE,
        "[DONE]",
    ]))])
    .await;
    let m = assemble(&server.url_base, 2, Duration::from_secs(5));

    let event_stream = m.client.stream(question("hi")).await.expect("abre");
    let events = only_events(collect_stream(event_stream).await);

    assert_eq!(
        events,
        vec![
            LlmEvent::Text("Hello".into()),
            LlmEvent::Text(", how are you?".into()),
            LlmEvent::Usage(Usage {
                input: 110,
                output: 7
            }),
            LlmEvent::End(FinishReason::Completed),
        ]
    );
    let body = &server.requests()[0];
    assert_eq!(body["stream"], json!(true));
    assert_eq!(body["model"], "gemini-3.8-flash-tiered");
    let messages = body["messages"].as_array().expect("list");
    assert_eq!(messages.last().expect("last")["role"], "user");
    assert_eq!(m.metrics.tokens_total.value(), 117);
    assert_eq!(m.metrics.llm_calls.value(), 1);
}

#[tokio::test]
async fn tool_call_round_trip_sends_full_arguments_and_gets_result() {
    let tool_call_stream = sse(&[
        r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"buscar_produto","arguments":"{\"termo\":"}}]}}]}"#,
        r#"{"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"pest control\"}"}}]}}]}"#,
        r#"{"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]}"#,
        "[DONE]",
    ]);
    let answer_stream = sse(&[
        r#"{"choices":[{"index":0,"delta":{"content":"The price is R$ 350."},"finish_reason":"stop"}]}"#,
        "[DONE]",
    ]);
    let server = Server::start(vec![Reply::ok(tool_call_stream), Reply::ok(answer_stream)]).await;
    let m = assemble(&server.url_base, 2, Duration::from_secs(5));
    let org = OrgId::generate();

    let mut first = Request::new(
        org,
        vec![Message::User(vec![Part::Text("quanto custa?".into())])],
    );
    first.tools = vec![Tool {
        name: "buscar_produto".into(),
        description: "Searches a product and returns the price".into(),
        parameters: json!({"type": "object", "properties": {"termo": {"type": "string"}}}),
    }];
    let event_stream = m.client.stream(first).await.expect("abre");
    let events = only_events(collect_stream(event_stream).await);
    assert_eq!(
        events,
        vec![
            LlmEvent::Tool(ToolCall {
                id: "call_1".into(),
                name: "buscar_produto".into(),
                arguments: json!({"termo": "pest control"}),
            }),
            LlmEvent::End(FinishReason::ToolCalls),
        ]
    );
    let first_body = &server.requests()[0];
    assert_eq!(first_body["tools"][0]["function"]["name"], "buscar_produto");

    let second = request_with(vec![
        Message::User(vec![Part::Text("how much is it?".into())]),
        Message::Assistant {
            text: String::new(),
            calls: vec![ToolCall {
                id: "call_1".into(),
                name: "buscar_produto".into(),
                arguments: json!({"termo": "pest control"}),
            }],
        },
        Message::TransitionOutcome {
            id: "call_1".into(),
            content: "R$ 350.00".into(),
        },
    ]);
    let event_stream = m.client.stream(second).await.expect("abre");
    let events = only_events(collect_stream(event_stream).await);
    assert_eq!(
        events,
        vec![
            LlmEvent::Text("The price is R$ 350.".into()),
            LlmEvent::End(FinishReason::Completed),
        ]
    );
    let second_body = &server.requests()[1];
    let messages = second_body["messages"].as_array().expect("list");
    assert_eq!(messages[1]["role"], "assistant");
    assert_eq!(messages[1]["tool_calls"][0]["id"], "call_1");
    assert_eq!(
        messages[1]["tool_calls"][0]["function"]["arguments"],
        "{\"termo\":\"pest control\"}"
    );
    assert_eq!(messages[2]["role"], "tool");
    assert_eq!(messages[2]["tool_call_id"], "call_1");
    assert_eq!(messages[2]["content"], "R$ 350.00");
}

#[tokio::test]
async fn image_goes_as_data_url_with_text() {
    let server = Server::start(vec![Reply::ok(sse(&[
        r#"{"choices":[{"index":0,"delta":{"content":"BLUE MACAW 42"},"finish_reason":"stop"}]}"#,
        "[DONE]",
    ]))])
    .await;
    let m = assemble(&server.url_base, 0, Duration::from_secs(5));
    let bytes = b"\x89PNG\r\n\x1a\ncontent".to_vec();
    let request = request_with(vec![Message::User(vec![
        Part::Text("what is written?".into()),
        Part::Image {
            mime: "image/png".into(),
            bytes: bytes.clone(),
        },
    ])]);

    let event_stream = m.client.stream(request).await.expect("abre");
    let events = only_events(collect_stream(event_stream).await);
    assert_eq!(events[0], LlmEvent::Text("BLUE MACAW 42".into()));

    let body = &server.requests()[0];
    let parts = body["messages"][0]["content"].as_array().expect("parts");
    assert_eq!(parts[0]["type"], "text");
    assert_eq!(parts[1]["type"], "image_url");
    assert_eq!(
        parts[1]["image_url"]["url"],
        format!("data:image/png;base64,{}", encode(&bytes))
    );
}

#[tokio::test]
async fn retries_429_and_5xx_without_changing_request() {
    let server = Server::start(vec![
        Reply::error(429, r#"{"error":{"message":"too many requests"}}"#),
        Reply::error(503, "unavailable"),
        Reply::ok(sse(&[
            r#"{"choices":[{"index":0,"delta":{"content":"ok"},"finish_reason":"stop"}]}"#,
            "[DONE]",
        ])),
    ])
    .await;
    let m = assemble(&server.url_base, 2, Duration::from_secs(5));

    let event_stream = m
        .client
        .stream(question("hi"))
        .await
        .expect("the 3rd attempt works");
    let events = only_events(collect_stream(event_stream).await);
    assert_eq!(events[0], LlmEvent::Text("ok".into()));

    let requests = server.requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0], requests[1]);
    assert_eq!(requests[1], requests[2]);
}

#[tokio::test]
async fn definitive_error_is_not_retried_and_does_not_echo_key() {
    let body = format!(r#"{{"error":{{"message":"key refused: {TEST_KEY}"}}}}"#);
    let server = Server::start(vec![Reply::error(401, &body)]).await;
    let m = assemble(&server.url_base, 2, Duration::from_secs(5));

    let error = m
        .client
        .stream(question("hi"))
        .await
        .err()
        .expect("refused");
    match &error {
        LlmError::Rejected { status, message } => {
            assert_eq!(*status, 401);
            assert!(!message.contains(TEST_KEY));
        }
        other => panic!("expected Rejected, got {other:?}"),
    }
    assert!(!format!("{error} {error:?}").contains(TEST_KEY));
    assert_eq!(server.requests().len(), 1, "401 cannot be retried");
    assert_eq!(m.metrics.llm_errors.value(), 1);
}

#[tokio::test]
async fn exhausted_retries_return_unavailable() {
    let server = Server::start(vec![Reply::error(500, "failed")]).await;
    let m = assemble(&server.url_base, 2, Duration::from_secs(5));

    let error = m.client.stream(question("hi")).await.err().expect("fails");
    assert_eq!(
        error,
        LlmError::Unavailable {
            attempts: 3,
            last_error: "HTTP 500".into()
        }
    );
    assert_eq!(server.requests().len(), 3);
}

#[tokio::test]
async fn timeout_returns_timed_out_without_retry() {
    let server = Server::start(vec![
        Reply::ok(sse(&["[DONE]"])).with_delay(Duration::from_secs(3)),
        Reply::ok(sse(&["[DONE]"])),
    ])
    .await;
    let m = assemble(&server.url_base, 2, Duration::from_secs(1));

    let error = m
        .client
        .stream(question("hi"))
        .await
        .err()
        .expect("expires");
    assert_eq!(error, LlmError::TimedOut { seconds: 1 });
    assert_eq!(server.requests().len(), 1, "timeout cannot be retried");
}

#[tokio::test]
async fn cancel_mid_stream_closes_and_releases_slots() {
    let server = Server::start(vec![
        Reply::ok(sse(&[
            r#"{"choices":[{"index":0,"delta":{"content":"Starting"},"finish_reason":null}]}"#,
        ]))
        .keep_open(),
    ])
    .await;
    let m = assemble(&server.url_base, 0, Duration::from_secs(30));
    let request = question("tell me a long story");
    let cancellation = request.cancellation.clone();

    let mut event_stream = m.client.stream(request).await.expect("abre");
    assert_eq!(
        event_stream
            .next()
            .await
            .expect("there is an event")
            .expect("no error"),
        LlmEvent::Text("Starting".into())
    );
    assert_eq!(
        m.limiter.available_globally(),
        3,
        "the call holds a global slot"
    );

    cancellation.cancel();
    let next_item = tokio::time::timeout(Duration::from_secs(2), event_stream.next())
        .await
        .expect("cancellation cannot hang");
    assert_eq!(next_item, Some(Err(LlmError::Cancelled)));
    assert!(
        event_stream.next().await.is_none(),
        "after the cancellation the stream ends"
    );
    assert_eq!(
        m.limiter.available_globally(),
        4,
        "the slots come back after the cancellation"
    );
    assert_eq!(
        m.metrics.llm_errors.value(),
        0,
        "cancellation does not count as an error"
    );
}

#[tokio::test]
async fn truncated_response_becomes_error_and_is_not_repeated() {
    let server = Server::start(vec![Reply::ok(sse(&[
        r#"{"choices":[{"index":0,"delta":{"content":"Hi"},"finish_reason":null}]}"#,
    ]))])
    .await;
    let m = assemble(&server.url_base, 2, Duration::from_secs(5));

    let event_stream = m.client.stream(question("hi")).await.expect("abre");
    let items = collect_stream(event_stream).await;
    assert_eq!(items.len(), 2);
    assert_eq!(items[0], Ok(LlmEvent::Text("Hi".into())));
    assert!(matches!(items[1], Err(LlmError::InvalidResponse(_))));
    assert_eq!(
        server.requests().len(),
        1,
        "after text already sent it cannot repeat"
    );
}

#[tokio::test]
async fn request_ending_in_model_turn_leaves_when_rule_is_off() {
    let server = Server::start(vec![Reply::ok(sse(&[
        r#"{"choices":[{"index":0,"delta":{"content":"Hi"}}]}"#,
        r#"{"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#,
        "[DONE]",
    ]))])
    .await;
    let m = assemble_with_rule(&server.url_base, 0, Duration::from_secs(5), false);
    let request = request_with(vec![
        Message::User(vec![Part::Text("hi".into())]),
        Message::Assistant {
            text: "hello".into(),
            calls: vec![],
        },
    ]);

    let event_stream = m.client.stream(request).await.expect("request accepted");
    let events = only_events(collect_stream(event_stream).await);
    assert!(events.contains(&LlmEvent::Text("Hi".into())), "{events:?}");
    let sent = server.requests();
    assert_eq!(sent.len(), 1, "the request has to reach the server");
    let messages = sent[0]["messages"].as_array().expect("list");
    assert_eq!(messages.last().expect("last")["role"], "assistant");
}

#[tokio::test]
async fn request_ending_in_model_turn_does_not_leave_process() {
    let server = Server::start(vec![Reply::ok(sse(&["[DONE]"]))]).await;
    let m = assemble(&server.url_base, 2, Duration::from_secs(5));
    let request = request_with(vec![
        Message::User(vec![Part::Text("hi".into())]),
        Message::Assistant {
            text: "hello".into(),
            calls: vec![],
        },
    ]);

    let error = m.client.stream(request).await.err().expect("refused");
    assert!(matches!(error, LlmError::InvalidRequest(_)));
    assert!(
        server.requests().is_empty(),
        "nothing can be sent to the gateway"
    );
}
#[tokio::test]
async fn model_list_reports_vision_support_and_is_cached() {
    let models = json!({
        "data": [
            {"id": "gemini-3.8-flash-tiered", "architecture": {"input_modalities": ["text", "image"]}},
            {"id": "text-only", "architecture": {"input_modalities": ["text"]}},
        ]
    })
    .to_string();
    let server = Server::start(vec![Reply::ok(models)]).await;
    let m = assemble(&server.url_base, 0, Duration::from_secs(5));
    assert_eq!(
        m.client.vision_support("gemini-3.8-flash-tiered").await,
        VisionSupport::Supported
    );
    assert_eq!(
        m.client.vision_support("gemini-3.8-flash-tiered").await,
        VisionSupport::Supported
    );
    assert_eq!(server.requests().len(), 1);
    assert_eq!(
        m.client.vision_support("text-only").await,
        VisionSupport::Unsupported
    );
    assert_eq!(
        m.client.vision_support("missing").await,
        VisionSupport::Unknown
    );
}
