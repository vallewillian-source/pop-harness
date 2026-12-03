use std::sync::{Arc, Mutex};

use poph_flows::Metrics as CacheMetrics;
use poph_types::{Counter, DomainResult, Gauge, Registry};

#[derive(Debug, Clone)]
pub struct FlowMetrics {
    pub cache_hits: Counter,
    pub cache_errors: Counter,
    pub cache_loads: Counter,
    pub cache_waits: Counter,
    pub evictions: Counter,
    pub protected_in_use: Counter,
    pub uncached_revisions: Counter,
    pub cached_revisions: Gauge,
    pub revisions_in_use: Gauge,
    pub cache_bytes: Gauge,
    pub started_executions: Counter,
    pub completed_executions: Counter,
    pub abandoned_executions: Counter,
    pub failed_executions: Counter,
    pub g9_started: Counter,
    pub g9_none: Counter,
    pub g9_below_threshold: Counter,
    pub g9_fallback: Counter,
    pub pending_effects: Counter,
    pub sent_effects: Counter,
    pub failed_effects: Counter,
    pub rule_errors: Counter,
    last_cache: Arc<Mutex<CacheMetrics>>,
}

impl FlowMetrics {
    pub fn register(registry: &Registry) -> DomainResult<Self> {
        Ok(Self {
            cache_hits: registry.counter(
                "poph_flows_cache_hits_total",
                "Flow revision lookups served from the cache.",
            )?,
            cache_errors: registry.counter(
                "poph_flows_cache_errors_total",
                "Flow revision lookups that did not find the revision ready in the cache.",
            )?,
            cache_loads: registry.counter(
                "poph_flows_cache_loads_total",
                "Flow revisions compiled from the script (one compilation each).",
            )?,
            cache_waits: registry.counter(
                "poph_flows_cache_waits_total",
                "Lookups that waited for the compilation of another lookup of the same revision.",
            )?,
            evictions: registry.counter(
                "poph_flows_evictions_total",
                "Flow revisions evicted from the cache for lack of space.",
            )?,
            protected_in_use: registry.counter(
                "poph_flows_cache_in_use_saved_total",
                "Revisions in use that were not evicted because someone still holds them.",
            )?,
            uncached_revisions: registry.counter(
                "poph_flows_cache_not_cached_total",
                "Compiled revisions that did not fit the cap and were not kept.",
            )?,
            cached_revisions: registry.gauge(
                "poph_flows_revisions_in_cache",
                "Flow revisions stored in the cache now.",
            )?,
            revisions_in_use: registry.gauge(
                "poph_flows_revisions_in_use",
                "Stored flow revisions that someone is using now.",
            )?,
            cache_bytes: registry.gauge(
                "poph_flows_cache_bytes",
                "Estimated weight, in bytes, of the flow revisions stored in the cache.",
            )?,
            started_executions: registry.counter(
                "poph_flows_executions_started_total",
                "Flow executions started.",
            )?,
            completed_executions: registry.counter(
                "poph_flows_executions_completed_total",
                "Flow executions that reached an end.",
            )?,
            abandoned_executions: registry.counter(
                "poph_flows_executions_abandoned_total",
                "Flow executions abandoned.",
            )?,
            failed_executions: registry.counter(
                "poph_flows_executions_failures_total",
                "Flow executions that stopped in failure (decision in a cycle, jump cap or a rule that does not evaluate).",
            )?,
            g9_started: registry.counter(
                "poph_flows_g9_started_total",
                "G9 decisions that started a flow.",
            )?,
            g9_none: registry.counter(
                "poph_flows_g9_none_total",
                "G9 decisions in which Jev answered that no flow fits.",
            )?,
            g9_below_threshold: registry.counter(
                "poph_flows_g9_below_threshold_total",
                "G9 decisions with confidence or margin below the threshold: nothing starts.",
            )?,
            g9_fallback: registry.counter(
                "poph_flows_g9_fallback_total",
                "G9 decisions that fell back to the LLM because Jev failed.",
            )?,
            pending_effects: registry.counter(
                "poph_flows_effects_pending_total",
                "Flow effects that entered the pending state.",
            )?,
            sent_effects: registry.counter(
                "poph_flows_effects_sent_total",
                "Flow effects that entered the sent state.",
            )?,
            failed_effects: registry.counter(
                "poph_flows_effects_failures_total",
                "Flow effects that entered the failed state, after the attempt limit.",
            )?,
            rule_errors: registry.counter(
                "poph_flows_rule_errors_total",
                "Flow rule evaluations that failed.",
            )?,
            last_cache: Arc::new(Mutex::new(CacheMetrics::default())),
        })
    }

    pub fn execution_metrics(&self) -> poph_store::metrics::ExecutionMetrics {
        poph_store::metrics::ExecutionMetrics {
            started: self.started_executions.clone(),
            completed: self.completed_executions.clone(),
            abandoned: self.abandoned_executions.clone(),
            failures: self.failed_executions.clone(),
            rule_errors: self.rule_errors.clone(),
        }
    }

    pub fn sync_cache(&self, current: CacheMetrics) {
        let mut last = self
            .last_cache
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let previous = *last;
        *last = current;
        self.cache_hits
            .increment(delta(current.hits, previous.hits));
        self.cache_errors
            .increment(delta(current.misses, previous.misses));
        self.cache_loads
            .increment(delta(current.loads, previous.loads));
        self.cache_waits
            .increment(delta(current.waits, previous.waits));
        self.evictions
            .increment(delta(current.evictions, previous.evictions));
        self.protected_in_use
            .increment(delta(current.in_use_spared, previous.in_use_spared));
        self.uncached_revisions
            .increment(delta(current.not_cached, previous.not_cached));
        self.cached_revisions
            .set(i64::try_from(current.entries).unwrap_or(i64::MAX));
        self.revisions_in_use
            .set(i64::try_from(current.in_use).unwrap_or(i64::MAX));
        self.cache_bytes
            .set(i64::try_from(current.bytes).unwrap_or(i64::MAX));
    }
}

fn delta(current: u64, previous: u64) -> u64 {
    current.saturating_sub(previous)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_duplicate_registration() {
        let registry = Registry::new();
        FlowMetrics::register(&registry).expect("first record");
        assert!(FlowMetrics::register(&registry).is_err());
    }

    #[test]
    fn each_series_appears_once_with_module_prefix() {
        let registry = Registry::new();
        let _ = FlowMetrics::register(&registry).expect("registra");
        let text = registry.render();
        let names: Vec<&str> = text
            .lines()
            .filter_map(|line| line.strip_prefix("# TYPE "))
            .filter_map(|rest| rest.split(' ').next())
            .collect();
        assert!(!names.is_empty());
        for name in &names {
            assert!(
                name.starts_with("poph_flows_"),
                "{name} without the module prefix"
            );
            assert_eq!(
                text.matches(&format!("# HELP {name} ")).count(),
                1,
                "{name} must appear once"
            );
        }
        assert!(!text.contains('{'), "series without labels: {text}");
    }

    #[test]
    fn cache_deltas_update_counters() {
        let registry = Registry::new();
        let metrics = FlowMetrics::register(&registry).expect("registra");
        metrics.sync_cache(CacheMetrics {
            hits: 3,
            loads: 2,
            misses: 2,
            entries: 2,
            bytes: 4096,
            ..CacheMetrics::default()
        });
        metrics.sync_cache(CacheMetrics {
            hits: 5,
            loads: 2,
            misses: 2,
            evictions: 1,
            entries: 1,
            bytes: 2048,
            ..CacheMetrics::default()
        });
        assert_eq!(metrics.cache_hits.value(), 5);
        assert_eq!(metrics.cache_loads.value(), 2);
        assert_eq!(metrics.evictions.value(), 1);
        assert_eq!(metrics.cached_revisions.value(), 1);
        assert_eq!(metrics.cache_bytes.value(), 2048);
        let text = registry.render();
        assert!(text.contains("poph_flows_cache_hits_total 5\n"), "{text}");
        assert!(text.contains("poph_flows_evictions_total 1\n"), "{text}");
    }

    #[test]
    fn reading_twice_does_not_double_count() {
        let registry = Registry::new();
        let metrics = FlowMetrics::register(&registry).expect("registra");
        let reading = CacheMetrics {
            hits: 7,
            ..CacheMetrics::default()
        };
        metrics.sync_cache(reading);
        metrics.sync_cache(reading);
        metrics.sync_cache(reading);
        assert_eq!(metrics.cache_hits.value(), 7);
    }
}
