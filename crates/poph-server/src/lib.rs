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
pub mod contact_sync;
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
pub mod whatsapp_output;

use std::future::Future;

use axum::Router;
use tokio::net::TcpListener;

pub use api::matrix_as::{
    AsReceiver, CAP_BODY, CAP_DEFAULT_TRANSACTION, DeliveryError, DeliveryFuture, EventDelivery,
};
pub use cipher::CipherKey;
pub use error::{ApiError, ErrorResponse};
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

pub async fn serve_at<F>(
    listener: TcpListener,
    mut state: ServerState,
    desligamento: F,
) -> std::io::Result<()>
where
    F: Future<Output = ()> + Send + 'static,
{
    turn_input::recover_interrupted_turns(&state);
    site_chat::recover(&state).map_err(std::io::Error::other)?;
    adapter_chat::recover(&state).map_err(std::io::Error::other)?;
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
    let result = axum::serve(listener, router(state))
        .with_graceful_shutdown(desligamento)
        .await;
    reconcile.abort();
    let _ = reconcile.await;
    if let Some(evolution_socket) = evolution_socket {
        evolution_socket.stop().await;
    }
    contact_sync.stop().await;
    if let Some(matrix) = matrix {
        matrix.stop().await;
    }
    if let Some(output) = output {
        output.abort();
    }
    if let Some(turn) = turn {
        turn.abort();
    }
    if let Some(effects) = effects {
        effects.abort();
    }
    if let Some(push) = push {
        push.abort();
    }
    if let Some(reaction) = reaction {
        reaction.abort();
    }
    if let Some(avatar) = avatar {
        avatar.abort();
    }
    if let Some(media) = media {
        media.abort();
    }
    media_process.stop().await;
    if let Some(media_download) = media_download {
        media_download.stop().await;
    }
    if let Some(auto_close) = auto_close {
        auto_close.abort();
    }
    result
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
