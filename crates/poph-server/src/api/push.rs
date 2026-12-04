//! Web Push subscriptions (VAPID): registration, removal and delivery to the PWA.
//!
//! This module is a stub registered by the inbox foundation: the `push_subscriptions` table already
//! exists, but `/admin/v1/orgs/{org_id}/push/subscriptions` gains its routes in the PWA task. Until
//! then it contributes an empty router, so the composition root in `api::mod` already owns the mount
//! and the contract snapshot stays stable.
use axum::Router;

use crate::state::ServerState;

pub fn routes() -> Router<ServerState> {
    Router::new()
}
