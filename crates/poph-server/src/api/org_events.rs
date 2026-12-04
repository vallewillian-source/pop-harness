//! Organization event feed over SSE, cursor based on `org_events.seq` and `Last-Event-ID`.
//!
//! This module is a stub registered by the inbox foundation: the store repository is already live, but
//! `/admin/v1/orgs/{org_id}/events` gains its route in the feed task. Until then it contributes an
//! empty router, so the composition root in `api::mod` already owns the mount and the contract
//! snapshot stays stable.
use axum::Router;

use crate::state::ServerState;

pub fn routes() -> Router<ServerState> {
    Router::new()
}
