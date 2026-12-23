#[path = "support/mod.rs"]
mod support;

use std::time::Duration;

use poph_core::llm::base64::encode;
use poph_core::transcription::{
    Transcription, TranscriptionClient, TranscriptionClientConfig, TranscriptionError,
};
use poph_types::Secret;
use poph_types::config::TranscriptionConfig;
use serde_json::json;
use support::*;

const AUDIO: &[u8] = b"OggS-secret-audio-bytes-XYZ-451";
const MODEL: &str = "openai/whisper-large-v3-turbo";

fn client(url_base: &str, timeout: Duration, zdr: bool, language: &str) -> TranscriptionClient {
    TranscriptionClient::new(TranscriptionClientConfig {
        url_base: url_base.to_owned(),
        key: Secret::new(TEST_KEY.to_owned()),
        model: MODEL.to_owned(),
        language: language.to_owned(),
        zero_data_retention: zdr,
        timeout,
    })
    .expect("test client")
}

fn default_client(url_base: &str) -> TranscriptionClient {
    client(url_base, Duration::from_secs(5), true, "pt")
}

#[tokio::test]
async fn transcribes_audio_with_base64_input_zdr_and_language() {
    let reply = json!({
        "text": "Oi, queria saber se voces entregam amanha.",
        "language": "pt",
        "usage": {"seconds": 4.2, "cost": 0.000042}
    })
    .to_string();
    let server = Server::start(vec![Reply::ok(reply)]).await;
    let client = default_client(&server.url_base);

    let result = client
        .transcribe(AUDIO, "audio/ogg; codecs=opus")
        .await
        .expect("transcription");
    assert_eq!(
        result,
        Transcription {
            text: "Oi, queria saber se voces entregam amanha.".to_owned(),
            language: Some("pt".to_owned()),
            seconds: Some(4.2),
            cost_micros: Some(42),
        }
    );

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    let body = &requests[0];
    assert_eq!(body["model"], MODEL);
    assert_eq!(body["input_audio"]["data"], encode(AUDIO));
    assert_eq!(body["input_audio"]["format"], "ogg");
    assert_eq!(body["language"], "pt");
    assert_eq!(body["provider"]["zdr"], true);
    assert!(!body.to_string().contains(TEST_KEY));
}

#[tokio::test]
async fn omits_language_and_provider_when_not_configured_and_accepts_empty_response() {
    let server = Server::start(vec![Reply::ok(String::new())]).await;
    let client = client(&server.url_base, Duration::from_secs(5), false, "");

    let result = client
        .transcribe(AUDIO, "audio/mpeg")
        .await
        .expect("empty transcription");
    assert!(result.is_empty());
    assert_eq!(result.language, None);
    assert_eq!(result.seconds, None);
    assert_eq!(result.cost_micros, None);

    let body = &server.requests()[0];
    assert_eq!(body["input_audio"]["format"], "mp3");
    assert!(body.get("language").is_none());
    assert!(body.get("provider").is_none());
}

#[tokio::test]
async fn response_without_text_is_an_empty_transcription() {
    let server = Server::start(vec![Reply::ok(r#"{"usage":{"seconds":1.5}}"#.to_owned())]).await;
    let client = default_client(&server.url_base);
    let result = client
        .transcribe(AUDIO, "audio/wav")
        .await
        .expect("empty transcription");
    assert!(result.text.is_empty());
    assert_eq!(result.seconds, Some(1.5));
    assert_eq!(result.cost_micros, None);
}

#[tokio::test]
async fn maps_every_supported_mime_to_the_provider_format() {
    let cases = [
        ("audio/ogg", "ogg"),
        ("audio/mpeg", "mp3"),
        ("audio/mp4", "m4a"),
        ("audio/aac", "aac"),
        ("audio/wav", "wav"),
        ("audio/flac", "flac"),
        ("audio/webm", "webm"),
    ];
    let script = cases
        .iter()
        .map(|_| Reply::ok(r#"{"text":"ok"}"#.to_owned()))
        .collect();
    let server = Server::start(script).await;
    let client = default_client(&server.url_base);
    for (mime, _) in cases {
        let result = client.transcribe(AUDIO, mime).await.expect("transcription");
        assert_eq!(result.text, "ok");
    }
    let requests = server.requests();
    assert_eq!(requests.len(), cases.len());
    for (request, (_, expected)) in requests.iter().zip(cases) {
        assert_eq!(request["input_audio"]["format"], expected);
    }
}

#[tokio::test]
async fn unsupported_mime_is_refused_without_calling_the_provider() {
    let server = Server::start(vec![Reply::ok(r#"{"text":"ok"}"#.to_owned())]).await;
    let client = default_client(&server.url_base);
    let error = client
        .transcribe(AUDIO, "audio/amr")
        .await
        .expect_err("unsupported");
    assert!(matches!(error, TranscriptionError::UnsupportedFormat(_)));
    assert!(!error.is_retryable());
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn retryable_statuses_are_classified_and_not_repeated_by_the_client() {
    for status in [429, 500, 502, 503] {
        let server = Server::start(vec![Reply::error(status, "provider busy")]).await;
        let client = default_client(&server.url_base);
        let error = client
            .transcribe(AUDIO, "audio/ogg")
            .await
            .expect_err("provider error");
        match &error {
            TranscriptionError::Rejected {
                status: got,
                message,
            } => {
                assert_eq!(*got, status);
                assert!(message.contains("provider busy"), "{message}");
            }
            other => panic!("expected Rejected for {status}, got {other:?}"),
        }
        assert!(error.is_retryable(), "{status}");
        assert_eq!(server.requests().len(), 1, "{status}");
    }
}

#[tokio::test]
async fn definitive_statuses_are_refused_without_retry() {
    let statuses = [400, 401, 402, 403, 404, 422];
    let script = statuses
        .iter()
        .map(|status| Reply::error(*status, "request refused"))
        .collect();
    let server = Server::start(script).await;
    let client = default_client(&server.url_base);
    for status in statuses {
        let error = client
            .transcribe(AUDIO, "audio/ogg")
            .await
            .expect_err("provider error");
        match &error {
            TranscriptionError::Rejected {
                status: got,
                message,
            } => {
                assert_eq!(*got, status);
                assert!(message.contains("request refused"), "{message}");
            }
            other => panic!("expected Rejected for {status}, got {other:?}"),
        }
        assert!(!error.is_retryable(), "{status}");
    }
    assert_eq!(server.requests().len(), statuses.len());
}

#[tokio::test]
async fn provider_error_never_echoes_the_key_in_error_or_log() {
    let body = format!(r#"{{"error":{{"message":"invalid key {TEST_KEY}"}}}}"#);
    let server = Server::start(vec![Reply::error(401, &body)]).await;
    let client = default_client(&server.url_base);
    let error = client
        .transcribe(AUDIO, "audio/ogg")
        .await
        .expect_err("refused");
    assert!(!format!("{error} {error:?}").contains(TEST_KEY));
    match &error {
        TranscriptionError::Rejected { message, .. } => {
            assert!(message.contains("[hidden]"), "{message}");
        }
        other => panic!("expected Rejected, got {other:?}"),
    }
}

#[tokio::test]
async fn network_failure_is_retryable() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind port");
    let address = listener.local_addr().expect("address");
    drop(listener);
    let client = default_client(&format!("http://{address}/v1"));
    let error = client
        .transcribe(AUDIO, "audio/ogg")
        .await
        .expect_err("network failure");
    assert!(matches!(error, TranscriptionError::Network(_)), "{error:?}");
    assert!(error.is_retryable());
}

#[tokio::test]
async fn timed_out_attempt_is_retryable() {
    let server = Server::start(vec![
        Reply::ok(r#"{"text":"late"}"#.to_owned()).with_delay(Duration::from_secs(3)),
    ])
    .await;
    let client = client(&server.url_base, Duration::from_millis(200), true, "");
    let error = client
        .transcribe(AUDIO, "audio/ogg")
        .await
        .expect_err("timeout");
    assert!(
        matches!(error, TranscriptionError::TimedOut { .. }),
        "{error:?}"
    );
    assert!(error.is_retryable());
}

#[test]
fn configuration_errors_are_clear_and_not_retryable() {
    let config = TranscriptionConfig {
        url_base: "https://openrouter.ai/api/v1".to_owned(),
        key_env: "OPENROUTER_API_KEY".to_owned(),
        model: MODEL.to_owned(),
        max_seconds: 120,
        language: String::new(),
        zero_data_retention: true,
    };
    let built = TranscriptionClientConfig::from_config(&config, Secret::new(TEST_KEY.to_owned()))
        .expect("config");
    assert_eq!(built.timeout, Duration::from_secs(60));
    assert_eq!(built.url_base, "https://openrouter.ai/api/v1");
    assert_eq!(built.language, "");

    let missing_key = TranscriptionClient::new(TranscriptionClientConfig {
        key: Secret::new("  ".to_owned()),
        ..built.clone()
    })
    .err()
    .expect("empty key");
    assert!(matches!(missing_key, TranscriptionError::Configuration(_)));
    assert!(!missing_key.is_retryable());

    let bad_url = TranscriptionClient::new(TranscriptionClientConfig {
        url_base: "openrouter.ai/api/v1".to_owned(),
        ..built.clone()
    })
    .err()
    .expect("bad url");
    assert!(matches!(bad_url, TranscriptionError::Configuration(_)));

    let empty_model = TranscriptionClient::new(TranscriptionClientConfig {
        model: "  ".to_owned(),
        ..built
    })
    .err()
    .expect("empty model");
    assert!(matches!(empty_model, TranscriptionError::Configuration(_)));

    let missing_env = TranscriptionConfig {
        key_env: "POPH_TEST_TRANSCRIPTION_MISSING_VAR_XYZ".to_owned(),
        ..config
    };
    let error = TranscriptionClient::from_environment(&missing_env)
        .err()
        .expect("missing env");
    assert!(matches!(error, TranscriptionError::Configuration(_)));
    assert!(
        error
            .to_string()
            .contains("POPH_TEST_TRANSCRIPTION_MISSING_VAR_XYZ"),
        "{error}"
    );
}
