use std::sync::Arc;

use poph_types::{Counter, DomainResult, Gauge, Histogram, Registry};

#[derive(Debug, Clone)]
pub struct MetricsMatrix {
    pub cursor_age_seconds: Gauge,
    pub ready_rooms: Counter,
    pub mirrored_messages: Counter,
    pub mirrored_assets: Counter,
    pub responses_queued: Counter,
    pub responses_duplicated: Counter,
    pub responses_conversation_closed: Counter,
    pub rooms_unknown: Counter,
    pub asset_notices: Counter,
    pub transient_errors: Counter,
    pub definitive_errors: Counter,
    pub responses_429: Counter,
    pub attempts: Counter,
    pub isolated_messages: Counter,
    pub redacted_assets: Counter,
    pub assets_deleted: Counter,
    pub assets_expiry_deferred: Counter,
    pub assets_pending_expiry: Gauge,
    pub latency_synapse_seconds: Histogram,
}

impl MetricsMatrix {
    pub fn register(registry: &Registry) -> DomainResult<Self> {
        Ok(Self {
            cursor_age_seconds: registry.gauge(
                "poph_matrix_cursor_age_seconds",
                "Age, in seconds, of the oldest message not mirrored to Matrix yet.",
            )?,
            ready_rooms: registry.counter(
                "poph_matrix_ready_rooms_total",
                "Matrix rooms that became ready in this pass (created or completed).",
            )?,
            mirrored_messages: registry.counter(
                "poph_matrix_mirrored_messages_total",
                "Harness messages delivered to Synapse by the mirror.",
            )?,
            mirrored_assets: registry.counter(
                "poph_matrix_mirrored_assets_total",
                "Customer media delivered to the room by the mirror (image or file).",
            )?,
            responses_queued: registry.counter(
                "poph_matrix_responses_queued_total",
                "Attendant replies written for sending to the customer.",
            )?,
            responses_duplicated: registry.counter(
                "poph_matrix_responses_duplicated_total",
                "Synapse resends of an attendant reply that was already written.",
            )?,
            responses_conversation_closed: registry.counter(
                "poph_matrix_responses_conversation_closed_total",
                "Attendant replies whose conversation was closed: not sent to the customer.",
            )?,
            rooms_unknown: registry.counter(
                "poph_matrix_rooms_unknown_total",
                "Room events this Harness does not recognize: nothing was written.",
            )?,
            asset_notices: registry.counter(
                "poph_matrix_asset_notices_total",
                "Attendant media notices written in the room (file sending outside phase 1).",
            )?,
            transient_errors: registry.counter(
                "poph_matrix_transient_errors_total",
                "Synapse calls that failed transiently.",
            )?,
            definitive_errors: registry.counter(
                "poph_matrix_definitive_errors_total",
                "Synapse calls that failed for good.",
            )?,
            responses_429: registry.counter(
                "poph_matrix_responses_429_total",
                "429 responses (rate limit) from Synapse.",
            )?,
            attempts: registry.counter(
                "poph_matrix_attempts_total",
                "Synapse calls made by the mirror, including the ones that failed.",
            )?,
            isolated_messages: registry.counter(
                "poph_matrix_isolated_messages_total",
                "Messages isolated in matrix_failures after final failures or invalid format.",
            )?,
            redacted_assets: registry.counter(
                "poph_matrix_redacted_assets_total",
                "Media whose event was redacted in the room after the retention deadline.",
            )?,
            assets_deleted: registry.counter(
                "poph_matrix_assets_deleted_total",
                "Media whose file was deleted from the Synapse repository after the deadline.",
            )?,
            assets_expiry_deferred: registry.counter(
                "poph_matrix_assets_expiry_deferred_total",
                "Media the expiry deferred due to failure and will try again later.",
            )?,
            assets_pending_expiry: registry.gauge(
                "poph_matrix_assets_pending_expiry",
                "Expired media that still have a pending step (file in Synapse or event without redaction).",
            )?,
            latency_synapse_seconds: registry.histogram(
                "poph_matrix_latency_synapse_seconds",
                "Duration of each mirror operation against Synapse, in seconds.",
                &[0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0],
            )?,
        })
    }

    pub fn unregistered() -> Arc<Self> {
        let registry = Registry::new();
        let metrics = Self::register(&registry).unwrap_or_else(|error| {
            unreachable!("the Matrix module catalog records in an empty record: {error}")
        });
        Arc::new(metrics)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_registers_once_and_refuses_repeat_in_same_registry() {
        let registry = Registry::new();
        MetricsMatrix::register(&registry).expect("first record");
        assert!(MetricsMatrix::register(&registry).is_err());
    }

    #[test]
    fn names_follow_prefix_and_output_has_each_once() {
        let registry = Registry::new();
        let metrics = MetricsMatrix::register(&registry).expect("registra");
        metrics.mirrored_messages.increment(2);
        let text = registry.render();
        for name in [
            "poph_matrix_cursor_age_seconds",
            "poph_matrix_mirrored_messages_total",
            "poph_matrix_latency_synapse_seconds",
        ] {
            assert_eq!(
                text.matches(&format!("# HELP {name} ")).count(),
                1,
                "{name} must appear once"
            );
        }
        assert!(text.contains("poph_matrix_mirrored_messages_total 2\n"));
    }
}
