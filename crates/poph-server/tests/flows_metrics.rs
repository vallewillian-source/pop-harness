use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use poph_flows::{Limits, RevisionKey, compile};
use poph_server::ServerState;
use poph_store::Store;
use poph_types::HarnessConfig;

const FLOW: &str = include_str!("../../../tests/flows/examples/schedule_visit.star");

const SERIES: [&str; 22] = [
    "poph_flows_cache_hits_total",
    "poph_flows_cache_errors_total",
    "poph_flows_cache_loads_total",
    "poph_flows_cache_waits_total",
    "poph_flows_evictions_total",
    "poph_flows_cache_in_use_saved_total",
    "poph_flows_cache_not_cached_total",
    "poph_flows_revisions_in_cache",
    "poph_flows_revisions_in_use",
    "poph_flows_cache_bytes",
    "poph_flows_executions_started_total",
    "poph_flows_executions_completed_total",
    "poph_flows_executions_abandoned_total",
    "poph_flows_executions_failures_total",
    "poph_flows_g9_started_total",
    "poph_flows_g9_none_total",
    "poph_flows_g9_below_threshold_total",
    "poph_flows_g9_fallback_total",
    "poph_flows_effects_pending_total",
    "poph_flows_effects_sent_total",
    "poph_flows_effects_failures_total",
    "poph_flows_rule_errors_total",
];

fn state(label: &str, cfg: impl FnOnce(&mut HarnessConfig)) -> (ServerState, PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "poph-fluxos-metricas-{label}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("dados")).expect("data folder");
    let mut config = HarnessConfig::default();
    config.data.directory = dir.join("dados");
    cfg(&mut config);
    let store = Arc::new(Store::open(&config).expect("opens the database"));
    let state = ServerState::new(store, config).expect("server state");
    (state, dir)
}

async fn metrics_http(state: ServerState) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("ephemeral port");
    let address = listener.local_addr().expect("address");
    let (disable, signal) = tokio::sync::oneshot::channel::<()>();
    let server = tokio::spawn(async move {
        let _ = poph_server::serve_at(listener, state, async {
            let _ = signal.await;
        })
        .await;
    });
    let customer = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .expect("HTTP client");
    let mut body = None;
    for _ in 0..100 {
        if let Ok(reply) = customer
            .get(format!("http://{address}/metrics"))
            .send()
            .await
        {
            body = Some(reply.text().await.expect("/metrics body"));
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let _ = disable.send(());
    let _ = server.await;
    body.expect("o /metrics respondeu")
}

fn load(state: &ServerState, flow: &str, number: u32) {
    let limits = Limits::default();
    let compiled = compile(FLOW, &limits);
    let ir = compiled
        .ir()
        .unwrap_or_else(|diagnostics| panic!("example does not compile: {diagnostics:?}"))
        .clone();
    let key = RevisionKey::new(flow, number, FLOW);
    state
        .flow_cache
        .load(&key, &ir, FLOW, &limits)
        .unwrap_or_else(|failure| panic!("carga falhou: {failure:?}"));
}

#[tokio::test]
async fn flow_series_appear_once_with_engine_on() {
    let (state, dir) = state("ligado", |_| {});
    assert!(
        state.flow_metrics().is_some(),
        "the enabled engine declares the metrics"
    );
    let text = metrics_http(state).await;
    let _ = fs::remove_dir_all(&dir);
    for name in SERIES {
        assert_eq!(
            text.matches(&format!("# HELP {name} ")).count(),
            1,
            "{name} must appear exactly once in /metrics"
        );
    }
    for line in text.lines().filter(|l| l.starts_with("poph_flows_")) {
        assert!(!line.contains('{'), "series with a label: {line}");
    }
}

#[tokio::test]
async fn revision_loaded_by_engine_appears_in_cache_series() {
    let (state, dir) = state("cache", |_| {});
    load(&state, "schedule_visit", 1);
    load(&state, "schedule_visit", 1);
    let text = metrics_http(state).await;
    let _ = fs::remove_dir_all(&dir);
    assert!(
        text.contains("poph_flows_cache_loads_total 1\n"),
        "{text}"
    );
    assert!(text.contains("poph_flows_cache_hits_total 1\n"), "{text}");
    assert!(
        text.contains("poph_flows_revisions_in_cache 1\n"),
        "{text}"
    );
    assert!(
        !text.contains("poph_flows_cache_bytes 0\n"),
        "the revision weight appears"
    );
}

#[tokio::test]
async fn cache_cap_comes_from_config() {
    let (standard, dir_standard) = state("teto-padrao", |_| {});
    assert_eq!(standard.flow_cache.byte_cap(), 16 * 1024 * 1024);
    let _ = fs::remove_dir_all(&dir_standard);

    let (changed, dir_changed) = state("teto-3", |cfg| cfg.flows.revision_cache_mb = 3);
    assert_eq!(changed.flow_cache.byte_cap(), 3 * 1024 * 1024);
    let _ = fs::remove_dir_all(&dir_changed);
}

#[tokio::test]
async fn cache_zero_does_not_store_and_counts_uncached() {
    let (state, dir) = state("teto-zero", |cfg| cfg.flows.revision_cache_mb = 0);
    load(&state, "schedule_visit", 1);
    let text = metrics_http(state).await;
    let _ = fs::remove_dir_all(&dir);
    assert!(
        text.contains("poph_flows_cache_not_cached_total 1\n"),
        "{text}"
    );
    assert!(
        text.contains("poph_flows_revisions_in_cache 0\n"),
        "{text}"
    );
}

#[tokio::test]
async fn engine_off_declares_no_flow_series() {
    let (state, dir) = state("desligado", |cfg| cfg.flows.enabled = false);
    assert!(
        state.flow_metrics().is_none(),
        "the disabled engine does not declare the metrics"
    );
    let text = metrics_http(state).await;
    let _ = fs::remove_dir_all(&dir);
    assert!(
        text.contains("poph_process_memory_bytes"),
        "sanity: /metrics answers"
    );
    assert!(
        !text.contains("poph_flows_"),
        "with the engine disabled, no flow series:\n{text}"
    );
}
