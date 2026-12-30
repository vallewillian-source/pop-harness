use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use crate::error::{DomainError, DomainResult};

#[derive(Debug, Default)]
pub struct Registry {
    items: Mutex<Vec<Item>>,
}

#[derive(Debug)]
struct Item {
    name: &'static str,
    help: &'static str,
    kind: Kind,
}

#[derive(Debug)]
enum Kind {
    Counter(Arc<AtomicU64>),
    Gauge(Arc<AtomicI64>),
    Histogram(Arc<Mutex<State>>, Vec<f64>),
    LabeledCounter(
        Arc<Mutex<BTreeMap<Vec<String>, Arc<AtomicU64>>>>,
        Vec<&'static str>,
    ),
}

#[derive(Debug, Default)]
struct State {
    counts: Vec<u64>,
    sum: f64,
    total: u64,
}

#[derive(Debug, Clone)]
pub struct Counter(Arc<AtomicU64>);

#[derive(Debug, Clone)]
pub struct Gauge(Arc<AtomicI64>);

#[derive(Debug, Clone)]
pub struct LabeledCounter {
    name: &'static str,
    labels: Vec<&'static str>,
    series: Arc<Mutex<BTreeMap<Vec<String>, Arc<AtomicU64>>>>,
}

impl LabeledCounter {
    pub fn increment(&self, values: &[&str]) {
        self.add(values, 1);
    }

    pub fn add(&self, values: &[&str], amount: u64) {
        self.series_handle(values)
            .fetch_add(amount, Ordering::Relaxed);
    }

    pub fn declare(&self, values: &[&str]) {
        let _ = self.series_handle(values);
    }

    pub fn value(&self, values: &[&str]) -> u64 {
        self.series_handle(values).load(Ordering::Relaxed)
    }

    fn series_handle(&self, values: &[&str]) -> Arc<AtomicU64> {
        assert_eq!(
            values.len(),
            self.labels.len(),
            "metric {} expects {} label values",
            self.name,
            self.labels.len()
        );
        let key: Vec<String> = values.iter().map(|value| (*value).to_owned()).collect();
        let mut series = match self.series.lock() {
            Ok(guard) => guard,
            Err(poison) => poison.into_inner(),
        };
        Arc::clone(
            series
                .entry(key)
                .or_insert_with(|| Arc::new(AtomicU64::new(0))),
        )
    }
}

#[derive(Debug, Clone)]
pub struct Histogram {
    state: Arc<Mutex<State>>,
    limits: Vec<f64>,
}

impl Counter {
    pub fn increment(&self, n: u64) {
        self.0.fetch_add(n, Ordering::Relaxed);
    }

    pub fn value(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

impl Gauge {
    pub fn set(&self, value: i64) {
        self.0.store(value, Ordering::Relaxed);
    }

    pub fn value(&self) -> i64 {
        self.0.load(Ordering::Relaxed)
    }
}

impl Histogram {
    pub fn observe(&self, value: f64) {
        let mut state = match self.state.lock() {
            Ok(guard) => guard,
            Err(poison) => poison.into_inner(),
        };
        let position = self
            .limits
            .iter()
            .position(|limit| value <= *limit)
            .unwrap_or(self.limits.len());
        state.counts[position] += 1;
        state.sum += value;
        state.total += 1;
    }
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn counter(&self, name: &'static str, help: &'static str) -> DomainResult<Counter> {
        let value = Arc::new(AtomicU64::new(0));
        self.insert(name, help, Kind::Counter(Arc::clone(&value)))?;
        Ok(Counter(value))
    }

    pub fn gauge(&self, name: &'static str, help: &'static str) -> DomainResult<Gauge> {
        let value = Arc::new(AtomicI64::new(0));
        self.insert(name, help, Kind::Gauge(Arc::clone(&value)))?;
        Ok(Gauge(value))
    }

    pub fn labeled_counter(
        &self,
        name: &'static str,
        help: &'static str,
        labels: &[&'static str],
    ) -> DomainResult<LabeledCounter> {
        if labels.is_empty() || labels.iter().any(|label| !valid_label_name(label)) {
            return Err(invalid_metric(
                name,
                "labels must be non-empty and use lowercase letters, digits and _",
            ));
        }
        let mut unique = labels.to_vec();
        unique.sort_unstable();
        unique.dedup();
        if unique.len() != labels.len() {
            return Err(invalid_metric(name, "labels must be unique"));
        }
        let series = Arc::new(Mutex::new(BTreeMap::new()));
        self.insert(
            name,
            help,
            Kind::LabeledCounter(Arc::clone(&series), labels.to_vec()),
        )?;
        Ok(LabeledCounter {
            name,
            labels: labels.to_vec(),
            series,
        })
    }

    pub fn histogram(
        &self,
        name: &'static str,
        help: &'static str,
        limits: &[f64],
    ) -> DomainResult<Histogram> {
        if limits.is_empty() || limits.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(invalid_metric(
                name,
                "limits must be non-empty and increasing",
            ));
        }
        let state = Arc::new(Mutex::new(State {
            counts: vec![0; limits.len() + 1],
            sum: 0.0,
            total: 0,
        }));
        self.insert(
            name,
            help,
            Kind::Histogram(Arc::clone(&state), limits.to_vec()),
        )?;
        Ok(Histogram {
            state,
            limits: limits.to_vec(),
        })
    }

    pub fn render(&self) -> String {
        let items = match self.items.lock() {
            Ok(guard) => guard,
            Err(poison) => poison.into_inner(),
        };
        let mut output = String::new();
        for item in items.iter() {
            let _ = writeln!(output, "# HELP {} {}", item.name, item.help);
            match &item.kind {
                Kind::Counter(value) => {
                    let _ = writeln!(output, "# TYPE {} counter", item.name);
                    let _ = writeln!(output, "{} {}", item.name, value.load(Ordering::Relaxed));
                }
                Kind::Gauge(value) => {
                    let _ = writeln!(output, "# TYPE {} gauge", item.name);
                    let _ = writeln!(output, "{} {}", item.name, value.load(Ordering::Relaxed));
                }
                Kind::LabeledCounter(series, labels) => {
                    let _ = writeln!(output, "# TYPE {} counter", item.name);
                    let series = match series.lock() {
                        Ok(guard) => guard,
                        Err(poison) => poison.into_inner(),
                    };
                    for (values, count) in series.iter() {
                        let _ = write!(output, "{}{{", item.name);
                        for (index, (label, value)) in labels.iter().zip(values.iter()).enumerate()
                        {
                            if index > 0 {
                                let _ = write!(output, ",");
                            }
                            let _ = write!(output, "{}=\"{}\"", label, escape_label_value(value));
                        }
                        let _ = writeln!(output, "}} {}", count.load(Ordering::Relaxed));
                    }
                }
                Kind::Histogram(state, limits) => {
                    let _ = writeln!(output, "# TYPE {} histogram", item.name);
                    let state = match state.lock() {
                        Ok(guard) => guard,
                        Err(poison) => poison.into_inner(),
                    };
                    let mut accumulated = 0u64;
                    for (position, limit) in limits.iter().enumerate() {
                        accumulated += state.counts[position];
                        let _ = writeln!(
                            output,
                            "{}_bucket{{le=\"{}\"}} {}",
                            item.name, limit, accumulated
                        );
                    }
                    accumulated += state.counts[limits.len()];
                    let _ = writeln!(
                        output,
                        "{}_bucket{{le=\"+Inf\"}} {}",
                        item.name, accumulated
                    );
                    let _ = writeln!(output, "{}_sum {}", item.name, state.sum);
                    let _ = writeln!(output, "{}_count {}", item.name, state.total);
                }
            }
        }
        output
    }

    fn insert(&self, name: &'static str, help: &'static str, kind: Kind) -> DomainResult<()> {
        if !valid_name(name) {
            return Err(invalid_metric(
                name,
                "use the poph_ prefix and only lowercase letters, digits and _",
            ));
        }
        let mut items = match self.items.lock() {
            Ok(guard) => guard,
            Err(poison) => poison.into_inner(),
        };
        if items.iter().any(|item| item.name == name) {
            return Err(invalid_metric(name, "metric already registered"));
        }
        items.push(Item { name, help, kind });
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct BaseMetrics {
    pub process_memory_bytes: Gauge,
    pub loaded_agents: Gauge,
    pub active_conversations: Gauge,
    pub turn_queue: Gauge,
    pub outbox_queue: Gauge,
    pub step_latency_seconds: Histogram,
    pub llm_calls: Counter,
    pub llm_errors: Counter,
    pub jev_calls: Counter,
    pub jev_errors: Counter,
    pub evolution_calls: Counter,
    pub evolution_errors: Counter,
    pub tokens_total: Counter,
    pub harness_db_bytes: Gauge,
    pub rag_db_bytes: Gauge,
    pub avatars: AvatarMetrics,
    pub evolution_operations: EvolutionOperationMetrics,
    pub media: MediaMetrics,
    pub auto_close: AutoCloseMetrics,
}

pub const MEDIA_STORE_OPERATIONS: [&str; 6] =
    ["put", "get", "head_object", "head_bucket", "delete", "list"];

pub const MEDIA_OUTCOMES: [&str; 2] = ["ok", "error"];

pub const MEDIA_UPLOAD_SOURCES: [&str; 3] = ["console", "whatsapp", "reconciler"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaStoreOperation {
    Put,
    Get,
    HeadObject,
    HeadBucket,
    Delete,
    List,
}

impl MediaStoreOperation {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Put => "put",
            Self::Get => "get",
            Self::HeadObject => "head_object",
            Self::HeadBucket => "head_bucket",
            Self::Delete => "delete",
            Self::List => "list",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaOutcome {
    Ok,
    Error,
}

impl MediaOutcome {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Error => "error",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaUploadSource {
    Console,
    Inbound,
    Reconciler,
}

impl MediaUploadSource {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Console => "console",
            Self::Inbound => "whatsapp",
            Self::Reconciler => "reconciler",
        }
    }
}

pub const MEDIA_READING_OUTCOMES: [&str; 2] = ["ok", "failed"];

pub const MEDIA_READING_FAILURES: [&str; 7] = [
    "password",
    "damaged",
    "timeout",
    "too_large",
    "no_text",
    "unsupported",
    "dangerous",
];

pub const MEDIA_TRANSCRIPTION_OUTCOMES: [&str; 7] = [
    "ok",
    "empty",
    "failed",
    "too_long",
    "unsupported",
    "disabled",
    "none",
];

pub const MEDIA_TRANSCRIPTION_FAILURES: [&str; 9] = [
    "rate_limited",
    "server_error",
    "rejected",
    "timeout",
    "network",
    "invalid_response",
    "configuration",
    "blob",
    "unsupported_format",
];

#[derive(Debug, Clone)]
pub struct MediaMetrics {
    pub store_ops_total: LabeledCounter,
    pub uploads_total: LabeledCounter,
    pub pending_uploads: Gauge,
    pub reading_total: LabeledCounter,
    pub reading_failures_total: LabeledCounter,
    pub reading_duration_seconds: Histogram,
    pub transcription_total: LabeledCounter,
    pub transcription_failures_total: LabeledCounter,
    pub transcription_duration_seconds: Histogram,
    pub transcription_audio_seconds_total: Counter,
    pub transcription_cost_micros_total: Counter,
}

impl MediaMetrics {
    pub fn register(registration: &Registry) -> DomainResult<Self> {
        let store_ops_total = registration.labeled_counter(
            "poph_media_store_ops_total",
            "Media store operations by operation and outcome.",
            &["op", "outcome"],
        )?;
        let uploads_total = registration.labeled_counter(
            "poph_media_uploads_total",
            "Attachment uploads by source and outcome.",
            &["source", "outcome"],
        )?;
        let pending_uploads = registration.gauge(
            "poph_media_pending_uploads",
            "Attachments waiting to be uploaded to the media store.",
        )?;
        let reading_total = registration.labeled_counter(
            "poph_media_reading_total",
            "Document reading operations by outcome.",
            &["outcome"],
        )?;
        let reading_failures_total = registration.labeled_counter(
            "poph_media_reading_failures_total",
            "Document reading failures by reason.",
            &["reason"],
        )?;
        let reading_duration_seconds = registration.histogram(
            "poph_media_reading_duration_seconds",
            "Document reading duration, in seconds.",
            &[0.01, 0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0],
        )?;
        let transcription_total = registration.labeled_counter(
            "poph_media_transcription_total",
            "Audio transcription operations by outcome.",
            &["outcome"],
        )?;
        let transcription_failures_total = registration.labeled_counter(
            "poph_media_transcription_failures_total",
            "Audio transcription failures by reason.",
            &["reason"],
        )?;
        let transcription_duration_seconds = registration.histogram(
            "poph_media_transcription_duration_seconds",
            "Audio transcription duration, in seconds.",
            &[0.01, 0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 5.0, 10.0, 30.0, 60.0],
        )?;
        let transcription_audio_seconds_total = registration.counter(
            "poph_media_transcription_audio_seconds_total",
            "Seconds of audio sent for transcription.",
        )?;
        let transcription_cost_micros_total = registration.counter(
            "poph_media_transcription_cost_micros_total",
            "Reported transcription cost, in millionths of a dollar.",
        )?;
        let metrics = Self {
            store_ops_total,
            uploads_total,
            pending_uploads,
            reading_total,
            reading_failures_total,
            reading_duration_seconds,
            transcription_total,
            transcription_failures_total,
            transcription_duration_seconds,
            transcription_audio_seconds_total,
            transcription_cost_micros_total,
        };
        for operation in MEDIA_STORE_OPERATIONS {
            for outcome in MEDIA_OUTCOMES {
                metrics.store_ops_total.declare(&[operation, outcome]);
            }
        }
        for source in MEDIA_UPLOAD_SOURCES {
            for outcome in MEDIA_OUTCOMES {
                metrics.uploads_total.declare(&[source, outcome]);
            }
        }
        for outcome in MEDIA_READING_OUTCOMES {
            metrics.reading_total.declare(&[outcome]);
        }
        for reason in MEDIA_READING_FAILURES {
            metrics.reading_failures_total.declare(&[reason]);
        }
        for outcome in MEDIA_TRANSCRIPTION_OUTCOMES {
            metrics.transcription_total.declare(&[outcome]);
        }
        for reason in MEDIA_TRANSCRIPTION_FAILURES {
            metrics.transcription_failures_total.declare(&[reason]);
        }
        Ok(metrics)
    }

    pub fn store_op(&self, operation: MediaStoreOperation, outcome: MediaOutcome) {
        self.store_ops_total
            .increment(&[operation.label(), outcome.label()]);
    }

    pub fn upload(&self, source: MediaUploadSource, outcome: MediaOutcome) {
        self.uploads_total
            .increment(&[source.label(), outcome.label()]);
    }

    pub fn set_pending_uploads(&self, count: i64) {
        self.pending_uploads.set(count);
    }

    pub fn reading(&self, outcome: &'static str) {
        self.reading_total.increment(&[outcome]);
    }

    pub fn reading_failure(&self, reason: &'static str) {
        self.reading_failures_total.increment(&[reason]);
    }

    pub fn reading_duration(&self, seconds: f64) {
        self.reading_duration_seconds.observe(seconds);
    }

    pub fn transcription(&self, outcome: &'static str) {
        self.transcription_total.increment(&[outcome]);
    }

    pub fn transcription_failure(&self, reason: &'static str) {
        self.transcription_failures_total.increment(&[reason]);
    }

    pub fn transcription_duration(&self, seconds: f64) {
        self.transcription_duration_seconds.observe(seconds);
    }

    pub fn transcription_audio_seconds(&self, seconds: u64) {
        self.transcription_audio_seconds_total.increment(seconds);
    }

    pub fn transcription_cost_micros(&self, micros: u64) {
        self.transcription_cost_micros_total.increment(micros);
    }
}

#[derive(Debug, Clone)]
pub struct AutoCloseMetrics {
    pub conversations_total: Counter,
    pub cycles_total: Counter,
    pub cycle_failures_total: Counter,
    pub last_cycle_duration_seconds: Gauge,
}

impl AutoCloseMetrics {
    pub fn register(registration: &Registry) -> DomainResult<Self> {
        Ok(Self {
            conversations_total: registration.counter(
                "poph_auto_close_conversations_total",
                "Conversations closed automatically after customer inactivity.",
            )?,
            cycles_total: registration.counter(
                "poph_auto_close_cycles_total",
                "Automatic close cycles executed.",
            )?,
            cycle_failures_total: registration.counter(
                "poph_auto_close_cycle_failures_total",
                "Automatic close cycles that ended with at least one failure.",
            )?,
            last_cycle_duration_seconds: registration.gauge(
                "poph_auto_close_last_cycle_duration_seconds",
                "Duration of the last automatic close cycle, in seconds.",
            )?,
        })
    }
}

#[derive(Debug, Clone)]
pub struct AvatarMetrics {
    pub refresh_ready: Counter,
    pub refresh_same: Counter,
    pub refresh_absent: Counter,
    pub refresh_failed: Counter,
    pub refresh_skipped: Counter,
    pub cdn_downloads: Counter,
    pub route_200: Counter,
    pub route_304: Counter,
    pub route_404: Counter,
    pub route_other: Counter,
    pub queue_drops: Counter,
    pub evictions: Counter,
    pub stored_bytes: Gauge,
}

#[derive(Debug, Clone)]
pub struct EvolutionOperationMetrics {
    pub create_instance: Counter,
    pub create_instance_with_number: Counter,
    pub apply_instance_settings: Counter,
    pub owner_phone: Counter,
    pub connect: Counter,
    pub connection_state: Counter,
    pub list_instances: Counter,
    pub disconnect: Counter,
    pub delete_instance: Counter,
    pub set_webhook: Counter,
    pub send_text: Counter,
    pub send_reaction: Counter,
    pub find_reactions: Counter,
    pub find_messages: Counter,
    pub disable_webhook: Counter,
    pub send_attachment: Counter,
    pub send_presence: Counter,
    pub download_attachment: Counter,
    pub find_contact_picture: Counter,
    pub profile_picture_url: Counter,
    pub find_contacts: Counter,
    pub check_whatsapp_number: Counter,
    pub fetch_profile_status: Counter,
    pub fetch_business_profile: Counter,
}

impl AvatarMetrics {
    pub fn register(registration: &Registry) -> DomainResult<Self> {
        Ok(Self {
            refresh_ready: registration.counter(
                "poph_avatars_refresh_ready_total",
                "Avatar refreshes that stored a ready image.",
            )?,
            refresh_same: registration.counter(
                "poph_avatars_refresh_same_total",
                "Avatar refreshes that downloaded the same bytes already stored.",
            )?,
            refresh_absent: registration.counter(
                "poph_avatars_refresh_absent_total",
                "Avatar refreshes that found no picture.",
            )?,
            refresh_failed: registration.counter(
                "poph_avatars_refresh_failed_total",
                "Avatar refreshes that failed.",
            )?,
            refresh_skipped: registration.counter(
                "poph_avatars_refresh_skipped_total",
                "Avatar refresh requests skipped without an external call.",
            )?,
            cdn_downloads: registration.counter(
                "poph_avatars_cdn_downloads_total",
                "Avatar image downloads from the CDN.",
            )?,
            route_200: registration.counter(
                "poph_avatars_route_200_total",
                "Avatar route responses with status 200.",
            )?,
            route_304: registration.counter(
                "poph_avatars_route_304_total",
                "Avatar route responses with status 304.",
            )?,
            route_404: registration.counter(
                "poph_avatars_route_404_total",
                "Avatar route responses with status 404.",
            )?,
            route_other: registration.counter(
                "poph_avatars_route_other_total",
                "Avatar route responses with any other status.",
            )?,
            queue_drops: registration.counter(
                "poph_avatars_queue_drops_total",
                "Avatar refresh requests dropped by the queue.",
            )?,
            evictions: registration.counter(
                "poph_avatars_evictions_total",
                "Stored avatar entries evicted by quota.",
            )?,
            stored_bytes: registration
                .gauge("poph_avatars_stored_bytes", "Stored avatar bytes.")?,
        })
    }
}

impl EvolutionOperationMetrics {
    pub fn register(registration: &Registry) -> DomainResult<Self> {
        Ok(Self {
            create_instance: registration.counter(
                "poph_calls_evolution_create_instance_total",
                "Evolution calls for create_instance.",
            )?,
            create_instance_with_number: registration.counter(
                "poph_calls_evolution_create_instance_with_number_total",
                "Evolution calls for create_instance_with_number.",
            )?,
            apply_instance_settings: registration.counter(
                "poph_calls_evolution_apply_instance_settings_total",
                "Evolution calls for apply_instance_settings.",
            )?,
            owner_phone: registration.counter(
                "poph_calls_evolution_owner_phone_total",
                "Evolution calls for owner_phone.",
            )?,
            connect: registration.counter(
                "poph_calls_evolution_connect_total",
                "Evolution calls for connect.",
            )?,
            connection_state: registration.counter(
                "poph_calls_evolution_connection_state_total",
                "Evolution calls for connection_state.",
            )?,
            list_instances: registration.counter(
                "poph_calls_evolution_list_instances_total",
                "Evolution calls for list_instances.",
            )?,
            disconnect: registration.counter(
                "poph_calls_evolution_disconnect_total",
                "Evolution calls for disconnect.",
            )?,
            delete_instance: registration.counter(
                "poph_calls_evolution_delete_instance_total",
                "Evolution calls for delete.",
            )?,
            set_webhook: registration.counter(
                "poph_calls_evolution_set_webhook_total",
                "Evolution calls for set_webhook.",
            )?,
            send_text: registration.counter(
                "poph_calls_evolution_send_text_total",
                "Evolution calls for send_text.",
            )?,
            send_reaction: registration.counter(
                "poph_calls_evolution_send_reaction_total",
                "Evolution calls for send_reaction.",
            )?,
            find_reactions: registration.counter(
                "poph_calls_evolution_find_reactions_total",
                "Evolution calls for find_reactions.",
            )?,
            find_messages: registration.counter(
                "poph_calls_evolution_find_messages_total",
                "Evolution calls for find_messages.",
            )?,
            disable_webhook: registration.counter(
                "poph_calls_evolution_disable_webhook_total",
                "Evolution calls for disable_webhook.",
            )?,
            send_attachment: registration.counter(
                "poph_calls_evolution_send_attachment_total",
                "Evolution calls for send_attachment.",
            )?,
            send_presence: registration.counter(
                "poph_calls_evolution_send_presence_total",
                "Evolution calls for send_presence.",
            )?,
            download_attachment: registration.counter(
                "poph_calls_evolution_download_attachment_total",
                "Evolution calls for download_attachment.",
            )?,
            find_contact_picture: registration.counter(
                "poph_calls_evolution_find_contact_picture_total",
                "Evolution calls for findContacts.",
            )?,
            profile_picture_url: registration.counter(
                "poph_calls_evolution_profile_picture_url_total",
                "Evolution calls for fetchProfilePictureUrl.",
            )?,
            find_contacts: registration.counter(
                "poph_calls_evolution_find_contacts_total",
                "Evolution calls for findContacts.",
            )?,
            check_whatsapp_number: registration.counter(
                "poph_calls_evolution_check_whatsapp_number_total",
                "Evolution calls for whatsappNumbers.",
            )?,
            fetch_profile_status: registration.counter(
                "poph_calls_evolution_fetch_profile_status_total",
                "Evolution calls for fetchProfile.",
            )?,
            fetch_business_profile: registration.counter(
                "poph_calls_evolution_fetch_business_profile_total",
                "Reserved counter for Evolution business profile calls.",
            )?,
        })
    }
}

impl BaseMetrics {
    pub fn register(registration: &Registry) -> DomainResult<Self> {
        Ok(Self {
            process_memory_bytes: registration.gauge(
                "poph_process_memory_bytes",
                "Resident memory of the process, in bytes.",
            )?,
            loaded_agents: registration.gauge(
                "poph_agents_loaded",
                "Agents with configuration loaded in memory.",
            )?,
            active_conversations: registration.gauge(
                "poph_conversations_active",
                "Conversations with an active actor.",
            )?,
            turn_queue: registration.gauge("poph_turn_queue", "Turns waiting in the queue.")?,
            outbox_queue: registration
                .gauge("poph_output_queue", "Messages waiting to be sent.")?,
            step_latency_seconds: registration.histogram(
                "poph_latency_step_seconds",
                "Latency of each turn step, in seconds.",
                &[0.001, 0.005, 0.01, 0.05, 0.1, 0.5, 1.0, 5.0, 10.0, 30.0],
            )?,
            llm_calls: registration.counter("poph_calls_llm_total", "Calls to the LLM.")?,
            llm_errors: registration
                .counter("poph_errors_llm_total", "Errors in the calls to the LLM.")?,
            jev_calls: registration.counter("poph_calls_jev_total", "Calls to Jev.")?,
            jev_errors: registration
                .counter("poph_errors_jev_total", "Errors in the calls to Jev.")?,
            evolution_calls: registration
                .counter("poph_calls_evolution_total", "Calls to Evolution.")?,
            evolution_errors: registration.counter(
                "poph_errors_evolution_total",
                "Errors in the calls to Evolution.",
            )?,
            tokens_total: registration
                .counter("poph_tokens_total", "Tokens consumed (input and output).")?,
            harness_db_bytes: registration
                .gauge("poph_harness_db_bytes", "Size of harness.db, in bytes.")?,
            rag_db_bytes: registration.gauge("poph_rag_db_bytes", "Size of rag.db, in bytes.")?,
            avatars: AvatarMetrics::register(registration)?,
            evolution_operations: EvolutionOperationMetrics::register(registration)?,
            media: MediaMetrics::register(registration)?,
            auto_close: AutoCloseMetrics::register(registration)?,
        })
    }
}

fn valid_name(name: &str) -> bool {
    name.starts_with("poph_")
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn valid_label_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    (first.is_ascii_lowercase() || first == b'_')
        && bytes.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn escape_label_value(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '\\' => escaped.push_str("\\\\"),
            '"' => escaped.push_str("\\\""),
            '\n' => escaped.push_str("\\n"),
            other => escaped.push(other),
        }
    }
    escaped
}

fn invalid_metric(name: &'static str, reason: &str) -> DomainError {
    DomainError::Validation {
        field: "metric",
        reason: format!("{name}: {reason}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counter_and_gauge_show_in_text() {
        let registration = Registry::new();
        let calls = registration
            .counter("poph_calls_llm_total", "Calls to the LLM.")
            .expect("registers");
        let conversations = registration
            .gauge("poph_conversations_active", "Active conversations.")
            .expect("registers");
        calls.increment(2);
        calls.increment(1);
        conversations.set(7);
        conversations.set(5);
        let text = registration.render();
        assert!(text.contains("# TYPE poph_calls_llm_total counter\npoph_calls_llm_total 3\n"));
        assert!(
            text.contains("# TYPE poph_conversations_active gauge\npoph_conversations_active 5\n")
        );
    }

    #[test]
    fn histogram_accumulates_buckets_in_prometheus() {
        let registration = Registry::new();
        let latency = registration
            .histogram("poph_test_latency_seconds", "Test.", &[0.1, 1.0])
            .expect("registers");
        latency.observe(0.05);
        latency.observe(0.5);
        latency.observe(3.0);
        let text = registration.render();
        assert!(text.contains("poph_test_latency_seconds_bucket{le=\"0.1\"} 1\n"));
        assert!(text.contains("poph_test_latency_seconds_bucket{le=\"1\"} 2\n"));
        assert!(text.contains("poph_test_latency_seconds_bucket{le=\"+Inf\"} 3\n"));
        assert!(text.contains("poph_test_latency_seconds_count 3\n"));
    }

    #[test]
    fn repeated_or_odd_metric_name_is_rejected() {
        let registration = Registry::new();
        registration
            .counter("poph_x_total", "Test.")
            .expect("first registration");
        assert!(registration.counter("poph_x_total", "Other.").is_err());
        assert!(registration.counter("calls", "No prefix.").is_err());
        assert!(
            registration
                .counter("poph_Uppercase", "Not allowed.")
                .is_err()
        );
    }

    #[test]
    fn base_catalog_registers_without_conflict() {
        let registration = Registry::new();
        let base = BaseMetrics::register(&registration).expect("catalogue registers");
        base.llm_calls.increment(1);
        base.step_latency_seconds.observe(0.002);
        let text = registration.render();
        assert!(text.contains("poph_calls_llm_total 1"));
        assert!(text.contains("poph_latency_step_seconds_count 1"));
    }
}

#[cfg(test)]
mod media_metrics_tests {
    use super::*;

    #[test]
    fn labeled_counter_renders_labels_and_escapes_values() {
        let registration = Registry::new();
        let counter = registration
            .labeled_counter("poph_test_ops_total", "Test.", &["op", "outcome"])
            .expect("registers");
        counter.declare(&["put", "ok"]);
        counter.increment(&["put", "ok"]);
        counter.increment(&["put", "ok"]);
        counter.increment(&["get", "error"]);
        assert_eq!(counter.value(&["put", "ok"]), 2);
        assert_eq!(counter.value(&["get", "error"]), 1);
        let text = registration.render();
        assert!(text.contains("# TYPE poph_test_ops_total counter\n"));
        assert!(text.contains("poph_test_ops_total{op=\"get\",outcome=\"error\"} 1\n"));
        assert!(text.contains("poph_test_ops_total{op=\"put\",outcome=\"ok\"} 2\n"));

        let messages = registration
            .labeled_counter("poph_test_messages_total", "Test.", &["kind"])
            .expect("registers");
        messages.increment(&["a\"b\\c\nd"]);
        let text = registration.render();
        assert!(text.contains("poph_test_messages_total{kind=\"a\\\"b\\\\c\\nd\"} 1\n"));
    }

    #[test]
    fn labeled_counter_rejects_bad_label_names() {
        let registration = Registry::new();
        assert!(registration.counter("poph_x_total", "Test.").is_ok());
        assert!(
            registration
                .labeled_counter("poph_bad_labels_total", "Test.", &[])
                .is_err()
        );
        assert!(
            registration
                .labeled_counter("poph_bad_labels_total", "Test.", &["Op"])
                .is_err()
        );
        assert!(
            registration
                .labeled_counter("poph_bad_labels_total", "Test.", &["op", "op"])
                .is_err()
        );
        assert!(
            registration
                .labeled_counter("poph_x_total", "Test.", &["op"])
                .is_err()
        );
    }

    #[test]
    fn media_catalog_registers_its_series() {
        let registration = Registry::new();
        let metrics = MediaMetrics::register(&registration).expect("registers");
        let text = registration.render();
        assert!(text.contains("# TYPE poph_media_store_ops_total counter\n"));
        assert!(text.contains("# TYPE poph_media_uploads_total counter\n"));
        assert!(text.contains("# TYPE poph_media_pending_uploads gauge\n"));
        assert!(text.contains("poph_media_store_ops_total{op=\"put\",outcome=\"ok\"} 0\n"));
        assert!(
            text.contains("poph_media_store_ops_total{op=\"head_bucket\",outcome=\"error\"} 0\n")
        );
        assert!(text.contains("poph_media_uploads_total{source=\"whatsapp\",outcome=\"ok\"} 0\n"));

        metrics.store_op(MediaStoreOperation::HeadBucket, MediaOutcome::Ok);
        metrics.store_op(MediaStoreOperation::Put, MediaOutcome::Error);
        metrics.upload(MediaUploadSource::Console, MediaOutcome::Ok);
        metrics.upload(MediaUploadSource::Inbound, MediaOutcome::Error);
        metrics.upload(MediaUploadSource::Reconciler, MediaOutcome::Ok);
        metrics.set_pending_uploads(7);
        let text = registration.render();
        assert!(text.contains("poph_media_store_ops_total{op=\"head_bucket\",outcome=\"ok\"} 1\n"));
        assert!(text.contains("poph_media_store_ops_total{op=\"put\",outcome=\"error\"} 1\n"));
        assert!(text.contains("poph_media_uploads_total{source=\"console\",outcome=\"ok\"} 1\n"));
        assert!(
            text.contains("poph_media_uploads_total{source=\"whatsapp\",outcome=\"error\"} 1\n")
        );
        assert!(
            text.contains("poph_media_uploads_total{source=\"reconciler\",outcome=\"ok\"} 1\n")
        );
        assert!(text.contains("poph_media_pending_uploads 7\n"));
    }

    #[test]
    fn media_processing_metrics_render_quantity_duration_cost_and_failures() {
        let registration = Registry::new();
        let metrics = MediaMetrics::register(&registration).expect("registers");
        let text = registration.render();
        assert!(text.contains("poph_media_reading_total{outcome=\"ok\"} 0\n"));
        assert!(text.contains("poph_media_reading_failures_total{reason=\"password\"} 0\n"));
        assert!(text.contains("poph_media_transcription_total{outcome=\"disabled\"} 0\n"));
        assert!(text.contains("poph_media_transcription_failures_total{reason=\"timeout\"} 0\n"));
        assert!(text.contains("# TYPE poph_media_reading_duration_seconds histogram\n"));
        assert!(text.contains("# TYPE poph_media_transcription_duration_seconds histogram\n"));

        metrics.reading("ok");
        metrics.reading_failure("password");
        metrics.reading_duration(0.2);
        metrics.transcription("ok");
        metrics.transcription_failure("rate_limited");
        metrics.transcription_duration(1.5);
        metrics.transcription_audio_seconds(4);
        metrics.transcription_cost_micros(42);
        let text = registration.render();
        assert!(text.contains("poph_media_reading_total{outcome=\"ok\"} 1\n"));
        assert!(text.contains("poph_media_reading_failures_total{reason=\"password\"} 1\n"));
        assert!(text.contains("poph_media_reading_duration_seconds_count 1\n"));
        assert!(text.contains("poph_media_transcription_total{outcome=\"ok\"} 1\n"));
        assert!(
            text.contains("poph_media_transcription_failures_total{reason=\"rate_limited\"} 1\n")
        );
        assert!(text.contains("poph_media_transcription_duration_seconds_count 1\n"));
        assert!(text.contains("poph_media_transcription_audio_seconds_total 4\n"));
        assert!(text.contains("poph_media_transcription_cost_micros_total 42\n"));
    }

    #[test]
    fn base_catalog_registers_auto_close_metrics() {
        let registration = Registry::new();
        let base = BaseMetrics::register(&registration).expect("catalogue registers");
        base.auto_close.conversations_total.increment(3);
        base.auto_close.cycles_total.increment(2);
        base.auto_close.cycle_failures_total.increment(1);
        base.auto_close.last_cycle_duration_seconds.set(4);
        let text = registration.render();
        assert!(text.contains("# TYPE poph_auto_close_conversations_total counter\n"));
        assert!(text.contains("# TYPE poph_auto_close_cycles_total counter\n"));
        assert!(text.contains("# TYPE poph_auto_close_cycle_failures_total counter\n"));
        assert!(text.contains("# TYPE poph_auto_close_last_cycle_duration_seconds gauge\n"));
        assert!(text.contains("poph_auto_close_conversations_total 3\n"));
        assert!(text.contains("poph_auto_close_cycles_total 2\n"));
        assert!(text.contains("poph_auto_close_cycle_failures_total 1\n"));
        assert!(text.contains("poph_auto_close_last_cycle_duration_seconds 4\n"));
    }

    #[test]
    fn base_catalog_keeps_avatars_and_adds_media() {
        let registration = Registry::new();
        let base = BaseMetrics::register(&registration).expect("catalogue registers");
        base.avatars.refresh_ready.increment(1);
        base.media
            .upload(MediaUploadSource::Console, MediaOutcome::Ok);
        let text = registration.render();
        assert!(text.contains("poph_avatars_refresh_ready_total 1\n"));
        assert!(text.contains("poph_media_uploads_total{source=\"console\",outcome=\"ok\"} 1\n"));
        assert!(text.contains("poph_avatars_stored_bytes 0\n"));
    }
}
