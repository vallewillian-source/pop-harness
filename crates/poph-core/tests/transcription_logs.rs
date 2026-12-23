#[path = "support/mod.rs"]
mod support;

use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use poph_core::llm::base64::encode;
use poph_core::transcription::{TranscriptionClient, TranscriptionClientConfig};
use poph_types::Secret;
use serde_json::json;
use support::*;

const AUDIO: &[u8] = b"OggS-secret-audio-bytes-XYZ-451";
const MODEL: &str = "openai/whisper-large-v3-turbo";
const SECRET_TEXT: &str = "TEXTO-TRANSCRITO-SEGREDO-XYZ-913";

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl io::Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().expect("lock").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn transcript_text_audio_and_key_stay_out_of_logs_and_errors() {
    let capture = Capture::default();
    let subscriber = tracing_subscriber::fmt()
        .json()
        .with_max_level(tracing::Level::DEBUG)
        .with_writer({
            let capture_writer = capture.clone();
            move || capture_writer.clone()
        })
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    tracing::callsite::rebuild_interest_cache();

    let success_body = json!({
        "text": SECRET_TEXT,
        "language": "pt",
        "usage": {"seconds": 3.0, "cost": 0.000025}
    })
    .to_string();
    let server = Server::start(vec![
        Reply::ok(success_body),
        Reply::error(
            400,
            &format!(r#"{{"error":{{"message":"bad key {TEST_KEY}"}}}}"#),
        ),
    ])
    .await;
    let client = TranscriptionClient::new(TranscriptionClientConfig {
        url_base: server.url_base.clone(),
        key: Secret::new(TEST_KEY.to_owned()),
        model: MODEL.to_owned(),
        language: "pt".to_owned(),
        zero_data_retention: true,
        timeout: Duration::from_secs(5),
    })
    .expect("client");

    let result = client
        .transcribe(AUDIO, "audio/ogg")
        .await
        .expect("transcription");
    assert_eq!(result.text, SECRET_TEXT);
    let error = client
        .transcribe(AUDIO, "audio/ogg")
        .await
        .expect_err("refused");

    let logs = String::from_utf8(capture.0.lock().expect("lock").clone()).expect("utf8");
    assert!(
        logs.contains("transcription response received"),
        "the success log was written: {logs}"
    );
    assert!(
        logs.contains("transcription request refused"),
        "the failure log was written: {logs}"
    );
    let encoded_audio = encode(AUDIO);
    let error_text = format!("{error} {error:?}");
    for forbidden in [TEST_KEY, SECRET_TEXT, encoded_audio.as_str()] {
        assert!(!logs.contains(forbidden), "leaked in the log: {forbidden}");
        assert!(
            !error_text.contains(forbidden),
            "leaked in the error: {forbidden}"
        );
    }
}
