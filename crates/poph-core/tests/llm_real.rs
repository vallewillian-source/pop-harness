use std::time::{Duration, Instant};

use futures::StreamExt;
use poph_core::llm::{
    LlmEvent, LlmLimiter, LlmProvider, Message, OpenAiCompatibleClient, OpenAiCompatibleConfig,
    Part, Request, Tool,
};
use poph_types::{BaseMetrics, OrgId, Registry, Secret};
use serde_json::json;

#[tokio::test]
#[ignore = "real gateway call; only runs with ANTIGRAVITY_API_KEY set"]
async fn real_call_with_stream_and_tool() {
    let key =
        std::env::var("ANTIGRAVITY_API_KEY").expect("set ANTIGRAVITY_API_KEY in the environment");
    let url_base = std::env::var("ANTIGRAVITY_BASE_URL")
        .unwrap_or_else(|_| "http://127.0.0.1:8045/v1".to_owned());
    let model =
        std::env::var("ANTIGRAVITY_MODEL").unwrap_or_else(|_| "gemini-3.8-flash-tiered".to_owned());

    let config = OpenAiCompatibleConfig {
        url_base,
        chave: Secret::new(key),
        modelo: model.clone(),
        timeout: Duration::from_secs(120),
        retries: 0,
        base_wait: Duration::from_secs(1),
        temperature: 0.0,
        max_output_tokens: 512,
        model_turn_refusal: true,
    };
    let metrics = BaseMetrics::register(&Registry::new()).expect("catalogue");
    let client = OpenAiCompatibleClient::new(
        config,
        LlmLimiter::new(1, 1).expect("limits"),
        metrics.clone(),
    )
    .expect("client");

    let mut request = Request::new(
        OrgId::generate(),
        vec![
            Message::System("You are a direct assistant. Answer in Brazilian Portuguese.".to_owned()),
            Message::User(vec![Part::Texto(
                "Use the buscar_produto tool with the term 'cockroach pest control' before answering.".to_owned(),
            )]),
        ],
    );
    request.tools = vec![Tool {
        nome: "buscar_produto".to_owned(),
        descricao: "Searches a product in the catalogue and returns price and terms".to_owned(),
        parameters: json!({
            "type": "object",
            "properties": {"termo": {"type": "string", "description": "product name"}},
            "required": ["termo"]
        }),
    }];

    let started = Instant::now();
    let mut event_stream = client.stream(request).await.expect("opens the stream");
    let first_item = event_stream.next().await;
    let first_event_ms = started.elapsed().as_millis();

    let mut events = Vec::new();
    if let Some(item) = first_item {
        events.push(item);
    }
    while let Some(item) = event_stream.next().await {
        events.push(item);
    }
    let total_ms = started.elapsed().as_millis();

    let mut text_chunks = 0usize;
    let mut tool_calls = Vec::new();
    let mut usage = None;
    let mut finish = None;
    for item in events {
        match item.expect("event without error") {
            LlmEvent::Texto(_) => text_chunks += 1,
            LlmEvent::Tool(call) => tool_calls.push(call),
            LlmEvent::Usage(u) => usage = Some(u),
            LlmEvent::Fim(motivo) => finish = Some(motivo),
        }
    }

    println!("model: {model}");
    println!("first event: {first_event_ms} ms; end of stream: {total_ms} ms");
    println!("text chunks: {text_chunks}");
    println!(
        "tool calls: {} {:?}",
        tool_calls.len(),
        tool_calls
            .iter()
            .map(|c| c.nome.as_str())
            .collect::<Vec<_>>()
    );
    for call in &tool_calls {
        println!("tool arguments {}: {}", call.nome, call.arguments);
    }
    println!("usage: {usage:?}");
    println!("finish reason: {finish:?}");

    assert!(finish.is_some(), "the stream has to end with Fim");
    assert!(
        !tool_calls.is_empty() || text_chunks > 0,
        "the response has to bring text or a tool call"
    );
}
