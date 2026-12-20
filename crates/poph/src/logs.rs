use std::io;

use poph_types::{AgentId, ConversationId, Format, LogConfig, OrgId, TurnId};
use thiserror::Error;
use tracing::{Dispatch, Span};
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::prelude::*;
use tracing_subscriber::{EnvFilter, Registry};

pub const VAR_RUST_LOG: &str = "RUST_LOG";

#[derive(Debug, Error)]
pub enum LogError {
    #[error("invalid log level ({value}): {reason}")]
    Filter { value: String, reason: String },
    #[error("could not start the logs: {0}")]
    Start(String),
}

pub fn start(config: &LogConfig, rust_log: Option<&str>) -> Result<(), LogError> {
    let source = rust_log
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(config.level.as_str());
    let source = if source.contains("ort=") {
        source.to_owned()
    } else {
        format!("{source},ort=warn")
    };
    let filter = parse_filter(&source)?;
    let assinante = build(config.format, filter, io::stderr);
    tracing::dispatcher::set_global_default(assinante)
        .map_err(|error| LogError::Start(error.to_string()))
}

pub fn build<W>(format: Format, filter: EnvFilter, writer: W) -> Dispatch
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    let allow = filter_fn(poph_server::mcp::allow_log_event);
    match format {
        Format::Legible => Dispatch::new(
            Registry::default().with(filter).with(
                tracing_subscriber::fmt::layer()
                    .with_writer(writer)
                    .with_ansi(false)
                    .with_filter(allow),
            ),
        ),
        Format::Json => Dispatch::new(
            Registry::default().with(filter).with(
                tracing_subscriber::fmt::layer()
                    .json()
                    .with_writer(writer)
                    .with_filter(allow),
            ),
        ),
    }
}

#[allow(dead_code)]
pub fn turn_context(
    org: OrgId,
    agent: AgentId,
    conversation: ConversationId,
    turn: TurnId,
) -> Span {
    tracing::info_span!(
        "turn",
        org = %org,
        agent = %agent,
        conversation = %conversation,
        turn = %turn
    )
}

fn parse_filter(level: &str) -> Result<EnvFilter, LogError> {
    EnvFilter::try_new(level).map_err(|error| LogError::Filter {
        value: level.to_owned(),
        reason: error.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    use poph_types::Sensitive;

    use super::*;

    #[derive(Clone, Default)]
    struct Capture(Arc<Mutex<Vec<u8>>>);

    impl Capture {
        fn text(&self) -> String {
            String::from_utf8_lossy(&self.0.lock().expect("trava")).into_owned()
        }
    }

    impl Write for Capture {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().expect("trava").extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn capture_with(format: Format, level: &str) -> (Dispatch, Capture) {
        let capture = Capture::default();
        let handle = capture.clone();
        let dispatch = build(format, parse_filter(level).expect("filtro"), move || {
            handle.clone()
        });
        (dispatch, capture)
    }

    #[test]
    fn turn_span_carries_org_agent_conversation_and_turn_in_json() {
        let (dispatch, capture) = capture_with(Format::Json, "info");
        let org = OrgId::generate();
        let agent = AgentId::generate();
        let conversation = ConversationId::generate();
        let turn = TurnId::generate();
        tracing::dispatcher::with_default(&dispatch, || {
            let span = turn_context(org, agent, conversation, turn);
            let _inside = span.enter();
            tracing::info!("turno iniciado");
        });
        let output = capture.text();
        assert!(output.contains(&org.to_string()), "missing org: {output}");
        assert!(
            output.contains(&agent.to_string()),
            "missing agent: {output}"
        );
        assert!(
            output.contains(&conversation.to_string()),
            "missing conversation: {output}"
        );
        assert!(output.contains(&turn.to_string()), "missing turn: {output}");
        for line in output.lines() {
            serde_json::from_str::<serde_json::Value>(line)
                .unwrap_or_else(|error| panic!("log line is not valid JSON ({error}): {line}"));
        }
    }

    #[test]
    fn readable_format_also_shows_context() {
        let (dispatch, capture) = capture_with(Format::Legible, "info");
        let org = OrgId::generate();
        tracing::dispatcher::with_default(&dispatch, || {
            let span = turn_context(
                org,
                AgentId::generate(),
                ConversationId::generate(),
                TurnId::generate(),
            );
            let _inside = span.enter();
            tracing::info!("test event");
        });
        assert!(capture.text().contains(&org.to_string()));
    }

    #[test]
    fn sensitive_value_never_appears_in_log() {
        let (dispatch, capture) = capture_with(Format::Json, "trace");
        tracing::dispatcher::with_default(&dispatch, || {
            let content = Sensitive::new("private-client-text-42".to_owned());
            tracing::info!(content = %content, "message received");
            tracing::debug!(content = ?content, "debug");
        });
        let output = capture.text();
        assert!(output.contains("message received"));
        assert!(
            !output.contains("private-client-text-42"),
            "leaked: {output}"
        );
    }

    #[test]
    fn level_filters_events_below_it() {
        let (dispatch, capture) = capture_with(Format::Legible, "warn");
        tracing::dispatcher::with_default(&dispatch, || {
            tracing::info!("must not appear");
            tracing::warn!("must appear");
        });
        let output = capture.text();
        assert!(!output.contains("must not appear"));
        assert!(output.contains("must appear"));
    }

    #[test]
    fn rmcp_payload_events_are_suppressed_even_at_trace() {
        let (dispatch, capture) = capture_with(Format::Legible, "trace");
        tracing::dispatcher::with_default(&dispatch, || {
            tracing::trace!(
                target: "rmcp::service",
                marker = "payload-private-42",
                "received request payload"
            );
            tracing::warn!(
                target: "rmcp::service",
                marker = "warn-visible",
                "response error"
            );
            tracing::trace!(target: "poph_server::test", "own trace visible");
        });
        let output = capture.text();
        assert!(!output.contains("payload-private-42"), "{output}");
        assert!(output.contains("warn-visible"), "{output}");
        assert!(output.contains("own trace visible"), "{output}");
    }

    #[test]
    fn invalid_level_is_refused_with_value() {
        match parse_filter("poph=supremo") {
            Err(LogError::Filter { value, .. }) => assert_eq!(value, "poph=supremo"),
            other => panic!("expected filter error, got {other:?}"),
        }
    }
}
