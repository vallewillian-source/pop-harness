mod adapter_chat;
pub mod api;
pub mod auth;
pub mod auth_external;
pub mod auto_close;
pub mod avatar_sync;
pub mod case_service;
pub mod cipher;
pub mod cluster;
pub mod console;
mod contact_events;
pub mod contact_profile;
pub mod contact_sync;
pub mod document_delivery;
pub mod document_text;
pub mod error;
pub mod evolution;
pub mod evolution_catchup;
pub mod evolution_socket;
pub mod flow_effects;
pub mod flow_metrics;
pub mod flow_service;
pub mod flow_transition;
pub mod forwarding;
pub mod http_effects;
pub mod instance_settings;
pub mod manifests;
pub mod matrix_beginning;
pub mod matrix_expiry;
pub mod matrix_failure_notice;
pub mod matrix_metrics;
pub mod matrix_mirror;
pub mod matrix_response;
pub mod matrix_state;
pub mod mcp;
pub mod media_download;
pub mod media_process;
pub mod media_sync;
pub(crate) mod notification_rules;
pub mod push_service;
pub mod reaction_sync;
mod site_chat;
pub mod state;
pub mod turn_input;
pub mod update_check;
pub mod whatsapp_output;

use std::future::Future;
use std::time::Duration;

use axum::Router;
use tokio::net::TcpListener;

pub use api::matrix_as::{
    AsReceiver, CAP_BODY, CAP_DEFAULT_TRANSACTION, DeliveryError, DeliveryFuture, EventDelivery,
};
pub use cipher::CipherKey;
pub use error::{ApiError, ErrorResponse};
pub use instance_settings::InstanceSettings;
pub use manifests::ManifestCatalog;
pub use matrix_response::{AttendantResponse, HarnessResponsePort, ResponsePort};
pub use state::ServerState;
pub(crate) use whatsapp_output::RETRY_LIMIT_REASON as WHATSAPP_ATTEMPTS_EXHAUSTED;

pub(crate) fn last_response_error(failure: &poph_store::HumanResponseFailure) -> Option<&str> {
    failure.last_error.as_deref()
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn router(state: ServerState) -> Router {
    api::router(state)
}

pub fn openapi() -> utoipa::openapi::OpenApi {
    api::document()
}

pub struct RecoveredTurns {
    site: Vec<poph_store::SiteTurnKey>,
    adapter: Vec<poph_store::AdapterTurnKey>,
}

pub fn recover_before_serve(state: &ServerState) -> std::io::Result<RecoveredTurns> {
    turn_input::recover_interrupted_turns(state);
    let site = site_chat::recover_keys(state).map_err(std::io::Error::other)?;
    let adapter = adapter_chat::recover_keys(state).map_err(std::io::Error::other)?;
    Ok(RecoveredTurns { site, adapter })
}

fn launch_recovered(state: &ServerState, recovered: RecoveredTurns) {
    site_chat::launch_recovered(state, recovered.site);
    adapter_chat::launch_recovered(state, recovered.adapter);
}

pub async fn serve_at<F>(
    listener: TcpListener,
    state: ServerState,
    desligamento: F,
) -> std::io::Result<()>
where
    F: Future<Output = ()> + Send + 'static,
{
    let recovered = recover_before_serve(&state)?;
    serve_at_recovered(listener, state, desligamento, recovered).await
}

pub async fn serve_at_recovered<F>(
    listener: TcpListener,
    mut state: ServerState,
    desligamento: F,
    recovered: RecoveredTurns,
) -> std::io::Result<()>
where
    F: Future<Output = ()> + Send + 'static,
{
    launch_recovered(&state, recovered);
    let media_download = media_download::start(&state);
    let media_process = media_process::start(&state);
    let output = whatsapp_output::start(&state);
    let effects = flow_effects::start(&state);
    let evolution_socket = evolution_socket::start(&state);
    let contact_sync = contact_sync::start(&state);
    let inbound_mode = state.evolution_inbound();
    let reconcile_state = state.clone();
    let reconcile = tokio::spawn(async move {
        let summary = evolution::reconcile_inbound(&reconcile_state, inbound_mode).await;
        reconcile_state.mark_inbound_reconciled();
        if summary.failed > 0 {
            tracing::warn!(
                target: "poph_server::evolution",
                mode = ?inbound_mode,
                registered = summary.registered,
                disabled = summary.disabled,
                not_configured = summary.not_configured,
                failed = summary.failed,
                "inbound reconciliation finished with failures"
            );
        } else {
            tracing::info!(
                target: "poph_server::evolution",
                mode = ?inbound_mode,
                registered = summary.registered,
                disabled = summary.disabled,
                not_configured = summary.not_configured,
                failed = summary.failed,
                "inbound reconciliation finished"
            );
        }
    });
    let turn = turn_input::start(&state);
    let push = push_service::start(&state);
    let reaction = reaction_sync::start(&state);
    let avatar = avatar_sync::start(&state);
    let media = media_sync::start(&state);
    let auto_close = auto_close::start(&state);
    let matrix = matrix_beginning::start(&mut state);
    let drain_state = state.clone();
    let shutdown_state = state.clone();
    let graceful = async move {
        desligamento.await;
        shutdown_state.begin_shutdown();
    };
    let result = axum::serve(
        listener,
        router(state).into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(graceful)
    .await;
    join_aborted(Some(reconcile)).await;
    if let Some(evolution_socket) = evolution_socket {
        evolution_socket.stop().await;
    }
    contact_sync.stop().await;
    if let Some(matrix) = matrix {
        matrix.stop().await;
    }
    join_aborted(turn).await;
    let drain_timeout = drain_state.turn_drain_timeout();
    let flow_state = drain_state.clone();
    let site_state = drain_state.clone();
    let adapter_state = drain_state.clone();
    let (flow_ok, site_ok, adapter_ok) = tokio::join!(
        async move {
            match flow_state.turn.clone() {
                Some(flow) => flow.shutdown(drain_timeout).await,
                None => true,
            }
        },
        site_chat::shutdown(&site_state, drain_timeout),
        adapter_chat::shutdown(&adapter_state, drain_timeout),
    );
    let timeout_ms = u64::try_from(drain_timeout.as_millis()).unwrap_or(u64::MAX);
    if !flow_ok {
        tracing::warn!(
            target: "poph_server::turno",
            timeout_ms,
            "in-flight turns did not finish before shutdown; aborted and joined; pending work will be retried"
        );
    }
    if !site_ok {
        tracing::warn!(
            target: "poph_server::site_chat",
            timeout_ms,
            "site turns did not finish before shutdown; aborted and joined"
        );
    }
    if !adapter_ok {
        tracing::warn!(
            target: "poph_server::adapter_chat",
            timeout_ms,
            "adapter turns did not finish before shutdown; aborted and joined"
        );
    }
    drain_state.stop_output();
    if let Some(output) = output {
        let _ = output.await;
    }
    join_aborted(effects).await;
    join_aborted(push).await;
    join_aborted(reaction).await;
    join_aborted(avatar).await;
    join_aborted(media).await;
    media_process.stop().await;
    if let Some(media_download) = media_download {
        media_download.stop().await;
    }
    join_aborted(auto_close).await;
    result
}

async fn join_aborted(handle: Option<tokio::task::JoinHandle<()>>) {
    if let Some(handle) = handle {
        handle.abort();
        let _ = handle.await;
    }
}

pub(crate) async fn drain_tasks(
    handles: Vec<tokio::task::JoinHandle<()>>,
    limit: Duration,
) -> bool {
    let deadline = tokio::time::Instant::now() + limit;
    let mut graceful = true;
    let mut remaining = Vec::new();
    for mut handle in handles {
        let wait = deadline.saturating_duration_since(tokio::time::Instant::now());
        if wait.is_zero() || tokio::time::timeout(wait, &mut handle).await.is_err() {
            graceful = false;
            handle.abort();
            remaining.push(handle);
        }
    }
    for handle in remaining {
        let _ = handle.await;
    }
    graceful
}

pub async fn serve<F>(
    address: std::net::SocketAddr,
    state: ServerState,
    desligamento: F,
) -> std::io::Result<()>
where
    F: Future<Output = ()> + Send + 'static,
{
    let listener = TcpListener::bind(address).await?;
    serve_at(listener, state, desligamento).await
}
