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
    pub send_attachment: Counter,
    pub send_presence: Counter,
    pub download_attachment: Counter,
    pub find_contact_picture: Counter,
    pub profile_picture_url: Counter,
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
        })
    }
}

fn valid_name(name: &str) -> bool {
    name.starts_with("poph_")
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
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
