//! Members and department memberships of the organization, used by inbox visibility and assignment.
//!
//! This module is a stub registered by the inbox foundation: `/admin/v1/orgs/{org_id}` gains its
//! routes in the assignment task. Until then it contributes an empty router, so the composition root
//! in `api::mod` already owns the mount and the contract snapshot stays stable.
use axum::Router;

use crate::state::ServerState;

pub fn routes() -> Router<ServerState> {
    Router::new()
}
